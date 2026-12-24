//! Invented entries, used until the app reads the real ones (M1) and by the tests afterwards.

use crate::row::{EntryKind, EntryState, Memory, Row, RowId};

const SUBJECTS: [&str; 12] = [
    "Example",
    "Contoso",
    "Fabrikam",
    "Northwind",
    "Printer",
    "Backup",
    "Audio",
    "Network",
    "Photo",
    "Cloud",
    "Game",
    "Office",
];
const SERVICES: [&str; 6] = ["Updater", "Sync Service", "Helper", "Host", "Monitor", "License Manager"];
const TASKS: [&str; 6] =
    ["Nightly Cleanup", "Update Check", "Report", "Sign-in Task", "Maintenance", "Upload"];
const TASK_TIMES: [&str; 5] = ["At sign-in", "02:00 daily", "Mon 09:00", "When idle", "At startup"];

pub struct Demo {
    rows: Vec<Row>,
    random: Random,
}

impl Demo {
    /// The same `seed` always gives the same entries and the same changes.
    pub fn new(count: usize, seed: u64) -> Self {
        let mut random = Random(seed | 1);
        let rows = (0..count).map(|ix| invent(ix, &mut random)).collect();
        Self { rows, random }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Changes about one row in five, as a refresh of the real data could.
    pub fn tick(&mut self) {
        for row in &mut self.rows {
            if self.random.below(5) != 0 {
                continue;
            }
            match &mut row.memory {
                Some(memory) if self.random.below(10) != 0 => {
                    let step = memory.bytes / 16;
                    memory.bytes = memory.bytes - step + self.random.below(step * 2 + 1);
                }
                _ => {
                    row.state = invent_state(row.kind, &mut self.random);
                    row.memory = invent_memory(row.kind, row.state, &mut self.random);
                }
            }
        }
    }
}

fn invent(ix: usize, random: &mut Random) -> Row {
    let kind = if random.below(5) < 3 { EntryKind::Service } else { EntryKind::Task };
    let subject = random.pick(&SUBJECTS);
    let state = invent_state(kind, random);
    let (what, starts) = match kind {
        EntryKind::Service => {
            (random.pick(&SERVICES), random.pick(&["Automatic", "Automatic (delayed)", "Manual"]))
        }
        EntryKind::Task => (random.pick(&TASKS), random.pick(&TASK_TIMES)),
    };
    Row {
        id: RowId(ix as u64),
        kind,
        name: format!("{subject} {what} {}", ix + 1),
        state,
        starts: starts.into(),
        memory: invent_memory(kind, state, random),
    }
}

fn invent_state(kind: EntryKind, random: &mut Random) -> EntryState {
    use EntryState::*;
    match kind {
        EntryKind::Service => random.pick(&[Running, Running, Running, Stopped, Stopped, Disabled]),
        EntryKind::Task => random.pick(&[Ready, Ready, Ready, Ready, Running, Failed, Disabled]),
    }
}

fn invent_memory(kind: EntryKind, state: EntryState, random: &mut Random) -> Option<Memory> {
    (kind == EntryKind::Service && state == EntryState::Running).then(|| Memory {
        bytes: 700 * 1024 + random.below(90 * 1024 * 1024),
        shared_with: if random.below(12) == 0 { 1 + random.below(4) as u32 } else { 0 },
    })
}

/// xorshift64: enough to invent data, and it needs no dependency.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        options[self.below(options.len() as u64) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_data() {
        let (mut a, mut b) = (Demo::new(500, 7), Demo::new(500, 7));
        assert_eq!(a.rows(), b.rows());
        a.tick();
        b.tick();
        assert_eq!(a.rows(), b.rows());
    }

    #[test]
    fn a_tick_changes_some_rows_and_keeps_their_identity() {
        let mut demo = Demo::new(500, 7);
        let before = demo.rows().to_vec();
        demo.tick();
        let changed = before.iter().zip(demo.rows()).filter(|(a, b)| a != b).count();
        assert!((20..250).contains(&changed), "{changed} rows changed");
        for (old, new) in before.iter().zip(demo.rows()) {
            assert_eq!((old.id, &old.name, old.kind), (new.id, &new.name, new.kind));
        }
    }

    #[test]
    fn only_running_services_have_memory() {
        let mut demo = Demo::new(500, 7);
        for _ in 0..50 {
            demo.tick();
            for row in demo.rows() {
                let expected = row.kind == EntryKind::Service && row.state == EntryState::Running;
                assert_eq!(row.memory.is_some(), expected, "{row:?}");
            }
        }
    }
}
