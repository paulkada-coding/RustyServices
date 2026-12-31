//! Changes the settings of the logs of Windows, and clears them. Only the program with administrator rights uses it: Windows
//! refuses to everybody else. What may be done is decided by `rsvc_core::log_change`.

use crate::{
    error::source_error,
    event_lines::{channel_text, unexpected},
};
use rsvc_core::{log_change::ByPolicy, source::SourceError};
use std::path::Path;
use windows::{
    Win32::System::EventLog::{
        EVT_CHANNEL_CONFIG_PROPERTY_ID, EVT_VARIANT, EVT_VARIANT_0, EvtChannelConfigAccess,
        EvtChannelConfigEnabled, EvtChannelLoggingConfigAutoBackup, EvtChannelLoggingConfigLogFilePath,
        EvtChannelLoggingConfigMaxSize, EvtChannelLoggingConfigRetention, EvtClearLog, EvtOpenChannelConfig,
        EvtSaveChannelConfig, EvtSetChannelConfigProperty, EvtVarTypeBoolean, EvtVarTypeString,
        EvtVarTypeUInt64,
    },
    core::{HSTRING, Owned, PCWSTR},
};
use windows_registry::LOCAL_MACHINE;

/// What to write: `None` is left as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NewSettings<'a> {
    pub is_on: Option<bool>,
    pub max_bytes: Option<u64>,
    /// Whether the old events stay, and whether a full log is put aside.
    pub when_full: Option<(bool, bool)>,
    pub path: Option<&'a str>,
}

/// All together: Windows keeps either all of them or none.
pub fn write(log: &str, new: &NewSettings) -> Result<(), SourceError> {
    let log = HSTRING::from(log);
    // SAFETY: the name lives until the end of the call, and the handle is closed once on drop.
    let config = unsafe { Owned::new(EvtOpenChannelConfig(None, &log, 0).map_err(source_error)?) };
    let set = |property: EVT_CHANNEL_CONFIG_PROPERTY_ID, value: EVT_VARIANT_0, kind: i32| {
        let value = EVT_VARIANT { Anonymous: value, Count: 0, Type: kind as u32 };
        // SAFETY: `config` is live, and `value` lives until the end of the call, with the text it may point to.
        unsafe { EvtSetChannelConfigProperty(*config, property, 0, &value) }.map_err(source_error)
    };
    let flag = |property, is_set: bool| {
        set(property, EVT_VARIANT_0 { BooleanVal: is_set.into() }, EvtVarTypeBoolean.0)
    };
    if let Some(bytes) = new.max_bytes {
        set(EvtChannelLoggingConfigMaxSize, EVT_VARIANT_0 { UInt64Val: bytes }, EvtVarTypeUInt64.0)?;
    }
    if let Some((keeps, archives)) = new.when_full {
        flag(EvtChannelLoggingConfigRetention, keeps)?;
        flag(EvtChannelLoggingConfigAutoBackup, archives)?;
    }
    if let Some(path) = new.path {
        let path = HSTRING::from(path);
        let value = EVT_VARIANT_0 { StringVal: PCWSTR(path.as_ptr()) };
        set(EvtChannelLoggingConfigLogFilePath, value, EvtVarTypeString.0)?;
    }
    if let Some(is_on) = new.is_on {
        flag(EvtChannelConfigEnabled, is_on)?;
    }
    // SAFETY: `config` is live.
    unsafe { EvtSaveChannelConfig(*config, 0) }.map_err(source_error)
}

/// Deletes all the events of a log. With `copy`, the whole path of a file that is not there, Windows writes them in it first,
/// in the same call: if it cannot, it deletes nothing.
pub fn clear(log: &str, copy: Option<&Path>) -> Result<(), SourceError> {
    let log = HSTRING::from(log);
    let copy = copy.map(HSTRING::from);
    let copy = copy.as_ref().map_or(PCWSTR::null(), |copy| PCWSTR(copy.as_ptr()));
    // SAFETY: `copy` borrows a text that, as the name, lives until the end of the call.
    unsafe { EvtClearLog(None, &log, copy, 0) }.map_err(source_error)
}

/// Who can read it, write in it and clear it, in the language of Windows (SDDL).
pub fn permissions(log: &str) -> Result<String, SourceError> {
    channel_text(log, EvtChannelConfigAccess)?.ok_or_else(unexpected)
}

/// The settings that a policy decides. It exists only for the main logs. If it cannot be read, Windows says later that it did
/// not keep the change.
pub fn policy(log: &str) -> ByPolicy {
    if log.contains(['\\', '/']) {
        return ByPolicy::default();
    }
    let path = format!(r"SOFTWARE\Policies\Microsoft\Windows\EventLog\{log}");
    let Ok(key) = LOCAL_MACHINE.open(path) else { return ByPolicy::default() };
    let has = |name: &str| key.get_value(name).is_ok();
    ByPolicy {
        is_on: has("Enabled"),
        max_bytes: has("MaxSize"),
        when_full: has("Retention") || has("AutoBackupLogFiles"),
        path: has("File"),
    }
}

/// They only read, or ask what Windows refuses to a normal user and to everybody about a log that does not exist.
#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: &str = "RustyWinAdmin-there-is-no-such-log/Operational";

    #[test]
    fn a_log_that_does_not_exist() {
        let copy = std::env::temp_dir().join("rsvc-no-log.evtx");
        assert!(write(NOTHING, &NewSettings { max_bytes: Some(1 << 20), ..Default::default() }).is_err());
        assert!(clear(NOTHING, Some(&copy)).is_err());
        assert!(!copy.exists());
        assert!(permissions(NOTHING).is_err());
        assert_eq!(policy(NOTHING), ByPolicy::default());
    }

    #[test]
    fn who_can_read_a_log() {
        let text = permissions("Application").unwrap();
        assert!(text.contains("D:") && text.contains("(A;"), "{text}");
    }
}
