//! `--bench <file>`: 10 s at rest, then 10 s of scrolling, then writes the frame times and quits.

use crate::table::EntryList;
use gpui_kit::component::table::TableState;
use gpui_kit::*;
use std::{fmt::Write as _, path::PathBuf, time::Duration, time::Instant};

const PHASE: Duration = Duration::from_secs(10);

pub struct Options {
    output: PathBuf,
    started: Instant,
    /// Time from the start of `main` to each step of the launch.
    steps: Vec<(&'static str, Duration)>,
}

impl Options {
    pub fn from_args() -> Option<Self> {
        let mut args = std::env::args_os().skip(1);
        (args.next()? == "--bench").then_some(())?;
        Some(Self { output: args.next()?.into(), started: Instant::now(), steps: Vec::new() })
    }

    pub fn step(&mut self, name: &'static str) {
        self.steps.push((name, self.started.elapsed()));
    }
}

pub fn start(mut options: Options, table: Entity<TableState<EntryList>>, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        options.step("first frame");
        let refresh = window.refresh_interval(cx);
        window
            .spawn(cx, async move |cx| {
                let mut report = String::new();
                for (name, time) in &options.steps {
                    let _ = writeln!(report, "{name}: {:.0} ms after main", ms(*time));
                }
                let _ = writeln!(report, "display refresh: {:.2} ms", refresh.map_or(0., ms));
                cx.background_executor().timer(PHASE).await;
                let mut before = 0;
                cx.update(|window, _| before = frames(window, "at rest", 0, &mut report)).ok();

                let end = Instant::now() + PHASE;
                cx.update(|window, _| scroll(table, 0, 1, end, window)).ok();
                cx.background_executor().timer(PHASE + Duration::from_millis(200)).await;
                cx.update(|window, _| frames(window, "at rest + scrolling", before, &mut report)).ok();
                if let Err(error) = std::fs::write(&options.output, report) {
                    eprintln!("cannot write the report: {error}");
                }
                cx.update(|_, cx| cx.quit()).ok();
            })
            .detach();
    });
}

/// Moves by one row at every frame, down and back up.
fn scroll(table: Entity<TableState<EntryList>>, row: usize, step: isize, end: Instant, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        if Instant::now() >= end {
            return;
        }
        let last = table.update(cx, |table, cx| {
            table.scroll_to_row(row, cx);
            cx.notify();
            use gpui_kit::component::table::TableDelegate as _;
            table.delegate().rows_count(cx) - 1
        });
        let step = if row == last {
            -1
        } else if row == 0 {
            1
        } else {
            step
        };
        scroll(table, row.saturating_add_signed(step).min(last), step, end, window);
    });
}

fn frames(window: &Window, phase: &str, before: u64, report: &mut String) -> u64 {
    let snapshot = window.frame_duration_snapshot();
    let total = snapshot.draw_duration_histogram.len();
    let _ = writeln!(report, "{phase}: {} new frames", total - before);
    for (name, times) in [
        ("draw", &snapshot.draw_duration_histogram),
        ("change to screen", &snapshot.dirty_to_present_histogram),
        ("between frames", &snapshot.present_interval_histogram),
    ] {
        let at = |quantile| times.value_at_quantile(quantile) as f64 / 1e6;
        let _ = writeln!(
            report,
            "  {name:17} median {:6.2}  p95 {:6.2}  p99 {:6.2}  worst {:6.2} ms  ({} samples)",
            at(0.5),
            at(0.95),
            at(0.99),
            times.max() as f64 / 1e6,
            times.len()
        );
    }
    total
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.
}
