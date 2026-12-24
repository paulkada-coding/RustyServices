//! Which files a command line really runs. Used to decide who made an entry, so when in doubt the answer is "not
//! known": saying that something belongs to Windows would hide it from the user.

/// Programs of Windows that exist to run something else. The signature of the program says nothing about that.
const LAUNCHERS: [&str; 14] = [
    "conhost",
    "control",
    "dllhost",
    "explorer",
    "hh",
    "installutil",
    "mmc",
    "msbuild",
    "msiexec",
    "regasm",
    "regsvcs",
    "regsvr32",
    "rundll32",
    "runonce",
];
/// Like the launchers, but they understand whole commands: no list of files is ever complete.
const SHELLS: [&str; 13] = [
    "bash",
    "cmd",
    "cscript",
    "forfiles",
    "ftp",
    "mshta",
    "pcalua",
    "powershell",
    "powershell_ise",
    "pwsh",
    "wmic",
    "wscript",
    "wsl",
];
const RUNNABLE: [&str; 21] = [
    "appref-ms",
    "bat",
    "cmd",
    "com",
    "cpl",
    "dll",
    "exe",
    "hta",
    "inf",
    "jar",
    "js",
    "jse",
    "lnk",
    "msc",
    "msi",
    "ocx",
    "ps1",
    "py",
    "scr",
    "vbs",
    "wsf",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    /// What matters is the program itself.
    No,
    /// What matters is the files it is given.
    Launcher,
    Shell,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub program: String,
    pub host: Host,
    /// Files named in the arguments, as they are written.
    pub files: Vec<String>,
    /// The arguments contain something more than the files and simple options.
    pub more: bool,
}

/// Separates the program from its arguments as Windows does: without quotes, `C:\Program Files\a.exe -b` is tried at
/// each space. `exists` tells whether a file is there.
pub fn split(command: &str, exists: &dyn Fn(&str) -> bool) -> (String, String) {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        let (program, arguments) = rest.split_once('"').unwrap_or((rest, ""));
        return (program.trim().into(), arguments.trim().into());
    }
    let ends = command.match_indices(' ').map(|(ix, _)| ix).chain([command.len()]);
    for end in ends {
        let program = &command[..end];
        if exists(program) || exists(&format!("{program}.exe")) {
            return (program.into(), command[end..].trim().into());
        }
    }
    let (program, arguments) = command.split_once(' ').unwrap_or((command, ""));
    (program.into(), arguments.trim().into())
}

pub fn target(program: &str, arguments: &str) -> Target {
    let host = host(program);
    let mut files = Vec::new();
    let mut more = false;
    for word in words(arguments) {
        // `/i:C:\a.dll`, `--file=C:\a.dll`: the value counts. In `C:\a.dll` the colon is part of the path.
        let value = word.split_once('=').map_or(word.as_str(), |(_, value)| value);
        let value = match value.strip_prefix(['/', '-']).and_then(|option| option.split_once(':')) {
            Some((_, value)) => value,
            None => value,
        };
        // `a.dll,Function` for rundll32; in other programs a comma usually separates two values.
        let mut found = false;
        for part in value.split(',') {
            if is_runnable(part) {
                files.push(part.trim().trim_matches('"').to_owned());
                found = true;
            }
        }
        more |= !found && !word.starts_with(['/', '-']);
    }
    Target { program: program.into(), host, files, more }
}

fn host(program: &str) -> Host {
    let name = file_name(program).to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    if SHELLS.contains(&name) {
        Host::Shell
    } else if LAUNCHERS.contains(&name) {
        Host::Launcher
    } else {
        Host::No
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn is_runnable(text: &str) -> bool {
    let name = file_name(text.trim().trim_matches('"'));
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| RUNNABLE.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

/// Splits at the spaces that are not between quotes.
fn words(arguments: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quoted = false;
    for c in arguments.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => words.push(String::new()),
            c => words.last_mut().expect("never empty").push(c),
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_with_spaces() {
        let exists = |path: &str| path == r"C:\Program Files\A B\c.exe";
        let split = |command| split(command, &exists);
        let expected = |arguments: &str| (r"C:\Program Files\A B\c.exe".to_owned(), arguments.to_owned());
        assert_eq!(split(r#""C:\Program Files\A B\c.exe" -x "y z""#), expected(r#"-x "y z""#));
        assert_eq!(split(r"C:\Program Files\A B\c.exe -x"), expected("-x"));
        assert_eq!(split(r"C:\Program Files\A B\c -x"), (r"C:\Program Files\A B\c".into(), "-x".into()));
        assert_eq!(split("missing.exe -x"), ("missing.exe".into(), "-x".into()));
        assert_eq!(split(""), (String::new(), String::new()));
        assert_eq!(split("\"unfinished"), ("unfinished".into(), String::new()));
    }

    fn files(program: &str, arguments: &str) -> (Host, Vec<String>, bool) {
        let target = target(program, arguments);
        (target.host, target.files, target.more)
    }

    #[test]
    fn what_a_launcher_runs() {
        assert_eq!(
            files(r"%windir%\system32\rundll32.exe", "/d acproxy.dll,PerformAutochkOperations"),
            (Host::Launcher, vec!["acproxy.dll".into()], false)
        );
        assert!(files("RUNDLL32", "a.dll,Run evil").2);
        assert_eq!(
            files("regsvr32.exe", r#"/s /i:"C:\My Files\x.dll""#),
            (Host::Launcher, vec![r"C:\My Files\x.dll".into()], false)
        );
        assert_eq!(files("rundll32.exe", "javascript:alert(1)"), (Host::Launcher, vec![], true));
    }

    #[test]
    fn shells_are_recognized_however_they_are_written() {
        for program in ["cmd", "CMD.EXE", r"C:\Windows\System32\cmd.exe", r"C:/Windows/System32/cmd.exe"] {
            assert_eq!(target(program, "").host, Host::Shell, "{program}");
        }
        assert_eq!(target(r"C:\cmd\tool.exe", "").host, Host::No);
    }

    #[test]
    fn files_given_to_any_program() {
        assert_eq!(
            files("tool.exe", r"--run=C:\x\evil.exe -v"),
            (Host::No, vec![r"C:\x\evil.exe".into()], false)
        );
        assert_eq!(files("tool.exe", "start Service"), (Host::No, vec![], true));
        assert_eq!(files("svchost.exe", "-k netsvcs -p").1, Vec::<String>::new());
    }
}
