//! The file with the history of the changes. It is written by the app, never by the program with administrator rights,
//! which must not write in a folder that belongs to the user.

use rsvc_core::{
    history::{History, Record, line},
    source::{HistoryStore, Problem},
};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
};

pub struct HistoryFile {
    path: PathBuf,
}

impl HistoryFile {
    /// `folder` is created at the first write.
    pub fn new(folder: &Path) -> Self {
        Self { path: folder.join("history.jsonl") }
    }

    /// No file means that nothing was changed yet. Any other error is not the same as an empty history.
    pub fn read(&self) -> io::Result<History> {
        match fs::read(&self.path) {
            // A damaged part must not hide the rest.
            Ok(bytes) => Ok(History::parse(&String::from_utf8_lossy(&bytes))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(History::default()),
            Err(error) => Err(error),
        }
    }

    /// Returns when the record is on the disk: a change starts only after that.
    pub fn add(&self, record: &Record) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut file = OpenOptions::new().create(true).read(true).append(true).open(&self.path)?;
        let mut text = line(record);
        // After a crash the last line can be cut: the new one must not become part of it.
        if file.seek(SeekFrom::End(0))? > 0 {
            let mut last = [0];
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                text.insert(0, '\n');
            }
        }
        // In one call, so that two windows of the app do not mix their lines.
        file.write_all(text.as_bytes())?;
        file.sync_data()
    }
}

impl HistoryStore for HistoryFile {
    fn read(&mut self) -> Result<History, Problem> {
        HistoryFile::read(self).map_err(problem)
    }

    fn add(&mut self, record: &Record) -> Result<(), Problem> {
        HistoryFile::add(self, record).map_err(problem)
    }
}

fn problem(error: io::Error) -> Problem {
    Problem { code: 0, message: error.to_string().into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::{change::Command, history::Outcome, model::TaskPath, time::LocalTime};

    /// A folder of its own, removed at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("rsvc-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn record(id: u64, outcome: Outcome) -> Record {
        Record {
            id,
            time: LocalTime { year: 2026, month: 12, day: 24, hour: 9, minute: 5 },
            name: "Attività".into(),
            commands: vec![Command::RunTask { path: TaskPath(r"\Contoso\Attività".into()) }],
            outcome,
            undoes: None,
        }
    }

    #[test]
    fn records_are_added_and_updated() {
        let folder = Folder::new("history");
        let file = HistoryFile::new(&folder.0.join("made at the first write"));
        assert_eq!(file.read().unwrap(), History::default());
        file.add(&record(1, Outcome::Pending)).unwrap();
        file.add(&record(1, Outcome::Done)).unwrap();
        file.add(&record(2, Outcome::Pending)).unwrap();
        let records = vec![record(1, Outcome::Done), record(2, Outcome::Pending)];
        assert_eq!(file.read().unwrap(), History { records, unreadable: 0 });
    }

    #[test]
    fn a_crash_in_the_middle_of_a_line() {
        let folder = Folder::new("history-cut");
        let file = HistoryFile::new(&folder.0);
        file.add(&record(1, Outcome::Done)).unwrap();
        file.add(&record(2, Outcome::Pending)).unwrap();
        let bytes = fs::read(&file.path).unwrap();
        // It can stop in the middle of a letter, too.
        let accent = bytes.iter().rposition(|byte| *byte == 0xC3).unwrap();
        fs::write(&file.path, &bytes[..=accent]).unwrap();
        file.add(&record(3, Outcome::Done)).unwrap();
        let history = file.read().unwrap();
        assert_eq!(history.records, [record(1, Outcome::Done), record(3, Outcome::Done)]);
        assert_eq!(history.unreadable, 1);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_an_empty_history() {
        let folder = Folder::new("history-denied");
        let file = HistoryFile::new(&folder.0);
        fs::create_dir_all(&file.path).unwrap();
        assert!(file.read().is_err() && file.add(&record(1, Outcome::Done)).is_err());
    }
}
