//! Finds a text among the events of a log: first in what the list already holds, then in the sentences, which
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
    fn is_in_line(&self, line: &EventLine, columns: &[ColumnSpec]) -> bool {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Next,
    Previous,
}

/// What is left to do to find a text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Search {
    /// The events whose sentence has to be looked at, in this order.
    pub ask: Vec<u64>,
    /// The event to go to if none of `ask` has the text.
    pub otherwise: Option<u64>,
    /// How many of `ask` come before starting again from the other end of the list.
    pub before_turn: usize,
}

impl Search {
    /// Whether the event found after looking at `looked` sentences comes after the turn. `otherwise` comes after
    /// all of them.
    pub fn is_after_turn(&self, looked: usize) -> bool {
        looked > self.before_turn
    }
}

/// Goes through the events in the `order` of the list, `None` for that of `lines`, starting after `from` and
/// ending with it. Stops at the first whose line has the text: nothing after it has to be asked.
pub fn search(
    lines: &[EventLine],
    order: Option<&[u32]>,
    columns: &[ColumnSpec],
    wanted: &Wanted,
    from: Option<u64>,
    way: Way,
) -> Search {
    let count = order.map_or(lines.len(), <[u32]>::len);
    let line = |position: usize| match order {
        Some(order) => lines.get(order[position] as usize),
        None => lines.get(position),
    };
    let start = from.and_then(|from| (0..count).find(|at| line(*at).is_some_and(|line| line.number == from)));
    // How many come before the turn; the others follow.
    let first = match (start, way) {
        (None, _) => count,
        (Some(at), Way::Next) => count - at - 1,
        (Some(at), Way::Previous) => at,
    };
    let mut search = Search { before_turn: first, ..Search::default() };
    for step in 0..count {
        let position = match (way, step < first) {
            (Way::Next, true) => count - first + step,
            (Way::Next, false) => step - first,
            (Way::Previous, true) => first - 1 - step,
            (Way::Previous, false) => count - 1 - (step - first),
        };
        let Some(line) = line(position) else { continue };
        if wanted.is_in_line(line, columns) {
            search.otherwise = Some(line.number);
            break;
        }
        search.ask.push(line.number);
    }
    search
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

    fn lines() -> Vec<EventLine> {
        [(50, "Disk"), (40, "Netlogon"), (30, "Disk"), (20, "Tcpip"), (10, "Netlogon")]
            .map(|(number, source)| line(number, source))
            .into()
    }

    fn find(text: &str, order: Option<&[u32]>, from: Option<u64>, way: Way) -> Search {
        let columns = event_view::default_columns();
        search(&lines(), order, &columns, &Wanted::new(text).unwrap(), from, way)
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
    fn goes_after_the_chosen_event_and_ends_with_it() {
        let next = find("stopped", None, Some(30), Way::Next);
        assert_eq!(next, Search { ask: vec![20, 10, 50, 40, 30], otherwise: None, before_turn: 2 });
        assert!(!next.is_after_turn(2) && next.is_after_turn(3));
        let previous = find("stopped", None, Some(30), Way::Previous);
        assert_eq!(previous, Search { ask: vec![40, 50, 10, 20, 30], otherwise: None, before_turn: 2 });
    }

    #[test]
    fn without_a_chosen_event_starts_from_the_end_of_the_list() {
        assert_eq!(find("stopped", None, None, Way::Next).ask, [50, 40, 30, 20, 10]);
        let previous = find("stopped", None, None, Way::Previous);
        assert_eq!((previous.ask, previous.before_turn), (vec![10, 20, 30, 40, 50], 5));
        // Chosen, but no longer in the list.
        assert_eq!(find("stopped", None, Some(99), Way::Next).ask, [50, 40, 30, 20, 10]);
    }

    #[test]
    fn stops_at_the_first_line_that_has_the_text() {
        let next = find("NETLOGON", None, Some(40), Way::Next);
        assert_eq!((next.ask.as_slice(), next.otherwise), (&[30, 20][..], Some(10)));
        assert!(!next.is_after_turn(next.ask.len() + 1));
        let turned = find("netlogon", None, Some(10), Way::Next);
        assert_eq!((turned.ask.as_slice(), turned.otherwise), (&[50][..], Some(40)));
        assert!(turned.is_after_turn(turned.ask.len() + 1));
        // The only one that has it is the one already chosen.
        let itself = find("tcpip", None, Some(20), Way::Next);
        assert_eq!((itself.ask.len(), itself.otherwise), (4, Some(20)));
    }

    #[test]
    fn follows_the_order_of_the_list() {
        let order = [4, 1, 0, 2, 3];
        assert_eq!(find("stopped", Some(&order), Some(40), Way::Next).ask, [50, 30, 20, 10, 40]);
        assert_eq!(find("stopped", Some(&order), Some(40), Way::Previous).ask, [10, 20, 30, 50, 40]);
    }

    #[test]
    fn looks_only_at_the_columns_that_are_shown() {
        assert_eq!(find("7034", None, None, Way::Next).otherwise, Some(50));
        assert_eq!(find("2026-12-28 09:05:07", None, None, Way::Next).otherwise, Some(50));
        let columns: Vec<_> =
            event_view::default_columns().into_iter().filter(|spec| spec.column != EventColumn::Id).collect();
        let wanted = Wanted::new("7034").unwrap();
        let found = search(&lines(), None, &columns, &wanted, None, Way::Next);
        assert_eq!((found.ask.len(), found.otherwise), (5, None), "its sentence may have it");
        assert_eq!(search(&[], None, &columns, &wanted, None, Way::Previous), Search::default());
    }
}
