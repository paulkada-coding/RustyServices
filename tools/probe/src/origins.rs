//! Cost of reading the processes and of checking who made each entry. With `--origins` it also prints the answers.

use crate::{Costs, milliseconds};
use rsvc_core::{
    model::{Origin, Provenance},
    source::{OriginSource, ProcessSource, ServiceSource, SourceError, TaskSource},
    words,
};
use rsvc_platform::{origin::WindowsOrigins, process::WindowsProcesses};
use rsvc_services::WindowsServices;
use rsvc_tasks::WindowsTasks;
use std::{collections::BTreeMap, time::Instant};

pub fn measure(print: bool) {
    let mut costs = Costs::default();
    let mut processes = WindowsProcesses::default();
    for _ in 0..20 {
        costs
            .measure("all processes", || processes.processes().map(|all| all.len()))
            .expect("no privilege needed");
    }
    let mut origins = WindowsOrigins::default();
    let mut answers: Vec<(String, Result<Provenance, SourceError>)> = Vec::new();
    let mut services = WindowsServices::default();
    let mut slowest = (0., String::new());
    let mut ask =
        |costs: &mut Costs, name: String, call: &mut dyn FnMut() -> Result<Provenance, SourceError>| {
            let start = Instant::now();
            let answer = costs.measure("origin", call);
            if milliseconds(start) > slowest.0 {
                slowest = (milliseconds(start), name.clone());
            }
            answers.push((name, answer));
        };
    for service in services.list().expect("always readable") {
        if let Ok(config) = services.config(&service.name) {
            let name = service.name.clone();
            ask(&mut costs, format!("service {name}"), &mut || origins.service(&name, &config.command));
        }
    }
    let mut tasks = WindowsTasks::default();
    let mut paths = Vec::new();
    tasks.paths(&mut |path| paths.push(path)).expect("always readable");
    for path in paths {
        if let Ok(definition) = tasks.definition(&path) {
            ask(&mut costs, format!("task {path}"), &mut || origins.task(&path, &definition.actions));
        }
    }
    println!("Processes and origins");
    costs.print();
    println!("  slowest origin: {:.1} ms, {}", slowest.0, slowest.1);
    let mut kinds: BTreeMap<&str, u32> = BTreeMap::new();
    for (_, answer) in &answers {
        let kind = match answer {
            Ok(found) => match found.origin {
                Origin::Windows => "Windows",
                Origin::Microsoft => "Microsoft",
                Origin::ThirdParty(_) => "third party",
                Origin::Unsigned => "unsigned",
                Origin::Through(_) => "through a program",
            },
            Err(_) => "not known",
        };
        *kinds.entry(kind).or_default() += 1;
    }
    println!("  {kinds:?}");
    if print {
        for (name, answer) in answers {
            match answer {
                Ok(found) => println!("{}\t{name}\t{}", words::origin(&found.origin), found.file),
                Err(error) => println!("? {error:?}\t{name}\t"),
            }
        }
    }
}
