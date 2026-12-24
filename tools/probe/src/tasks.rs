use crate::{Costs, milliseconds};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};
use windows::{
    Win32::System::{Com::*, TaskScheduler::*, Variant::VARIANT},
    core::{BSTR, Result},
};

pub fn measure() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let start = Instant::now();
    let none = VARIANT::default();
    let scheduler: ITaskService = unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)? };
    unsafe { scheduler.Connect(&none, &none, &none, &none)? };
    println!("Tasks: connected in {:.0} ms", milliseconds(start));

    for _ in 0..2 {
        let mut costs = Costs::default();
        let start = Instant::now();
        let mut folders = Vec::new();
        collect_folders(unsafe { scheduler.GetFolder(&BSTR::from("\\"))? }, &mut folders, &mut costs);
        let mut tasks = Vec::new();
        for folder in &folders {
            collect_tasks(folder, &mut tasks, &mut costs);
        }
        println!(
            "  {} tasks in {} folders found in {:.0} ms",
            tasks.len(),
            folders.len(),
            milliseconds(start)
        );
        let mut disabled = 0;
        for task in &tasks {
            let state = costs.measure("task: State", || unsafe { task.State() });
            disabled += u32::from(state == Ok(TASK_STATE_DISABLED));
            let _ = costs.measure("task: LastRunTime", || unsafe { task.LastRunTime() });
            let _ = costs.measure("task: LastTaskResult", || unsafe { task.LastTaskResult() });
            let _ = costs.measure("task: NextRunTime", || unsafe { task.NextRunTime() });
            let _ = costs.measure("task: Xml", || unsafe { task.Xml() });
        }
        println!("  everything read in {:.0} ms; {disabled} disabled", milliseconds(start));
        costs.print();
    }

    let start = Instant::now();
    let running = unsafe { scheduler.GetRunningTasks(TASK_ENUM_HIDDEN.0)?.Count()? };
    println!("  {running} running tasks found in {:.0} ms", milliseconds(start));

    let mut paths = Vec::new();
    let (mut folders, mut tasks, mut costs) = (Vec::new(), Vec::new(), Costs::default());
    collect_folders(unsafe { scheduler.GetFolder(&BSTR::from("\\"))? }, &mut folders, &mut costs);
    folders.iter().for_each(|folder| collect_tasks(folder, &mut tasks, &mut costs));
    for task in &tasks {
        paths.push(String::from_utf16_lossy(&unsafe { task.Path()? }));
    }
    // Alternated, because the first reads after a pause are slower whatever the number of connections.
    for connections in [1, 2, 4, 1, 2, 4] {
        read_in_parallel(&paths, connections);
    }
    Ok(())
}

/// Opens every task by path and reads its columns, sharing the work among several connections.
fn read_in_parallel(paths: &[String], connections: usize) {
    let start = Instant::now();
    let next = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..connections {
            scope.spawn(|| {
                let read = || -> Result<()> {
                    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
                    let none = VARIANT::default();
                    let scheduler: ITaskService =
                        unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)? };
                    unsafe { scheduler.Connect(&none, &none, &none, &none)? };
                    let root = unsafe { scheduler.GetFolder(&BSTR::from("\\"))? };
                    while let Some(path) = paths.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let task = unsafe { root.GetTask(&BSTR::from(path)) };
                        let complete = task.is_ok_and(|task| unsafe {
                            task.State().is_ok()
                                && task.LastRunTime().is_ok()
                                && task.LastTaskResult().is_ok()
                                && task.NextRunTime().is_ok()
                                && task.Xml().is_ok()
                        });
                        failed.fetch_add(usize::from(!complete), Ordering::Relaxed);
                    }
                    Ok(())
                };
                if let Err(error) = read() {
                    println!("  a connection failed: {error}");
                }
            });
        }
    });
    println!(
        "  {connections} connections: every column and XML in {:.0} ms, {} incomplete",
        milliseconds(start),
        failed.into_inner()
    );
}

/// Collections of the Task Scheduler start at 1.
fn collect_folders(folder: ITaskFolder, all: &mut Vec<ITaskFolder>, costs: &mut Costs) {
    if let Ok(children) = costs.measure("folder: GetFolders", || unsafe { folder.GetFolders(0) }) {
        for ix in 1..=unsafe { children.Count() }.unwrap_or(0) {
            if let Ok(child) = unsafe { children.get_Item(&VARIANT::from(ix)) } {
                collect_folders(child, all, costs);
            }
        }
    }
    all.push(folder);
}

fn collect_tasks(folder: &ITaskFolder, all: &mut Vec<IRegisteredTask>, costs: &mut Costs) {
    if let Ok(tasks) = costs.measure("folder: GetTasks", || unsafe { folder.GetTasks(TASK_ENUM_HIDDEN.0) }) {
        for ix in 1..=unsafe { tasks.Count() }.unwrap_or(0) {
            all.extend(unsafe { tasks.get_Item(&VARIANT::from(ix)) });
        }
    }
}
