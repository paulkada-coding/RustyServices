//! Every text of the interface, in one place so that it can be translated later.

pub const APP_NAME: &str = "RustyServices";
pub const LIST_LABEL: &str = "Services and scheduled tasks";
pub const DEMO_NOTICE: &str = "Invented data: this version does not read your PC yet";
pub const CONSTANT_FRAMES: &str = "Constant frame rate";
pub const SHARED_NOTE: &str = "* shared with other services";

pub const COLUMN_NAME: &str = "Name";
pub const COLUMN_KIND: &str = "Kind";
pub const COLUMN_STATE: &str = "State";
pub const COLUMN_STARTS: &str = "Starts";
pub const COLUMN_MEMORY: &str = "Memory";

pub fn entries(count: usize) -> String {
    if count == 1 { "1 entry".into() } else { format!("{count} entries") }
}
