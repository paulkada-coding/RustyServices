//! Measurements of reading the registry through `WindowsRegistry`, and a lossless dump of a branch for
//! comparing against Windows. Read-only.

use crate::milliseconds;
use rsvc_core::{
    registry::{
        MOST_DATA, RegistrySource,
        export::{Exporter, Format},
        find::{Query, Search, What},
        path::{KeyPath, Name, Root, cmp_names},
        print::{Pages, Printed},
        resources::{decode_full_descriptor, decode_requirements_list, decode_resource_list},
        security::Account,
        shown::visible,
        tree::Tree,
        value::Kind,
        walk::{Step, Walk},
    },
    source::SourceError,
};
use rsvc_platform::{
    print as platform_print,
    registry::{WindowsRegistry, local_file_time, to_code_page},
};
use std::{
    fs::OpenOptions,
    io::{self, BufWriter, Write},
    path::Path,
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

/// Exports `key` (or `"all"` for `HKEY_LOCAL_MACHINE` and `HKEY_USERS`) to a new `file` in `.reg` v5
/// (default), `.reg` v4 (`"4"`), or text (`"text"`).
pub fn export(key: &str, file: &str, format: Option<&str>) {
    let roots = parse_export_roots(key);
    let export_format = match format {
        None => Format::Reg5,
        Some("4") => Format::Reg4 { encode: &to_code_page },
        Some("text") => Format::Text { format_time: &local_file_time },
        Some(other) => {
            eprintln!("Unknown export format {other:?}: expected 4 or text.");
            std::process::exit(1);
        }
    };
    let handle = match OpenOptions::new().write(true).create_new(true).open(file) {
        Ok(handle) => handle,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            eprintln!("Refusing to overwrite existing file: {file}");
            std::process::exit(1);
        }
        Err(error) => {
            eprintln!("Failed to create {file}: {error}");
            std::process::exit(1);
        }
    };
    let mut reg = WindowsRegistry;
    let mut out = BufWriter::new(handle);
    let mut exporter = Exporter::new(&roots, export_format);
    let start = Instant::now();
    let result = (|| -> io::Result<()> {
        while exporter.step(&mut reg, &mut out)? {}
        out.flush()
    })();
    if let Err(error) = result {
        eprintln!("Export failed: {error}");
        std::process::exit(1);
    }
    let elapsed = milliseconds(start);
    let report = exporter.into_report();
    println!(
        "Exported {} keys, {} values, {} closed, {} links, {} too big in {elapsed:.1} ms",
        report.keys, report.values, report.closed_count, report.links_count, report.too_big
    );
}

/// Searches `key` for `text` and prints each match as `key\tkind\tname`, then counters and duration.
pub fn find(key: &str, text: &str, options: &[&str]) {
    let root = parse_key_or_exit(key);
    let Some(query) = parse_find_query(text, options) else {
        eprintln!("Usage: --registry-find <key> <text> [keys|names|data|all] [whole]");
        std::process::exit(1);
    };
    let mut reg = WindowsRegistry;
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let start = Instant::now();
    let result = find_to(&mut reg, &root, query, &mut out).and_then(|search| {
        let elapsed = milliseconds(start);
        writeln!(
            out,
            "Found {} ({} keys read, {} closed, {} not searched{}) in {elapsed:.1} ms",
            search.found_count(),
            search.keys_read(),
            search.closed(),
            search.not_searched(),
            if search.reached_limit() { ", limit reached" } else { "" },
        )?;
        out.flush()
    });
    if let Err(error) = result
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        eprintln!("Failed to write output: {error}");
        std::process::exit(1);
    }
}

/// Walks `key` and decodes every hardware resource value (kinds 8, 9, and 10), reporting any errors.
pub fn resources(key: &str) {
    let root = parse_key_or_exit(key);
    let mut reg = WindowsRegistry;
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let start = Instant::now();
    let result = check_resources(&mut reg, &root, &mut out).and_then(|summary| {
        let elapsed = milliseconds(start);
        writeln!(
            out,
            "Decoded {}, {} errors ({} keys read, {} closed) in {elapsed:.1} ms",
            summary.decoded, summary.errors, summary.keys_read, summary.closed
        )?;
        out.flush()
    });
    if let Err(error) = result
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        eprintln!("Failed to write output: {error}");
        std::process::exit(1);
    }
}

/// Prints `key` (or `"all"`) to a new PDF `file` using `"Microsoft Print to PDF"`.
pub fn print_pdf(key: &str, file: &str) {
    let dest = Path::new(file);
    if dest.exists() {
        eprintln!("Refusing to overwrite existing file: {file}");
        std::process::exit(1);
    }
    let roots = parse_export_roots(key);
    let mut printer = match platform_print::to_file("Microsoft Print to PDF", dest) {
        Ok(printer) => printer,
        Err(err) => {
            eprintln!("Print failed: {err:?}");
            std::process::exit(1);
        }
    };
    let title = match roots.as_slice() {
        [single] => single.text(),
        _ => "Registry".to_owned(),
    };
    if let Err(err) = printer.start(&title) {
        eprintln!("Could not start print job: {err:?}");
        std::process::exit(1);
    }
    let (columns, lines) = printer.size();
    let mut reg = WindowsRegistry;
    let start = Instant::now();
    let result = print_roots(&mut reg, &roots, &local_file_time, columns, lines, |page| printer.page(page));
    match result {
        Ok(report) => {
            if let Err(err) = printer.end() {
                eprintln!("Could not finish print job: {err:?}");
                std::process::exit(1);
            }
            let elapsed = milliseconds(start);
            println!(
                "Printed {} keys, {} pages, {} closed, {} links, {} too big in {elapsed:.1} ms",
                report.keys, report.pages, report.closed_count, report.links_count, report.too_big
            );
        }
        Err(err) => {
            printer.abort();
            eprintln!("Print failed: {err}");
            std::process::exit(1);
        }
    }
}

fn print_roots(
    source: &mut impl RegistrySource,
    roots: &[KeyPath],
    format_time: &dyn Fn(u64) -> String,
    columns: usize,
    lines: usize,
    mut emit_page: impl FnMut(&[String]) -> Result<(), SourceError>,
) -> Result<Printed, String> {
    let footer = match roots {
        [single] => single.text(),
        many => many.iter().map(KeyPath::text).collect::<Vec<_>>().join(", "),
    };
    let mut exporter = Exporter::new(roots, Format::Text { format_time });
    let mut pages = Pages::new(footer, columns, lines);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let more = exporter.step(source, &mut buf).map_err(|err| err.to_string())?;
        pages.push_bytes(&buf, &mut emit_page).map_err(|err| format!("{err:?}"))?;
        if !more {
            break;
        }
    }
    pages.finish(&mut emit_page).map_err(|err| format!("{err:?}"))?;
    let total_pages = pages.pages_emitted();
    Ok(Printed::from_exported(exporter.into_report(), total_pages))
}

/// Prints the security descriptor of `key`: owner first, then one line per ACE
/// (`account sid\tallow/deny\t0xrights\tapplies\tinherited`).
pub fn security(key: &str) {
    let root = parse_key_or_exit(key);
    let mut reg = WindowsRegistry;
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let result = security_to(&mut reg, &root, &mut out).and_then(|()| out.flush());
    if let Err(error) = result
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        eprintln!("Failed to read security descriptor: {error}");
        std::process::exit(1);
    }
}

fn parse_export_roots(text: &str) -> Vec<KeyPath> {
    if text.eq_ignore_ascii_case("all") {
        vec![KeyPath::root(Root::LocalMachine), KeyPath::root(Root::Users)]
    } else {
        vec![parse_key_or_exit(text)]
    }
}

fn format_account(account: &Account) -> String {
    match &account.name {
        Some(name) => format!("{name} {}", account.sid),
        None => account.sid.clone(),
    }
}

fn security_to(source: &mut impl RegistrySource, key: &KeyPath, out: &mut impl Write) -> io::Result<()> {
    let desc = source.security(key).map_err(|err| io::Error::other(format!("{err:?}")))?;
    let owner = desc.owner.as_ref().map_or_else(|| "-".to_owned(), format_account);
    writeln!(out, "owner\t{owner}")?;
    if desc.no_list {
        writeln!(out, "no_list\ttrue")?;
        return Ok(());
    }
    for entry in &desc.entries {
        writeln!(
            out,
            "{}\t{}\t0x{:08x}\t{}\t{}",
            format_account(&entry.account),
            if entry.allow { "allow" } else { "deny" },
            entry.rights,
            entry.applies.words(),
            if entry.inherited { "inherited" } else { "direct" },
        )?;
    }
    if desc.unknown_entries > 0 {
        writeln!(out, "unknown\t{}", desc.unknown_entries)?;
    }
    Ok(())
}

fn parse_key_or_exit(text: &str) -> KeyPath {
    match KeyPath::parse(text) {
        Some(root) => root,
        None => {
            eprintln!("Not a valid registry key path: {text}");
            std::process::exit(1);
        }
    }
}

fn parse_find_query(text: &str, options: &[&str]) -> Option<Query> {
    let (scope, whole) = match options {
        [] => ("all", false),
        ["whole"] => ("all", true),
        [scope @ ("keys" | "names" | "data" | "all")] => (*scope, false),
        [scope @ ("keys" | "names" | "data" | "all"), "whole"] => (*scope, true),
        _ => return None,
    };
    Some(Query {
        text: text.to_owned(),
        keys: matches!(scope, "keys" | "all"),
        values: matches!(scope, "names" | "all"),
        data: matches!(scope, "data" | "all"),
        whole,
    })
}

fn find_to(
    source: &mut impl RegistrySource,
    root: &KeyPath,
    query: Query,
    out: &mut impl Write,
) -> io::Result<Search> {
    let mut search = Search::new(root, query);
    loop {
        let step = search.step(source);
        for item in step.found {
            let key_text = visible_path(&item.key);
            match item.what {
                What::Key => writeln!(out, "{key_text}\tkey\t")?,
                What::Value(name) => writeln!(out, "{key_text}\tvalue\t{}", visible(name.units()))?,
                What::Data(name) => writeln!(out, "{key_text}\tdata\t{}", visible(name.units()))?,
            }
        }
        if step.done {
            return Ok(search);
        }
    }
}

#[derive(Default)]
struct ResourceSummary {
    decoded: usize,
    errors: usize,
    keys_read: usize,
    closed: usize,
}

fn check_resources(
    source: &mut impl RegistrySource,
    root: &KeyPath,
    out: &mut impl Write,
) -> io::Result<ResourceSummary> {
    let mut walk = Walk::new(root);
    let mut summary = ResourceSummary::default();
    while let Some(step) = walk.next(source) {
        match step {
            Step::Closed { .. } => summary.closed += 1,
            Step::Key { path, values, .. } => {
                summary.keys_read += 1;
                let Ok(values) = values else { continue };
                for value in values {
                    if !matches!(
                        value.kind,
                        Kind::RESOURCE_LIST
                            | Kind::FULL_RESOURCE_DESCRIPTOR
                            | Kind::RESOURCE_REQUIREMENTS_LIST
                    ) {
                        continue;
                    }
                    let name = value.name.clone();
                    let kind = value.kind;
                    let size = value.size;
                    let whole = if value.is_whole() {
                        Ok(value)
                    } else {
                        source.whole(&path, &name).map_err(|err| format!("{err:?}"))
                    };
                    let check = match whole {
                        Ok(seen) if !seen.is_whole() => Err("value exceeds 64 MB".to_owned()),
                        Ok(seen) => {
                            let res = match seen.kind {
                                Kind::RESOURCE_LIST => decode_resource_list(&seen.data).map(|_| ()),
                                Kind::FULL_RESOURCE_DESCRIPTOR => {
                                    decode_full_descriptor(&seen.data).map(|_| ())
                                }
                                _ => decode_requirements_list(&seen.data).map(|_| ()),
                            };
                            res.map_err(|err| err.to_string())
                        }
                        Err(err) => Err(err),
                    };
                    match check {
                        Ok(()) => summary.decoded += 1,
                        Err(err) => {
                            summary.errors += 1;
                            writeln!(
                                out,
                                "{}\t{}\t{}\t{size}\t{err}",
                                visible_path(&path),
                                visible(name.units()),
                                kind.name(),
                            )?;
                        }
                    }
                }
            }
        }
    }
    Ok(summary)
}

fn visible_path(path: &KeyPath) -> String {
    let mut out = path.root.name().to_owned();
    for part in path.names.iter() {
        out.push('\\');
        out.push_str(&visible(part.units()));
    }
    out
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
        SourceError::InvalidQuery(reason) => writeln!(out, "\t{reason}"),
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

    #[test]
    fn parse_find_query_handles_scopes_and_whole() {
        assert_eq!(
            parse_find_query("abc", &[]),
            Some(Query { text: "abc".into(), keys: true, values: true, data: true, whole: false })
        );
        assert_eq!(
            parse_find_query("abc", &["whole"]),
            Some(Query { text: "abc".into(), keys: true, values: true, data: true, whole: true })
        );
        assert_eq!(
            parse_find_query("abc", &["names", "whole"]),
            Some(Query { text: "abc".into(), keys: false, values: true, data: false, whole: true })
        );
        assert_eq!(parse_find_query("abc", &["bad"]), None);
        assert_eq!(parse_find_query("abc", &["keys", "extra"]), None);
    }

    #[test]
    fn find_and_resources_helpers_format_lines_and_errors() {
        let mut reg = Invented::new();
        let base = KeyPath::parse(r"HKLM\Probe").unwrap();
        let child = base.child(&Name::from("Match"));
        reg.set_value(&base, "GoodList", Kind::RESOURCE_LIST, 0u32.to_le_bytes())
            .set_value(&base, "BadFull", Kind::FULL_RESOURCE_DESCRIPTOR, [1, 2, 3])
            .set_value(&child, "Val", Kind::DWORD, 42u32.to_le_bytes());

        let mut find_out = Vec::new();
        let q = parse_find_query("match", &["keys"]).unwrap();
        let search = find_to(&mut reg, &base, q, &mut find_out).unwrap();
        assert_eq!(search.found_count(), 1);
        assert_eq!(String::from_utf8(find_out).unwrap(), "HKEY_LOCAL_MACHINE\\Probe\\Match\tkey\t\n");

        let mut res_out = Vec::new();
        let summary = check_resources(&mut reg, &base, &mut res_out).unwrap();
        assert_eq!(summary.decoded, 1);
        assert_eq!(summary.errors, 1);
        let text = String::from_utf8(res_out).unwrap();
        assert!(text.starts_with("HKEY_LOCAL_MACHINE\\Probe\tBadFull\tREG_FULL_RESOURCE_DESCRIPTOR\t3\t"));
    }

    #[test]
    fn export_all_selects_hklm_and_hku_and_security_formats_owner_first() {
        assert_eq!(
            parse_export_roots("all"),
            vec![KeyPath::root(Root::LocalMachine), KeyPath::root(Root::Users)]
        );
        let mut reg = Invented::example();
        let sync = KeyPath::parse(r"HKLM\SOFTWARE\Example\Sync").unwrap();
        let mut out = Vec::new();
        security_to(&mut reg, &sync, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], r"owner	NT AUTHORITY\SYSTEM S-1-5-18");
        assert_eq!(
            lines[1],
            "NT AUTHORITY\\SYSTEM S-1-5-18\tallow\t0x000f003f\tThis key and subkeys\tinherited"
        );
        assert_eq!(lines[4], "S-1-5-21-1-2-3-999\tdeny\t0x000f003f\tThis key only\tdirect");
        assert!(!text.contains("unknown\t"));

        let extra = KeyPath::parse(r"HKLM\SOFTWARE\UnknownAces").unwrap();
        reg.security(
            &extra,
            rsvc_core::registry::security::Descriptor {
                unknown_entries: 3,
                ..rsvc_core::registry::security::Descriptor::default()
            },
        );
        let mut out2 = Vec::new();
        security_to(&mut reg, &extra, &mut out2).unwrap();
        let text2 = String::from_utf8(out2).unwrap();
        assert_eq!(text2, "owner\t-\nunknown\t3\n");

        let mut printed_pages = Vec::new();
        let report = print_roots(&mut reg, &[sync], &|ft| format!("FT:{ft}"), 70, 20, |page| {
            printed_pages.push(page.to_vec());
            Ok(())
        })
        .unwrap();
        assert_eq!(report.keys, 1);
        assert_eq!(report.pages, printed_pages.len());
        assert!(report.pages >= 1);
    }
}
