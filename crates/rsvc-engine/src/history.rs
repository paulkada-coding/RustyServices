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

    /// Writes the definition of a task in the folder `deleted`, and returns when it is on the disk: the task is deleted only
    /// after that.
    pub fn keep_definition(&self, id: u64, name: &str, xml: &str) -> io::Result<()> {
        let folder = self.path.with_file_name("deleted");
        fs::create_dir_all(&folder)?;
        let mut copy = 1;
        let (path, mut file) = loop {
            let path = folder.join(file_name(id, name, copy));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => break (path, file),
                // If the history was lost the numbers start again, but the old copies must stay.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && copy < 1000 => copy += 1,
                Err(error) => return Err(error),
            }
        };
        let result = file.write_all(&utf16(xml)).and_then(|()| file.sync_all());
        if result.is_err() {
            // Half of a definition must not be taken for a copy.
            drop(file);
            let _ = fs::remove_file(path);
        }
        result
    }
}

/// With the mark at the beginning, as Windows wants for the texts that say `encoding="UTF-16"`.
fn utf16(text: &str) -> Vec<u8> {
    [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect()
}

/// "12 Backup.xml". Whoever made the task chose its name: it can be neither a path nor something that cannot be read. The
/// number at the beginning also avoids the names that Windows keeps for itself, such as `CON`.
fn file_name(id: u64, name: &str, copy: u32) -> String {
    let safe = |c: char| match c {
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
        // They cannot be seen, or change the order of the others.
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' => '_',
        c if c.is_control() => '_',
        c => c,
    };
    let name: String = name.chars().take(100).map(safe).collect();
    match copy {
        1 => format!("{id} {name}.xml"),
        _ => format!("{id} {name} ({copy}).xml"),
    }
}

impl HistoryStore for HistoryFile {
    fn read(&mut self) -> Result<History, Problem> {
        HistoryFile::read(self).map_err(problem)
    }

    fn add(&mut self, record: &Record) -> Result<(), Problem> {
        HistoryFile::add(self, record).map_err(problem)
    }

    fn keep_definition(&mut self, id: u64, name: &str, xml: &str) -> Result<(), Problem> {
        HistoryFile::keep_definition(self, id, name, xml).map_err(problem)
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
    fn the_definition_of_a_deleted_task_is_kept() {
        let folder = Folder::new("history-deleted");
        let file = HistoryFile::new(&folder.0);
        file.keep_definition(3, "Attività", "<Task>è</Task>").unwrap();
        let read = |name: &str| fs::read(folder.0.join("deleted").join(name)).unwrap();
        let bytes = read("3 Attività.xml");
        assert_eq!(&bytes[..6], &[0xFF, 0xFE, b'<', 0, b'T', 0]);
        assert_eq!(&bytes[14..16], &[0xE8, 0], "{bytes:?}");
        file.keep_definition(3, "Attività", "other").unwrap();
        assert_eq!(read("3 Attività.xml"), bytes, "the first one is not touched");
        assert_eq!(read("3 Attività (2).xml").len(), 12);
    }

    #[test]
    fn the_name_of_a_task_cannot_choose_the_place_of_the_file() {
        assert_eq!(file_name(1, r"..\..\a:b", 1), "1 .._.._a_b.xml");
        assert_eq!(file_name(1, "C:/x\n\u{202E}?", 1), "1 C__x___.xml");
        assert_eq!(file_name(1, "CON", 2), "1 CON (2).xml");
        assert!(file_name(u64::MAX, &"😀".repeat(500), 999).encode_utf16().count() < 255);
    }

    #[test]
    fn a_copy_that_cannot_be_written_is_an_error() {
        let folder = Folder::new("history-full");
        fs::create_dir_all(&folder.0).unwrap();
        // A file where the folder should be.
        fs::write(folder.0.join("deleted"), "").unwrap();
        assert!(HistoryFile::new(&folder.0).keep_definition(1, "T", "x").is_err());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_an_empty_history() {
        let folder = Folder::new("history-denied");
        let file = HistoryFile::new(&folder.0);
        fs::create_dir_all(&file.path).unwrap();
        assert!(file.read().is_err() && file.add(&record(1, Outcome::Done)).is_err());
    }
}
