//! Measures the Windows calls the app is built on. It only reads: it changes no service and no task.
//!
//! `cargo run --release -p rsvc-probe`. The results are recorded in `docs/windows-apis.md`.
//!
//! The rest is for `tools/vm`: a service made for the tests, and the tests that change it, which refuse to run outside a
//! virtual machine.
//!
//! With `--entries`, `--plans`, `--processes` or `--origins` it prints instead what the app would show, for `tools/compare.ps1`.
//! With `--startup` it measures only the programs that start at sign-in, and prints them. With `--events`, what Windows recorded
//! about each service and task. With `--logs`, what the tab of the logs costs.
//!
//! Registry switches (all read-only):
//! - `--registry`                                         measures key and value reads
//! - `--registry <key>`                                   lossless dump of a branch
//! - `--registry-export <key|all> <file> [4|text]`        exports a branch or HKLM+HKU (refuses existing files)
//! - `--registry-find <key> <text> [keys|names|data|all] [whole]`  searches a branch
//! - `--registry-resources <key>`                         decodes hardware resource values (kinds 8, 9, 10)
//! - `--registry-security <key>`                          prints owner and DACL entries of a key
//! - `--registry-print <key|all> <file.pdf>`              prints to "Microsoft Print to PDF" (refuses existing files)

#![allow(unsafe_code)] // it exists to call Windows directly

mod entries;
mod events;
mod logs;
mod origins;
mod registry;
mod scheduler;
mod services;
mod startup;
mod tasks;
mod testbed;
mod vm;
mod vm_log_changes;
mod vm_logs;
mod vm_startup;
mod vm_tasks;

use std::{collections::BTreeMap, time::Instant};

/// Number of calls and total time of each operation.
#[derive(Default)]
struct Costs(BTreeMap<&'static str, (u32, f64)>);

impl Costs {
    fn measure<R>(&mut self, name: &'static str, call: impl FnOnce() -> R) -> R {
        let start = Instant::now();
        let result = call();
        let entry = self.0.entry(name).or_default();
        entry.0 += 1;
        entry.1 += milliseconds(start);
        result
    }

    fn print(&self) {
        for (name, (calls, total)) in &self.0 {
            println!("  {name:32} {calls:5} calls  {total:8.1} ms");
        }
    }
}

fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

fn main() -> windows::core::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(name) = vm_startup::name_in_file() {
        vm_startup::signed_in(&name);
        return Ok(());
    }
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--service", behavior] => return testbed::run(behavior.into()),
        ["--vm-logs", request, answer] => std::process::exit(vm_logs::run(request, answer) as i32),
        ["--vm-log-changes", log, direct, full, source] => {
            std::process::exit(vm_log_changes::run(log, direct, full, source) as i32)
        }
        ["--vm-test"] => std::process::exit(vm::run() as i32),
        ["--vm-tasks"] => std::process::exit(vm_tasks::run() as i32),
        ["--vm-tasks-as-user"] => std::process::exit(vm_tasks::run_as_user() as i32),
        ["--vm-task-events"] => std::process::exit(vm_tasks::events::run() as i32),
        ["--vm-task-events-as-user"] => std::process::exit(vm_tasks::events::run_as_user() as i32),
        ["--vm-task-events-real"] => std::process::exit(vm_tasks::events::make_real() as i32),
        ["--vm-tasks-of", user, "make"] => std::process::exit(vm_tasks::make_for(user) as i32),
        ["--vm-tasks-of", user, "check"] => std::process::exit(vm_tasks::check_for(user) as i32),
        ["--vm-startup"] => std::process::exit(vm_startup::run() as i32),
        ["--vm-startup-as-user"] => std::process::exit(vm_startup::run_as_user() as i32),
        ["--vm-startup-of-everyone", what @ ("make" | "remove")] => {
            vm_startup::make_for_everyone(what == "make");
            return Ok(());
        }
        ["--signed-in", name] => {
            vm_startup::signed_in(name);
            return Ok(());
        }
        ["--vm-impostor", helper] => std::process::exit(vm::impostor(helper) as i32),
        ["--crash"] => {
            assert!(vm::is_virtual_machine(), "only in a virtual machine");
            testbed::crash();
            return Ok(());
        }
        ["--records", entries, answer] => {
            events::write_records(entries, answer);
            return Ok(());
        }
        ["--records-as-in", file] => std::process::exit(events::compare_records(file) as i32),
        ["--is-vm"] => {
            println!("{}", vm::is_virtual_machine());
            return Ok(());
        }
        ["--help"] | ["-h"] => {
            print_help();
            return Ok(());
        }
        ["--registry"] => {
            registry::measure();
            return Ok(());
        }
        ["--registry", key] => {
            registry::dump(key);
            return Ok(());
        }
        ["--registry-export", key, file] => {
            registry::export(key, file, None);
            return Ok(());
        }
        ["--registry-export", key, file, format] => {
            registry::export(key, file, Some(format));
            return Ok(());
        }
        ["--registry-find", key, text] => {
            registry::find(key, text, &[]);
            return Ok(());
        }
        ["--registry-find", key, text, opt1] => {
            registry::find(key, text, &[opt1]);
            return Ok(());
        }
        ["--registry-find", key, text, opt1, opt2] => {
            registry::find(key, text, &[opt1, opt2]);
            return Ok(());
        }
        ["--registry-find", ..] => {
            eprintln!("Usage: --registry-find <key> <text> [keys|names|data|all] [whole]");
            std::process::exit(1);
        }
        ["--registry-resources", key] => {
            registry::resources(key);
            return Ok(());
        }
        ["--registry-security", key] => {
            registry::security(key);
            return Ok(());
        }
        ["--registry-print", key, file] => {
            registry::print_pdf(key, file);
            return Ok(());
        }
        _ => {}
    }
    if std::env::args().any(|argument| argument == "--entries") {
        entries::print();
        return Ok(());
    }
    if std::env::args().any(|argument| argument == "--plans") {
        entries::print_plans();
        return Ok(());
    }
    if std::env::args().any(|argument| argument == "--processes") {
        entries::print_processes();
        return Ok(());
    }
    if std::env::args().any(|argument| argument == "--origins") {
        origins::measure(true);
        return Ok(());
    }
    if std::env::args().any(|argument| argument == "--startup") {
        startup::measure(true);
        return Ok(());
    }
    if std::env::args().any(|argument| argument == "--events") {
        events::measure();
        return Ok(());
    }
    if arguments.first().is_some_and(|argument| argument == "--logs") {
        match arguments.get(1).map(String::as_str) {
            Some("count") => logs::print_counts(),
            Some("wait") => logs::wait_for_new_ones(),
            Some("watch") => logs::watch_every_log(),
            Some("find") => logs::find(
                arguments.get(2).map_or("System", String::as_str),
                arguments.get(3).map_or("service", String::as_str),
            ),
            Some("filters") => logs::filters(arguments.get(2).map_or("System", String::as_str)),
            Some("properties") => logs::properties(),
            Some("about") => logs::about(&arguments[2..]),
            Some("columns") => logs::columns(arguments.get(2).map_or("System", String::as_str)),
            Some("events") => logs::whole_events(arguments.get(2).map_or("System", String::as_str)),
            Some("lines") => logs::lines(arguments.get(2).map_or("System", String::as_str)),
            _ => logs::measure(),
        }
        return Ok(());
    }
    services::measure()?;
    tasks::measure()?;
    origins::measure(false);
    startup::measure(false);
    Ok(())
}

fn print_help() {
    println!(
        "\
rsvc-probe [switch]

  (none)                                                   measure services, tasks, origins, startup
  --entries | --plans | --processes | --origins            print app views for tools/compare.ps1
  --startup | --events                                     measure startup apps or event logs
  --registry                                               measure registry reads
  --registry <key>                                         lossless dump of a registry branch
  --registry-export <key|all> <file> [4|text]              export a branch or HKLM+HKU (refuses existing files)
  --registry-find <key> <text> [keys|names|data|all] [whole]
                                                           search a registry branch
  --registry-resources <key>                               decode hardware resource values (8, 9, 10)
  --registry-security <key>                                print owner and DACL entries of a key
  --registry-print <key|all> <file.pdf>                    print via Microsoft Print to PDF (refuses existing)"
    );
}
