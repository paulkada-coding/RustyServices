//! What the list shows for one entry, whether it is a service or a scheduled task.

/// Identifies a row for as long as the app runs, whatever its position in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    Service,
    Task,
}

impl EntryKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Service => "Service",
            Self::Task => "Task",
        }
    }
}

/// Declared in the order used when the list is sorted by state: what needs attention comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryState {
    Failed,
    Running,
    Ready,
    Stopped,
    Disabled,
}

impl EntryState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Failed => "Failed",
            Self::Running => "Running",
            Self::Ready => "Ready",
            Self::Stopped => "Stopped",
            Self::Disabled => "Disabled",
        }
    }

    /// Goes next to the label, so that the state never depends on color alone. Characters that Windows draws as
    /// color emoji, such as the warning sign, do not follow the theme and are avoided.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Failed => "✕",
            Self::Running => "●",
            Self::Ready => "◷",
            Self::Stopped => "○",
            Self::Disabled => "⊘",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    pub bytes: u64,
    /// How many other services live in the same process: the memory belongs to all of them.
    pub shared_with: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: RowId,
    pub kind: EntryKind,
    pub name: String,
    pub state: EntryState,
    /// When it starts, in words: "Automatic", "02:00 daily".
    pub starts: String,
    /// `None` when it does not apply: the entry is not running.
    pub memory: Option<Memory>,
}

/// "48 MB", or "12 MB*" when the process is shared. "—" means "does not apply".
pub fn memory_text(memory: Option<Memory>) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * KB;
    let Some(memory) = memory else {
        return "—".into();
    };
    let mark = if memory.shared_with > 0 { "*" } else { "" };
    if memory.bytes < MB {
        format!("{} KB{mark}", memory.bytes.div_ceil(KB))
    } else {
        format!("{} MB{mark}", (memory.bytes + MB / 2) / MB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: u64, shared_with: u32) -> String {
        memory_text(Some(Memory { bytes, shared_with }))
    }

    #[test]
    fn memory_is_readable() {
        assert_eq!(memory_text(None), "—");
        assert_eq!(text(0, 0), "0 KB");
        assert_eq!(text(1, 0), "1 KB");
        assert_eq!(text(48 * 1024 * 1024, 0), "48 MB");
        assert_eq!(text(1024 * 1024 * 3 / 2, 0), "2 MB");
    }

    #[test]
    fn shared_memory_is_marked() {
        assert_eq!(text(12 * 1024 * 1024, 3), "12 MB*");
        assert_eq!(text(2048, 1), "2 KB*");
    }
}
