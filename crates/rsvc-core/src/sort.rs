//! Order of the list.

use crate::row::Row;
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Kind,
    State,
    Starts,
    Memory,
}

/// Positions of `rows` in the requested order. Equal rows are ordered by name, then by identity, so the
/// result is always the same for the same data.
pub fn sorted(rows: &[Row], key: SortKey, descending: bool) -> Vec<usize> {
    let names: Vec<String> = rows.iter().map(|row| row.name.to_lowercase()).collect();
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (&rows[a], &rows[b]);
        let by_name = || names[a].cmp(&names[b]);
        let main = match key {
            SortKey::Name => by_name(),
            SortKey::Kind => x.kind.cmp(&y.kind),
            SortKey::State => x.state.cmp(&y.state),
            SortKey::Starts => x.starts.cmp(&y.starts),
            SortKey::Memory => {
                let bytes = |row: &Row| row.memory.map(|memory| memory.bytes);
                match (bytes(x), bytes(y)) {
                    // Entries without a value stay at the bottom in both directions.
                    (Some(_), None) => return Ordering::Less,
                    (None, Some(_)) => return Ordering::Greater,
                    (x, y) => x.cmp(&y),
                }
            }
        };
        let main = if descending { main.reverse() } else { main };
        main.then_with(by_name).then_with(|| x.id.0.cmp(&y.id.0))
    });
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::row::{EntryKind, EntryState, Memory, RowId};

    fn row(id: u64, name: &str, state: EntryState, bytes: Option<u64>) -> Row {
        Row {
            id: RowId(id),
            kind: EntryKind::Service,
            name: name.into(),
            state,
            starts: "Manual".into(),
            memory: bytes.map(|bytes| Memory { bytes, shared_with: 0 }),
        }
    }

    fn rows() -> Vec<Row> {
        vec![
            row(1, "beta", EntryState::Stopped, None),
            row(2, "Alpha", EntryState::Running, Some(10)),
            row(3, "gamma", EntryState::Failed, Some(30)),
            row(4, "delta", EntryState::Running, Some(20)),
        ]
    }

    #[test]
    fn names_ignore_case() {
        assert_eq!(sorted(&rows(), SortKey::Name, false), [1, 0, 3, 2]);
        assert_eq!(sorted(&rows(), SortKey::Name, true), [2, 3, 0, 1]);
    }

    #[test]
    fn failures_come_first_and_ties_follow_the_name() {
        assert_eq!(sorted(&rows(), SortKey::State, false), [2, 1, 3, 0]);
    }

    #[test]
    fn missing_memory_is_last_in_both_directions() {
        assert_eq!(sorted(&rows(), SortKey::Memory, false), [1, 3, 2, 0]);
        assert_eq!(sorted(&rows(), SortKey::Memory, true), [2, 3, 1, 0]);
    }
}
