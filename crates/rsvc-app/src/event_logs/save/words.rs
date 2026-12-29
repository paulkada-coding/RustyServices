//! Words of the window "Save events", and of its progress.

use crate::event_logs::words::{number, size};
use rsvc_core::{
    event_save::{SaveFormat, Saved},
    event_view::EventColumn,
    logs::Place,
    source::Problem,
};

pub const TITLE: &str = "Save events";
pub const WHICH: &str = "Which events";
pub const FORMAT: &str = "Format";
pub const FILTERED: &str = "Only the events of the filter in use";
pub const SENTENCES: &str = "Also the sentences, for another PC";
pub const SENTENCES_HINT: &str = "Creates a folder “LocaleMetaData” next to the file.";
pub const ONE_AT_A_TIME: &str =
    "One save at a time: this one can start when the other has ended or is stopped.";
pub const READABLE: &str =
    "The file can hold names of accounts and paths. Every program of your user can read it.";
pub const SECURITY: &str = concat!(
    "These events come from the Security log, that Windows shows only to administrators. ",
    "Every program of your user can read the file."
);
pub const CHOOSE: &str = "Choose file…";
pub const CANCEL: &str = "Cancel";
pub const CLOSE: &str = "Close";
pub const STOP: &str = "Stop";
pub const STOP_HINT: &str = "Stop saving: no file is written";
pub const GOES_ON: &str = "The saving goes on when this window is closed.";
pub const REPLACE_TITLE: &str = "Replace the file?";
pub const REPLACE: &str = "Replace";
pub const STOPPING: &str = "Stopping the saving…";
pub const STOPPED: &str = "Saving stopped. No file was written.";

pub fn from(name: &str) -> String {
    format!("From: {name}")
}

pub fn all(place: Place<'_>) -> &'static str {
    match place {
        Place::Log(_) => "All the events of the log",
        Place::View(_) => "All the events of the view",
        Place::File(_) => "All the events of the file",
    }
}

pub fn chosen(count: usize) -> String {
    if count == 1 {
        "The chosen event (1)".into()
    } else {
        format!("The chosen events ({})", number(count as u64))
    }
}

pub fn format_name(format: SaveFormat) -> &'static str {
    match format {
        SaveFormat::Evtx => "Events file (.evtx)",
        SaveFormat::Xml => "XML (.xml)",
        SaveFormat::Text => "Text (.txt)",
        SaveFormat::Csv => "CSV (.csv)",
    }
}

pub fn format_use(format: SaveFormat) -> &'static str {
    match format {
        SaveFormat::Evtx => "The format of Windows: opens again here and in the Event Viewer.",
        SaveFormat::Xml => "Every field of each event, for other programs.",
        SaveFormat::Text => "The columns shown, divided by tabs, to read or to paste.",
        SaveFormat::Csv => "The columns shown, for a spreadsheet.",
    }
}

pub fn columns(columns: &[EventColumn]) -> String {
    let names: Vec<&str> = columns.iter().map(|column| column.label()).collect();
    format!("Columns saved: {}.", names.join(", "))
}

pub fn replace(path: &str) -> String {
    format!("{path} is already there. Saving replaces it.")
}

pub fn saving(events: u64) -> String {
    // Zero is not a result yet: Windows has said nothing.
    match events {
        0 => "Saving…".into(),
        1 => "Saving… 1 event".into(),
        n => format!("Saving… {} events", number(n)),
    }
}

pub fn without_sentences(problem: &Problem) -> String {
    format!("The events are saved, but Windows did not add the sentences for another PC: {problem}")
}

/// Of the refused logs, how many are named.
const REFUSED_SHOWN: usize = 3;

pub fn saved(saved: &Saved) -> String {
    let mut text = match saved.events {
        Some(1) => format!("Saved 1 event, {}.", size(saved.bytes)),
        Some(events) => format!("Saved {} events, {}.", number(events), size(saved.bytes)),
        None => format!("Saved, {}. Windows does not say how many events.", size(saved.bytes)),
    };
    match saved.unreadable {
        0 => {}
        1 => text.push_str(" 1 event could not be read and is not in the file."),
        n => text.push_str(&format!(" {} events could not be read and are not in the file.", number(n))),
    }
    if !saved.refused.is_empty() {
        let named = saved.refused.iter().take(REFUSED_SHOWN).map(|(log, why)| format!("{log}: {why}"));
        let named = named.collect::<Vec<_>>().join("; ");
        let more = match saved.refused.len().saturating_sub(REFUSED_SHOWN) {
            0 => String::new(),
            more => format!("; and {more} more"),
        };
        text.push_str(&format!(
            " Windows refused some logs, whose events are not in the file: {named}{more}."
        ));
    }
    text
}

pub fn failed(problem: &Problem) -> String {
    format!("The events were not saved: {problem}")
}

pub fn chooser_failed(error: &str) -> String {
    format!("Windows could not open the window to choose the file. {error}")
}
