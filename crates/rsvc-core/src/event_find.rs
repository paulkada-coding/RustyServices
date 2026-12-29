//! The text searched among the events of a log: first in what the list already holds, then in the sentences, which
//! have to be asked to Windows. No Windows code: everything here is tested on invented data.

use crate::{
    event_view::{self, ColumnSpec, EventColumn},
    logs::EventLine,
    text::fold,
};
use std::sync::Arc;

/// Longer texts are cut: nobody types them, but they can be pasted.
const MAX_WANTED: usize = 500;

/// The text to find. Case, accents and the amount of space between the words do not matter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted(Arc<str>);

impl Wanted {
    /// `None` if there is nothing to find.
    pub fn new(text: &str) -> Option<Self> {
        let text: String = text.chars().take(MAX_WANTED).collect();
        let text = simple(&text);
        (!text.is_empty()).then(|| Self(text.into()))
    }

    pub fn is_in(&self, text: &str) -> bool {
        simple(text).contains(&*self.0)
    }

    /// Whether it is in one of `columns`. The sentence is not in the line, so it is not looked at.
    pub fn is_in_line(&self, line: &EventLine, columns: &[ColumnSpec]) -> bool {
        columns
            .iter()
            .map(|spec| spec.column)
            .filter(|column| *column != EventColumn::Sentence)
            .any(|column| self.is_in(&event_view::value(line, column)))
    }
}

/// A sentence can go to a new line where the user types a space.
fn simple(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in fold(text).split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{logs::Level, time::LocalTime};

    fn line(number: u64, source: &str) -> EventLine {
        EventLine {
            number,
            time: LocalTime { year: 2026, month: 12, day: 28, hour: 9, minute: 5 },
            second: 7,
            level: Level::Error,
            source: source.into(),
            id: 7034,
            more: None,
        }
    }

    #[test]
    fn case_accents_and_spaces_do_not_matter() {
        let wanted = Wanted::new("  Il  SERVIZIO è\u{a0}fermo ").unwrap();
        assert!(wanted.is_in("Attenzione: il servizio e\r\n\tFERMO da ieri."));
        assert!(!wanted.is_in("Il servizio non è fermo."));
        assert_eq!(Wanted::new(" \t "), None);
        // A pasted text does not become an endless comparison.
        let long = Wanted::new(&"a".repeat(10_000)).unwrap();
        assert!(long.is_in(&"a".repeat(MAX_WANTED)));
    }

    #[test]
    fn looks_only_at_the_columns_that_are_shown() {
        let columns = event_view::default_columns();
        let wanted = Wanted::new("7034").unwrap();
        assert!(wanted.is_in_line(&line(50, "Disk"), &columns));
        assert!(Wanted::new("2026-12-28 09:05:07").unwrap().is_in_line(&line(50, "Disk"), &columns));
        let without_id: Vec<_> = columns.into_iter().filter(|spec| spec.column != EventColumn::Id).collect();
        assert!(!wanted.is_in_line(&line(50, "Disk"), &without_id), "its sentence may have it");
    }
}
