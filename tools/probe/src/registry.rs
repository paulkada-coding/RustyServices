//! Measurements of reading the registry through `WindowsRegistry`, and a lossless dump of a branch for
//! comparing against Windows. Read-only.

use crate::milliseconds;
use rsvc_core::{
    registry::{
        MOST_DATA, RegistrySource,
        path::{KeyPath, Name, Root, cmp_names},
        tree::Tree,
    },
    source::SourceError,
};
use rsvc_platform::registry::WindowsRegistry;
use std::{
    io::{self, BufWriter, Write},
    time::Instant,
};

/// Windows registry maximum nesting depth, preventing infinite recursion on any strange structure.
const MAX_DEPTH: usize = 512;

/// Measures the main registry operations (first run and median of five). Prints only durations and counts.
pub fn measure() {
    let mut reg = WindowsRegistry;
    println!("Registry (first / median of 5)");

    let hkcr = KeyPath::root(Root::ClassesRoot);
    let interface = path(Root::ClassesRoot, &["Interface"]);
    let winners = path(
        Root::LocalMachine,
        &["SOFTWARE", "Microsoft", "Windows", "CurrentVersion", "SideBySide", "Winners"],
    );
    let services = path(Root::LocalMachine, &["SYSTEM", "CurrentControlSet", "Services"]);
    let folders = path(
        Root::LocalMachine,
        &["SOFTWARE", "Microsoft", "Windows", "CurrentVersion", "Installer", "Folders"],
    );

    let (first, median, interface_keys) = bench(|| reg.keys(&interface));
    print_count(r"HKCR\Interface keys", &interface_keys, Vec::len, first, median);

    let (first, median, winners_keys) = bench(|| reg.keys(&winners));
    print_count(r"SideBySide\Winners keys", &winners_keys, Vec::len, first, median);

    let (first, median, hkcr_keys) = bench(|| reg.keys(&hkcr));
    print_count("HKCR keys", &hkcr_keys, Vec::len, first, median);

    let (first, median, services_keys) = bench(|| reg.keys(&services));
    print_count("Services keys", &services_keys, Vec::len, first, median);

    let first_fifty: Vec<KeyPath> = hkcr_keys
        .as_ref()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .take(50)
        .map(|name| hkcr.child(name))
        .collect();
    let (first, median, arrows_ok) = bench(|| {
        let mut ok = 0usize;
        for child in &first_fifty {
            if reg.key(child).is_ok() {
                ok += 1;
            }
        }
        ok
    });
    println!(
        "  {:36} {:6}/{} ok   {:7.2} ms / {:7.2} ms",
        "HKCR first 50 arrows",
        arrows_ok,
        first_fifty.len(),
        first,
        median
    );

    let (first, median, folder_values) = bench(|| reg.values(&folders, 1024));
    print_count(r"Installer\Folders values (1,024 B)", &folder_values, Vec::len, first, median);

    if let Ok(names) = interface_keys {
        let count = names.len();
        let (first, median, ()) = bench_with_setup(
            || {
                let mut tree = Tree::new();
                tree.open(&hkcr);
                tree.children(&hkcr, Ok(vec![Name::from("Interface")]));
                tree.open(&interface);
                (tree, names.clone())
            },
            |(mut tree, batch)| {
                tree.children(&interface, Ok(batch));
            },
        );
        println!(
            "  {:36} {:8}       {:7.2} ms / {:7.2} ms",
            r"Tree::children (HKCR\Interface)", count, first, median
        );
    }
}

/// Dumps `key` and everything below it to stdout without following links.
pub fn dump(text: &str) {
    let Some(root) = KeyPath::parse(text) else {
        eprintln!("Not a valid registry key path: {text}");
        std::process::exit(1);
    };
    let mut reg = WindowsRegistry;
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let result = dump_from(&mut reg, &root, &mut out).and_then(|()| out.flush());
    if let Err(error) = result
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        eprintln!("Failed to write output: {error}");
        std::process::exit(1);
    }
}

fn dump_from(source: &mut impl RegistrySource, path: &KeyPath, out: &mut impl Write) -> io::Result<()> {
    dump_walk(source, path, 0, out)
}

fn dump_walk(
    source: &mut impl RegistrySource,
    path: &KeyPath,
    depth: usize,
    out: &mut impl Write,
) -> io::Result<()> {
    let units = path_units(path);
    let info = match source.key(path) {
        Ok(info) => info,
        Err(error) => return write_error(out, &units, &error),
    };
    if let Some(target) = &info.link {
        out.write_all(b"L\t")?;
        write_utf16_hex(out, &units)?;
        out.write_all(b"\t")?;
        write_utf16_hex(out, target.units())?;
        return out.write_all(b"\n");
    }
    out.write_all(b"K\t")?;
    write_utf16_hex(out, &units)?;
    writeln!(out, "\t{}\t{}", info.keys, info.values)?;

    match source.values(path, MOST_DATA) {
        Ok(mut values) => {
            values.sort_by(|a, b| cmp_names(&a.name, &b.name));
            for value in &values {
                out.write_all(b"V\t")?;
                write_utf16_hex(out, &units)?;
                out.write_all(b"\t")?;
                write_utf16_hex(out, value.name.units())?;
                write!(out, "\t{}\t{}\t", value.kind.0, value.size)?;
                write_bytes_hex(out, &value.data)?;
                out.write_all(b"\n")?;
            }
        }
        Err(error) => write_error(out, &units, &error)?,
    }

    match source.keys(path) {
        Ok(mut children) => {
            if depth < MAX_DEPTH {
                children.sort_by(cmp_names);
                for child in &children {
                    dump_walk(source, &path.child(child), depth + 1, out)?;
                }
            }
        }
        Err(error) => write_error(out, &units, &error)?,
    }
    Ok(())
}

fn write_error(out: &mut impl Write, path_units: &[u16], error: &SourceError) -> io::Result<()> {
    out.write_all(b"E\t")?;
    write_utf16_hex(out, path_units)?;
    match error {
        SourceError::Denied => out.write_all(b"\tdenied\n"),
        SourceError::NotFound => out.write_all(b"\tnotfound\n"),
        SourceError::Failed(problem) => writeln!(out, "\t{}", problem.code),
    }
}

/// Full text of `path` with long root name as raw UTF-16 units so nothing is lost.
fn path_units(path: &KeyPath) -> Vec<u16> {
    let mut units: Vec<u16> = path.root.name().encode_utf16().collect();
    for part in path.names.iter() {
        units.push(u16::from(b'\\'));
        units.extend_from_slice(part.units());
    }
    units
}

fn write_utf16_hex(out: &mut impl Write, units: &[u16]) -> io::Result<()> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut buf = [0u8; 256];
    for chunk in units.chunks(64) {
        for (ix, &unit) in chunk.iter().enumerate() {
            let [lo, hi] = unit.to_le_bytes();
            buf[ix * 4] = HEX[(lo >> 4) as usize];
            buf[ix * 4 + 1] = HEX[(lo & 0x0F) as usize];
            buf[ix * 4 + 2] = HEX[(hi >> 4) as usize];
            buf[ix * 4 + 3] = HEX[(hi & 0x0F) as usize];
        }
        out.write_all(&buf[..chunk.len() * 4])?;
    }
    Ok(())
}

fn write_bytes_hex(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut buf = [0u8; 256];
    for chunk in bytes.chunks(128) {
        for (ix, &byte) in chunk.iter().enumerate() {
            buf[ix * 2] = HEX[(byte >> 4) as usize];
            buf[ix * 2 + 1] = HEX[(byte & 0x0F) as usize];
        }
        out.write_all(&buf[..chunk.len() * 2])?;
    }
    Ok(())
}

fn path(root: Root, parts: &[&str]) -> KeyPath {
    KeyPath { root, names: parts.iter().copied().map(Name::from).collect::<Vec<_>>().into() }
}

/// Runs `call` five times, returning the first duration, the median of the five, and the last result.
fn bench<T>(mut call: impl FnMut() -> T) -> (f64, f64, T) {
    let start = Instant::now();
    let mut last = call();
    let first = milliseconds(start);
    let mut times = [first, 0.0, 0.0, 0.0, 0.0];
    for slot in &mut times[1..] {
        let start = Instant::now();
        last = call();
        *slot = milliseconds(start);
    }
    times.sort_by(f64::total_cmp);
    (first, times[2], last)
}

/// Like [`bench`], preparing input outside the timed section on each of the five runs.
fn bench_with_setup<S, T>(mut setup: impl FnMut() -> S, mut call: impl FnMut(S) -> T) -> (f64, f64, T) {
    let input = setup();
    let start = Instant::now();
    let mut last = call(input);
    let first = milliseconds(start);
    let mut times = [first, 0.0, 0.0, 0.0, 0.0];
    for slot in &mut times[1..] {
        let input = setup();
        let start = Instant::now();
        last = call(input);
        *slot = milliseconds(start);
    }
    times.sort_by(f64::total_cmp);
    (first, times[2], last)
}

fn print_count<T>(
    label: &str,
    result: &Result<T, SourceError>,
    count: impl FnOnce(&T) -> usize,
    first: f64,
    median: f64,
) {
    match result {
        Ok(value) => println!("  {label:36} {:8}       {first:7.2} ms / {median:7.2} ms", count(value)),
        Err(error) => println!("  {label:36} {error:?}  {first:7.2} ms / {median:7.2} ms"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::registry::{demo::Invented, value::Kind};

    fn utf16_hex(text: &str) -> String {
        let mut out = Vec::new();
        let units: Vec<u16> = text.encode_utf16().collect();
        write_utf16_hex(&mut out, &units).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn dump_writes_keys_values_links_and_errors_without_following_links() {
        let mut reg = Invented::new();
        let base = KeyPath::parse(r"HKLM\Test").unwrap();
        let link = base.child(&Name::from("Link"));
        let denied = base.child(&Name::from("Denied"));
        reg.set_value(&base, "Num", Kind::DWORD, 60u32.to_le_bytes())
            .link(&link, r"\Registry\Machine\Elsewhere")
            .set_value(&link, "Hidden", Kind::DWORD, 1u32.to_le_bytes())
            .add_key(&link.child(&Name::from("Inside")))
            .deny(&denied);

        let mut buf = Vec::new();
        dump_from(&mut reg, &base, &mut buf).unwrap();
        let text = String::from_utf8(buf).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let base_hex = utf16_hex(r"HKEY_LOCAL_MACHINE\Test");
        let denied_hex = utf16_hex(r"HKEY_LOCAL_MACHINE\Test\Denied");
        let link_hex = utf16_hex(r"HKEY_LOCAL_MACHINE\Test\Link");
        let target_hex = utf16_hex(r"\Registry\Machine\Elsewhere");
        assert_eq!(
            lines,
            vec![
                format!("K\t{base_hex}\t2\t1"),
                format!("V\t{base_hex}\t{}\t4\t4\t3c000000", utf16_hex("Num")),
                format!("E\t{denied_hex}\tdenied"),
                format!("L\t{link_hex}\t{target_hex}"),
            ]
        );
    }
}
