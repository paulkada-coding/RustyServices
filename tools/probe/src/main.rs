//! Measures the Windows calls the app is built on. It only reads: it changes no service and no task.
//!
//! `cargo run --release -p rsvc-probe`. The results are recorded in `docs/windows-apis.md`.
//!
//! With `--entries`, `--plans`, `--processes` or `--origins` it prints instead what the app would show, for `tools/compare.ps1`.

#![allow(unsafe_code)] // it exists to call Windows directly

mod entries;
mod origins;
mod services;
mod tasks;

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
    services::measure()?;
    tasks::measure()?;
    origins::measure(false);
    Ok(())
}
