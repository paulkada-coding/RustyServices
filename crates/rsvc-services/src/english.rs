//! The English texts of the services. The registry has, for each text, the file and the number where Windows finds it in
//! every language that is installed; Windows itself only gives the one of its own language.

use rsvc_core::{
    english::{English, InEnglish},
    model::ServiceName,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{
            FindResourceExW, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW,
            LoadResource, LockResource, SizeofResource,
        },
    },
    core::{HSTRING, PCWSTR},
};
use windows_registry::LOCAL_MACHINE;

const ENGLISH: u16 = 0x409;
/// `RT_STRING`.
const TEXTS: u16 = 6;
/// How many texts are in each block of a file.
const IN_A_BLOCK: u16 = 16;

/// The texts do not change while the app runs, and the configurations are read again and again.
#[derive(Default)]
pub struct Texts(HashMap<String, InEnglish>);

impl Texts {
    /// `template`: the service that `name` is the copy of, for a user. Windows writes the name of a copy in its own language,
    /// and only the template still has it in the others.
    pub fn of(&mut self, name: &ServiceName, template: Option<&str>) -> English {
        let mut english = self.of_key(&name.0);
        if let Some(template) = template.filter(|_| english.name == InEnglish::OnlyOne) {
            english.name = self.of_key(template).name;
        }
        english
    }

    fn of_key(&mut self, name: &str) -> English {
        let key = LOCAL_MACHINE.open(format!(r"SYSTEM\CurrentControlSet\Services\{name}"));
        let mut text = |value: &str| match &key {
            // Without the value there is no text at all.
            Ok(key) => key.get_string(value).map_or(InEnglish::OnlyOne, |raw| self.text(raw)),
            Err(_) => InEnglish::Missing,
        };
        English { name: text("DisplayName"), description: text("Description"), replaced: None }
    }

    fn text(&mut self, raw: String) -> InEnglish {
        // Already the text, or the only one of an .inf file, which comes after the semicolon.
        if !raw.starts_with('@') || raw.to_lowercase().contains(".inf,") {
            return InEnglish::OnlyOne;
        }
        self.0
            .entry(raw)
            .or_insert_with_key(|raw| {
                let text = place(raw).and_then(|(file, id)| look_up(&file, id));
                text.map_or(InEnglish::Missing, |text| InEnglish::Found(text.into()))
            })
            .clone()
    }
}

/// `@%SystemRoot%\system32\spoolsv.exe,-1`: the file and the number.
fn place(raw: &str) -> Option<(PathBuf, u16)> {
    let (file, id) = raw.strip_prefix('@')?.rsplit_once(",-")?;
    let id = id.split(';').next()?.trim().parse().ok()?;
    let file = PathBuf::from(expand(file.trim().trim_matches('"')));
    // As Windows does with a name alone.
    let file = if file.is_absolute() { file } else { system_root().join("System32").join(file) };
    Some((file, id))
}

fn system_root() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from)
}

/// Puts the variables of the environment in place of their names.
fn expand(text: &str) -> String {
    let mut parts = text.split('%');
    let mut expanded = parts.next().unwrap_or_default().to_owned();
    while let Some(name) = parts.next() {
        match (std::env::var(name), parts.next()) {
            (Ok(value), Some(rest)) => expanded.extend([&value, rest]),
            (_, rest) => {
                expanded.extend(["%", name]);
                if let Some(rest) = rest {
                    expanded.extend(["%", rest]);
                }
            }
        }
    }
    expanded
}

/// In the file of the English texts next to `file`, or in `file` itself.
fn look_up(file: &Path, id: u16) -> Option<String> {
    let mut name = file.file_name()?.to_owned();
    name.push(".mui");
    let beside = file.parent()?.join("en-US").join(name);
    [beside.as_path(), file].into_iter().filter(|file| file.is_file()).find_map(|file| read(file, id))
}

fn read(file: &Path, id: u16) -> Option<String> {
    struct Library(HMODULE);
    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: it is open and nobody else closes it.
            let _ = unsafe { FreeLibrary(self.0) };
        }
    }
    // Only as data: nothing of the file runs.
    let how = LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE;
    // SAFETY: the path lives until the end of the call.
    let library = Library(unsafe { LoadLibraryExW(&HSTRING::from(file), None, how).ok()? });
    let number = |number: u16| PCWSTR(number as usize as *const u16);
    // SAFETY: numbers are allowed in place of names. The block is `size` bytes long, aligned, and lives as long as the
    // library, which is closed at the end of the function.
    let block = unsafe {
        let found = FindResourceExW(Some(library.0), number(TEXTS), number(id / IN_A_BLOCK + 1), ENGLISH);
        if found.is_invalid() {
            return None;
        }
        let size = SizeofResource(Some(library.0), found) as usize;
        let start = LockResource(LoadResource(Some(library.0), found).ok()?).cast::<u16>();
        if start.is_null() {
            return None;
        }
        std::slice::from_raw_parts(start, size / 2)
    };
    text_in(block, id % IN_A_BLOCK)
}

/// Each text comes after its length. An empty one is not there.
fn text_in(mut block: &[u16], ix: u16) -> Option<String> {
    for _ in 0..ix {
        let (&length, rest) = block.split_first()?;
        block = rest.get(length as usize..)?;
    }
    let (&length, rest) = block.split_first()?;
    let text = String::from_utf16_lossy(rest.get(..length as usize)?);
    let text = text.trim_end_matches('\0');
    (!text.is_empty()).then(|| text.to_owned())
}

/// They only read, so they are safe on any PC.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_a_text_is() {
        let root = system_root();
        let spooler = place(r"@%SystemRoot%\system32\spoolsv.exe,-1").unwrap();
        assert_eq!(spooler, (root.join(r"system32\spoolsv.exe"), 1));
        assert_eq!(place("@some.dll,-100;Words").unwrap(), (root.join(r"System32\some.dll"), 100));
        for raw in ["Words", "@some.dll", "@some.dll,-x", "@some.dll,-70000"] {
            assert_eq!(place(raw), None, "{raw}");
        }
        assert_eq!(expand("100% sure, 5%rsvc-none%"), "100% sure, 5%rsvc-none%");
    }

    #[test]
    fn a_text_in_a_block() {
        let block = [0, 2, 'H' as u16, 'i' as u16, 9];
        assert_eq!(text_in(&block, 0), None);
        assert_eq!(text_in(&block, 1).as_deref(), Some("Hi"));
        assert_eq!(text_in(&block, 2), None, "longer than the block");
        assert_eq!(text_in(&block, 3), None);
    }

    #[test]
    fn a_text_that_is_the_only_one() {
        let mut texts = Texts::default();
        for raw in ["Words", "@oem1.inf,%Name%;Words"] {
            assert_eq!(texts.text(raw.into()), InEnglish::OnlyOne);
        }
        assert_eq!(texts.text("@rsvc-none.dll,-1".into()), InEnglish::Missing);
    }

    /// On a Windows without English there may be none, and on some PCs a program has written a text of its own.
    #[test]
    fn the_real_ones() {
        let english = Texts::default().of(&ServiceName("Spooler".into()), None);
        let key = LOCAL_MACHINE.open(r"SYSTEM\CurrentControlSet\Services\Spooler").unwrap();
        for (value, text, start) in [
            ("DisplayName", english.name, "Print Spooler"),
            ("Description", english.description, "This service spools print jobs"),
        ] {
            let has_languages = key.get_string(value).unwrap().starts_with('@');
            assert_eq!(text != InEnglish::OnlyOne, has_languages, "{value}");
            if let InEnglish::Found(text) = text {
                assert!(text.starts_with(start), "{value}: {text}");
            }
        }
    }

    /// There may be no copies, as when nobody is signed in.
    #[test]
    fn a_copy_for_a_user_has_the_name_of_its_template() {
        let mut texts = Texts::default();
        let template = texts.of(&ServiceName("cbdhsvc".into()), None).name;
        let copy = ServiceName("cbdhsvc_rsvc-none".into());
        assert_eq!(texts.of(&copy, None).name, InEnglish::Missing);
        let key = LOCAL_MACHINE.open(r"SYSTEM\CurrentControlSet\Services").unwrap();
        for name in key.keys().unwrap().filter(|name| name.starts_with("cbdhsvc_")) {
            let copy = texts.of(&ServiceName(name.as_str().into()), Some("cbdhsvc"));
            assert_eq!(copy.name, template, "{name}");
        }
    }
}
