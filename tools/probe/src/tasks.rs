use crate::{Costs, milliseconds};
use std::time::Instant;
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
    Ok(())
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
