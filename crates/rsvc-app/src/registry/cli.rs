//! Headless command-line registry export (`rsvc-app.exe --registry-export <file> [key] [--format 5|4|text]`).
//!
//! Runs before any window or single-instance IPC is initialized, sharing `rsvc_engine::registry_long::export_sync`.

use crate::registry::{export, words};
use rsvc_core::registry::{RegistrySource, path::KeyPath};
use rsvc_engine::registry_long::{ExportFormat, export_sync};
use rsvc_platform::registry::{WindowsRegistry, local_file_time, to_code_page};
use std::{ffi::OsString, io::Write as _, path::PathBuf};

/// Validated arguments for `--registry-export`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportCli {
    pub file: PathBuf,
    pub roots: Vec<KeyPath>,
    pub format: ExportFormat,
}

/// Outcome of inspecting the process command line for `--registry-export`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseOutcome {
    /// `--registry-export` was not requested; continue starting the GUI app normally.
    NotRequested,
    Ready(ExportCli),
    Error(String),
}

const USAGE: &str = "Usage: --registry-export <file> [key] [--format 5|4|text]";

/// Parses command-line arguments (excluding `argv[0]`).
pub fn parse_args(args: &[OsString]) -> ParseOutcome {
    let Some(first) = args.first() else {
        return ParseOutcome::NotRequested;
    };
    if first != "--registry-export" {
        return ParseOutcome::NotRequested;
    }

    let mut file: Option<PathBuf> = None;
    let mut key_arg: Option<String> = None;
    let mut format: Option<ExportFormat> = None;
    let mut ix = 1;

    while ix < args.len() {
        let arg = &args[ix];
        if arg == "--format" {
            if format.is_some() {
                return ParseOutcome::Error(format!("Duplicate --format option. {USAGE}"));
            }
            let Some(val) = args.get(ix + 1).and_then(|v| v.to_str()) else {
                return ParseOutcome::Error(format!("Missing value after --format. {USAGE}"));
            };
            match parse_format(val) {
                Some(parsed) => format = Some(parsed),
                None => return ParseOutcome::Error(format!("Unknown format \"{val}\". {USAGE}")),
            }
            ix += 2;
            continue;
        }
        if let Some(text) = arg.to_str()
            && let Some(val) = text.strip_prefix("--format=")
        {
            if format.is_some() {
                return ParseOutcome::Error(format!("Duplicate --format option. {USAGE}"));
            }
            match parse_format(val) {
                Some(parsed) => format = Some(parsed),
                None => return ParseOutcome::Error(format!("Unknown format \"{val}\". {USAGE}")),
            }
            ix += 1;
            continue;
        }
        if arg.to_str().is_some_and(|s| s.starts_with("--")) {
            return ParseOutcome::Error(format!("Unknown option \"{}\". {USAGE}", arg.to_string_lossy()));
        }

        if file.is_none() {
            if arg.is_empty() {
                return ParseOutcome::Error(format!("Output file cannot be empty. {USAGE}"));
            }
            file = Some(PathBuf::from(arg));
        } else if key_arg.is_none() {
            let Some(text) = arg.to_str() else {
                return ParseOutcome::Error(format!("Registry key path is not valid UTF-8. {USAGE}"));
            };
            key_arg = Some(text.to_owned());
        } else {
            return ParseOutcome::Error(format!(
                "Unexpected argument \"{}\". {USAGE}",
                arg.to_string_lossy()
            ));
        }
        ix += 1;
    }

    let Some(file) = file else {
        return ParseOutcome::Error(format!("Missing output file. {USAGE}"));
    };
    let roots = match key_arg {
        None => export::everything_roots(),
        Some(raw) => match KeyPath::parse(&raw) {
            Some(parsed) => vec![parsed],
            None => return ParseOutcome::Error(format!("Not a key of the registry: {raw}")),
        },
    };

    ParseOutcome::Ready(ExportCli { file, roots, format: format.unwrap_or(ExportFormat::Reg5) })
}

fn parse_format(value: &str) -> Option<ExportFormat> {
    match value.to_ascii_lowercase().as_str() {
        "5" => Some(ExportFormat::Reg5),
        "4" => Some(ExportFormat::Reg4),
        "text" => Some(ExportFormat::Text),
        _ => None,
    }
}

/// Runs the export against `source` and returns `(exit_code, single_line_stderr_message)`:
/// `0` done, `1` failed (including admin-forbidden), `2` done with keys that could not be read.
pub fn run_export(
    cli: &ExportCli,
    source: &mut dyn RegistrySource,
    encode: &dyn Fn(&[u16]) -> Vec<u8>,
    format_time: &dyn Fn(u64) -> String,
) -> (i32, String) {
    match export_sync(source, &cli.roots, cli.format, &cli.file, encode, format_time) {
        Ok(exported) => {
            let code = if exported.closed_count > 0 { 2 } else { 0 };
            (code, words::export_done(&exported))
        }
        Err(msg) => (1, words::export_failed(&msg)),
    }
}

/// Checks `std::env::args_os()` and, if `--registry-export` was given, executes it headlessly, writes
/// one summary/error line to stderr (ignoring a closed pipe), and returns the exit code.
pub fn try_run_from_env() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match parse_args(&args) {
        ParseOutcome::NotRequested => None,
        ParseOutcome::Error(msg) => {
            let _ = writeln!(std::io::stderr(), "{msg}");
            Some(1)
        }
        ParseOutcome::Ready(cli) => {
            let mut reg = WindowsRegistry;
            let (code, line) = run_export(&cli, &mut reg, &to_code_page, &local_file_time);
            let _ = writeln!(std::io::stderr(), "{line}");
            Some(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::registry::{demo::Invented, value::Kind};
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
    };

    fn os(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    fn utf16z(text: &str) -> Vec<u8> {
        text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    fn fake_encode(units: &[u16]) -> Vec<u8> {
        String::from_utf16_lossy(units).into_bytes()
    }

    fn fake_time(ft: u64) -> String {
        format!("T{ft}")
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let id = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("rsvc-reg-cli-{tag}-{}-{id}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parser_handles_non_export_valid_forms_and_errors() {
        assert_eq!(parse_args(&os(&[])), ParseOutcome::NotRequested);
        assert_eq!(parse_args(&os(&["--services"])), ParseOutcome::NotRequested);

        assert_eq!(
            parse_args(&os(&["--registry-export", "all.reg"])),
            ParseOutcome::Ready(ExportCli {
                file: PathBuf::from("all.reg"),
                roots: export::everything_roots(),
                format: ExportFormat::Reg5,
            })
        );

        assert_eq!(
            parse_args(&os(&["--registry-export", "out.reg", r"HKLM\Software", "--format", "4"])),
            ParseOutcome::Ready(ExportCli {
                file: PathBuf::from("out.reg"),
                roots: vec![KeyPath::parse(r"HKLM\Software").unwrap()],
                format: ExportFormat::Reg4,
            })
        );

        assert_eq!(
            parse_args(&os(&["--registry-export", "--format=text", "out.txt", r"HKCU\Test"])),
            ParseOutcome::Ready(ExportCli {
                file: PathBuf::from("out.txt"),
                roots: vec![KeyPath::parse(r"HKCU\Test").unwrap()],
                format: ExportFormat::Text,
            })
        );

        assert_eq!(
            parse_args(&os(&["--registry-export", "out.reg", "--format", "5"])),
            ParseOutcome::Ready(ExportCli {
                file: PathBuf::from("out.reg"),
                roots: export::everything_roots(),
                format: ExportFormat::Reg5,
            })
        );

        for bad in [
            os(&["--registry-export"]),
            os(&["--registry-export", "out.reg", "not-a-key"]),
            os(&["--registry-export", "out.reg", "--format"]),
            os(&["--registry-export", "out.reg", "--format", "xml"]),
            os(&["--registry-export", "out.reg", "--unknown"]),
            os(&["--registry-export", "out.reg", r"HKLM\A", "extra"]),
            os(&["--registry-export", "out.reg", "--format", "5", "--format", "4"]),
        ] {
            assert!(matches!(parse_args(&bad), ParseOutcome::Error(_)), "expected error for {bad:?}");
        }
    }

    #[test]
    fn export_exit_codes_replace_existing_and_honor_forbidden() {
        let dir = TempDir::new("codes");
        let mut reg = Invented::new();
        let base = KeyPath::parse(r"HKLM\CliTest").unwrap();
        reg.set_value(&base, "Greeting", Kind::SZ, utf16z("hello"));

        // 0: clean export, also replaces an existing file via .part + rename.
        let out = dir.file("out.reg");
        fs::write(&out, b"old content").unwrap();
        let cli = ExportCli { file: out.clone(), roots: vec![base.clone()], format: ExportFormat::Reg5 };
        let (code, line) = run_export(&cli, &mut reg, &fake_encode, &fake_time);
        assert_eq!(code, 0, "{line}");
        assert!(!line.contains('\n'));
        assert!(!dir.file("out.reg.part").exists());
        let raw = fs::read(&out).unwrap();
        assert_eq!(&raw[..2], &[0xFF, 0xFE]);

        // 2: completed, but a subkey was denied.
        reg.deny(&KeyPath::parse(r"HKLM\CliTest\Secret").unwrap());
        let out2 = dir.file("partial.txt");
        let cli2 = ExportCli { file: out2.clone(), roots: vec![base.clone()], format: ExportFormat::Text };
        let (code2, line2) = run_export(&cli2, &mut reg, &fake_encode, &fake_time);
        assert_eq!(code2, 2, "{line2}");
        assert!(line2.contains("1 could not be read."), "{line2}");
        assert!(out2.is_file());

        // 1: missing or denied starting key fails and leaves an existing file untouched.
        let preserved = dir.file("existing.reg");
        fs::write(&preserved, b"do not touch").unwrap();
        let cli_missing = ExportCli {
            file: preserved.clone(),
            roots: vec![KeyPath::parse(r"HKLM\MissingBranch").unwrap()],
            format: ExportFormat::Reg5,
        };
        let (code_m, line_m) = run_export(&cli_missing, &mut reg, &fake_encode, &fake_time);
        assert_eq!(code_m, 1, "{line_m}");
        assert!(line_m.contains("There is no such key"), "{line_m}");
        assert_eq!(fs::read(&preserved).unwrap(), b"do not touch");

        let denied_root = KeyPath::parse(r"HKLM\DeniedBranch").unwrap();
        reg.deny(&denied_root);
        let cli_denied =
            ExportCli { file: preserved.clone(), roots: vec![denied_root], format: ExportFormat::Reg5 };
        let (code_d, line_d) = run_export(&cli_denied, &mut reg, &fake_encode, &fake_time);
        assert_eq!(code_d, 1, "{line_d}");
        assert!(line_d.contains("Access denied"), "{line_d}");
        assert_eq!(fs::read(&preserved).unwrap(), b"do not touch");

        // 1: forbidden by administrator -> fails and does not create output file.
        reg.forbid();
        let out3 = dir.file("forbidden.reg");
        let cli3 = ExportCli { file: out3.clone(), roots: vec![base], format: ExportFormat::Reg5 };
        let (code3, line3) = run_export(&cli3, &mut reg, &fake_encode, &fake_time);
        assert_eq!(code3, 1, "{line3}");
        assert!(!out3.exists());
    }
}
