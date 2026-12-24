//! Memory and CPU of all the processes, read in one call that needs no privilege.

use crate::error::source_error;
use rsvc_core::{
    model::{Processes, Usage},
    source::{ProcessSource, SourceError},
};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use windows::{
    Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation},
    Win32::{
        Foundation::STATUS_INFO_LENGTH_MISMATCH,
        System::{
            Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount},
            WindowsProgramming::SYSTEM_PROCESS_INFORMATION,
        },
    },
    core::Error,
};

/// A shorter time gives a percentage that jumps around; after a longer one it no longer describes the present.
const SHORTEST: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(15);

/// The number of a process can be used again, but not with the same start time.
type Identity = (u32, i64);

#[derive(Default)]
pub struct WindowsProcesses {
    buffer: Vec<u64>,
    /// When the CPU times were taken, and what they were.
    before: Option<(Instant, HashMap<Identity, i64>)>,
    cpu: HashMap<Identity, f32>,
}

/// The first part of `SYSTEM_PROCESS_INFORMATION`, which the public headers call "reserved". It has been the same since
/// Windows Vista; a test compares it with the documented call for the current process.
#[repr(C)]
struct Reserved {
    private_working_set: i64,
    _hard_faults: u32,
    _most_threads: u32,
    _cycles: u64,
    created: i64,
    user_time: i64,
    kernel_time: i64,
}

struct Process {
    identity: Identity,
    memory: u64,
    /// In units of 100 ns, on all the processors.
    time: i64,
}

impl WindowsProcesses {
    fn read(&mut self) -> Result<Vec<Process>, Error> {
        loop {
            let size = self.buffer.len() * 8;
            let mut needed = 0;
            // SAFETY: the buffer has the declared size.
            let status = unsafe {
                let buffer = self.buffer.as_mut_ptr().cast();
                NtQuerySystemInformation(SystemProcessInformation, buffer, size as u32, &mut needed)
            };
            if status != STATUS_INFO_LENGTH_MISMATCH {
                status.ok()?;
                break;
            }
            // Processes can start between the two calls.
            self.buffer.resize(needed as usize / 8 + 8192, 0);
        }
        let mut processes = Vec::new();
        let mut offset = 0;
        loop {
            assert!(offset + size_of::<SYSTEM_PROCESS_INFORMATION>() <= self.buffer.len() * 8);
            // SAFETY: Windows wrote a structure here, which was just checked to be inside the buffer. `Reserved` has
            // the size of the field it is read from.
            let (process, reserved) = unsafe {
                let process = &*self.buffer.as_ptr().byte_add(offset).cast::<SYSTEM_PROCESS_INFORMATION>();
                (process, process.Reserved1.as_ptr().cast::<Reserved>().read_unaligned())
            };
            processes.push(Process {
                identity: (process.UniqueProcessId.0 as usize as u32, reserved.created),
                memory: reserved.private_working_set as u64,
                time: reserved.user_time + reserved.kernel_time,
            });
            match process.NextEntryOffset {
                0 => return Ok(processes),
                next => offset += next as usize,
            }
        }
    }

    fn update_cpu(&mut self, processes: &[Process], now: Instant) {
        let elapsed = self.before.as_ref().map(|(time, _)| now - *time);
        if elapsed.is_some_and(|elapsed| elapsed < SHORTEST) {
            return;
        }
        self.cpu.clear();
        if let (Some((_, before)), Some(elapsed)) = (&self.before, elapsed.filter(|time| *time <= LONGEST)) {
            // SAFETY: always safe.
            let processors = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1);
            let available = elapsed.as_secs_f64() * 1e7 * f64::from(processors);
            for process in processes {
                if let Some(before) = before.get(&process.identity) {
                    let used = (process.time - before).max(0) as f64;
                    self.cpu.insert(process.identity, (used / available * 100.).min(100.) as f32);
                }
            }
        }
        self.before = Some((now, processes.iter().map(|process| (process.identity, process.time)).collect()));
    }
}

const _: () = assert!(size_of::<Reserved>() == 48);

impl ProcessSource for WindowsProcesses {
    fn processes(&mut self) -> Result<Processes, SourceError> {
        let processes = self.read().map_err(source_error)?;
        self.update_cpu(&processes, Instant::now());
        let usage = |process: &Process| {
            let cpu = self.cpu.get(&process.identity).copied();
            (process.identity.0, Usage { memory: process.memory, cpu })
        };
        Ok(processes.iter().map(usage).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        Threading::GetCurrentProcess,
    };

    #[test]
    fn memory_is_the_number_documented_for_task_manager() {
        let mut source = WindowsProcesses::default();
        let memory = source.processes().unwrap()[&std::process::id()].memory;
        let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        // SAFETY: the structure has the declared size.
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), size).unwrap() };
        let documented = counters.PrivateWorkingSetSize as u64;
        // Other tests run at the same time in this process.
        assert!(memory.abs_diff(documented) < documented / 4 + 2_000_000, "{memory} and {documented}");
        assert!(memory > 0);
    }

    #[test]
    fn cpu_needs_two_readings() {
        let mut source = WindowsProcesses::default();
        let me = std::process::id();
        assert_eq!(source.processes().unwrap()[&me].cpu, None);
        let end = Instant::now() + SHORTEST + Duration::from_millis(50);
        while Instant::now() < end {
            std::hint::black_box(0);
        }
        let cpu = source.processes().unwrap()[&me].cpu.unwrap();
        // SAFETY: always safe.
        let one_processor = 100. / unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) } as f32;
        assert!(cpu > one_processor * 0.4, "{cpu}% with one processor busy, which is {one_processor}%");
        assert_eq!(source.processes().unwrap()[&me].cpu, Some(cpu), "too early for a new value");
    }
}
