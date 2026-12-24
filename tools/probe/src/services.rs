use crate::{Costs, milliseconds};
use std::{collections::HashMap, time::Instant};
use windows::{
    Win32::System::Services::*,
    core::{HSTRING, PCWSTR, Result},
};

struct Status {
    name: String,
    pid: u32,
    running: bool,
}

pub fn measure() -> Result<()> {
    let manager = unsafe {
        OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE)?
    };
    let mut services = Vec::new();
    let mut best = f64::MAX;
    for _ in 0..10 {
        let start = Instant::now();
        services = list(manager)?;
        best = best.min(milliseconds(start));
    }
    println!("Services: {} listed in {best:.2} ms (best of 10)", services.len());

    let mut processes: HashMap<u32, u32> = HashMap::new();
    for service in services.iter().filter(|service| service.pid != 0) {
        *processes.entry(service.pid).or_default() += 1;
    }
    let shared: Vec<u32> = processes.values().copied().filter(|&count| count > 1).collect();
    println!(
        "  {} running in {} processes; {} processes are shared, by {} services",
        services.iter().filter(|service| service.running).count(),
        processes.len(),
        shared.len(),
        shared.iter().sum::<u32>()
    );

    let mut costs = Costs::default();
    let (mut denied, mut unreadable) = (Vec::new(), Vec::new());
    let mut found: HashMap<&str, u32> = HashMap::new();
    let start = Instant::now();
    for service in &services {
        read_config(manager, service, &mut costs, &mut denied, &mut unreadable, &mut found);
    }
    println!("  every configuration read in {:.0} ms; {found:?}", milliseconds(start));
    println!("  access denied: {denied:?}; partly unreadable: {unreadable:?}");
    costs.print();
    unsafe { CloseServiceHandle(manager) }
}

fn list(manager: SC_HANDLE) -> Result<Vec<Status>> {
    let (mut needed, mut count) = (0, 0);
    let mut buffer: Vec<u64> = Vec::new();
    loop {
        // The number of services can grow between two calls, so the size is asked again until it is enough.
        let result = unsafe {
            EnumServicesStatusExW(
                manager,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(bytes(&mut buffer)),
                &mut needed,
                &mut count,
                None,
                PCWSTR::null(),
            )
        };
        match result {
            Ok(()) => break,
            Err(error) if error.code() == windows::Win32::Foundation::ERROR_MORE_DATA.to_hresult() => {
                buffer.resize(buffer.len() + needed as usize / 8 + 256, 0);
            }
            Err(error) => return Err(error),
        }
    }
    // SAFETY: Windows filled the buffer with `count` structures; u64 gives the alignment they need, and the
    // strings they point to are inside the same buffer, which is alive until the end of the function.
    let entries = unsafe {
        std::slice::from_raw_parts(buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize)
    };
    Ok(entries
        .iter()
        .map(|entry| Status {
            name: String::from_utf16_lossy(unsafe { entry.lpServiceName.as_wide() }),
            pid: entry.ServiceStatusProcess.dwProcessId,
            running: entry.ServiceStatusProcess.dwCurrentState == SERVICE_RUNNING,
        })
        .collect())
}

fn read_config<'a>(
    manager: SC_HANDLE,
    service: &'a Status,
    costs: &mut Costs,
    denied: &mut Vec<&'a str>,
    unreadable: &mut Vec<&'a str>,
    found: &mut HashMap<&'static str, u32>,
) {
    let name = HSTRING::from(&service.name);
    let access = SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS;
    let Ok(handle) = costs.measure("OpenService", || unsafe { OpenServiceW(manager, &name, access) }) else {
        denied.push(&service.name);
        return;
    };
    // 8 KB is the documented maximum size of a configuration.
    let mut buffer = vec![0u64; 1024];
    let mut needed = 0;
    let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    let result = costs.measure("QueryServiceConfig", || unsafe {
        QueryServiceConfigW(handle, Some(config), 8192, &mut needed)
    });
    let mut complete = result.is_ok();
    for (name, level) in [
        ("description", SERVICE_CONFIG_DESCRIPTION),
        ("launch protected", SERVICE_CONFIG_LAUNCH_PROTECTED),
        ("triggers", SERVICE_CONFIG_TRIGGER_INFO),
        ("delayed start", SERVICE_CONFIG_DELAYED_AUTO_START_INFO),
    ] {
        buffer.fill(0);
        let result = costs.measure(name, || unsafe {
            QueryServiceConfig2W(handle, level, Some(bytes(&mut buffer)), &mut needed)
        });
        complete &= result.is_ok();
        // Except for the description, these structures start with a 32-bit value that is 0 when not set.
        if level != SERVICE_CONFIG_DESCRIPTION && result.is_ok() && buffer[0] as u32 != 0 {
            *found.entry(name).or_default() += 1;
        }
    }
    if !complete {
        unreadable.push(&service.name);
    }
    let _ = unsafe { CloseServiceHandle(handle) };
}

fn bytes(buffer: &mut [u64]) -> &mut [u8] {
    // SAFETY: same memory, and u8 has no alignment or validity requirement.
    unsafe { std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast(), buffer.len() * 8) }
}
