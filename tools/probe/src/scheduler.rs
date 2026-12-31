//! What Windows says about a task, asked to its own objects and never to the code under test: if both read or wrote the same
//! mistake, comparing the code with itself would not notice it. It only reads.

use rsvc_core::{
    model::TaskPath,
    task_draft::{IfRunning, Moment, Program, Repeat, RunAs, Schedule, Start, TaskDraft, TaskOptions},
    task_event::{EventQuestion, EventStart, EventValue},
    time::parse_duration,
};
use rsvc_platform::account::account_name;
use windows::{
    Win32::{
        Foundation::{E_FAIL, VARIANT_BOOL},
        System::{Com::*, TaskScheduler::*, Variant::VARIANT},
    },
    core::{BSTR, Error, Interface as _, Result},
};

/// Who can do what with a task: the part of its permissions that is compared (`DACL_SECURITY_INFORMATION`).
const PERMISSIONS: i32 = 4;

pub struct Scheduler {
    root: ITaskFolder,
    /// The identifier of who is "me" in the drafts.
    me: String,
}

fn text(read: impl FnOnce(*mut BSTR) -> Result<()>) -> Result<String> {
    let mut value = BSTR::new();
    read(&mut value)?;
    Ok(String::from_utf16_lossy(&value))
}

fn flag(read: impl FnOnce(*mut VARIANT_BOOL) -> Result<()>) -> Result<bool> {
    let mut value = VARIANT_BOOL::default();
    read(&mut value)?;
    Ok(value.as_bool())
}

fn number<T: Default>(read: impl FnOnce(*mut T) -> Result<()>) -> Result<T> {
    let mut value = T::default();
    read(&mut value)?;
    Ok(value)
}

/// Windows says "none" with an empty text or with zero.
fn seconds(read: impl FnOnce(*mut BSTR) -> Result<()>) -> Result<Option<u64>> {
    Ok(parse_duration(&text(read)?))
}

fn moment(read: impl FnOnce(*mut BSTR) -> Result<()>) -> Result<Option<Moment>> {
    let text = text(read)?;
    if text.is_empty() {
        return Ok(None);
    }
    Moment::parse(&text).map(Some).ok_or_else(|| unexpected(&format!("the date {text}")))
}

fn unexpected(what: &str) -> Error {
    Error::new(E_FAIL, format!("the tests do not know {what}"))
}

/// The positions of the bits that are 1.
fn bits(value: u32, count: u8) -> impl Iterator<Item = u8> {
    (0..count).filter(move |bit| value & (1 << bit) != 0)
}

/// Windows can answer with the identifier, with the complete name or with the name alone.
fn is_account(found: &str, identifier: &str) -> bool {
    let name = account_name(identifier);
    let short = name.rsplit('\\').next().unwrap_or_default();
    [identifier, name.as_str(), short].iter().any(|name| name.to_lowercase() == found.to_lowercase())
}

impl Scheduler {
    pub fn new(me: String) -> Result<Self> {
        let none = VARIANT::default();
        // SAFETY: COM stays ready in this thread until the program ends, and empty values mean this PC and the current user.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let scheduler: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            scheduler.Connect(&none, &none, &none, &none)?;
            Ok(Self { root: scheduler.GetFolder(&BSTR::from("\\"))?, me })
        }
    }

    fn task(&self, path: &TaskPath) -> Result<IRegisteredTask> {
        // SAFETY: a normal COM call.
        unsafe { self.root.GetTask(&BSTR::from(&*path.0)) }
    }

    pub fn xml(&self, path: &TaskPath) -> Result<String> {
        // SAFETY: a normal COM call.
        Ok(String::from_utf16_lossy(&unsafe { self.task(path)?.Xml()? }))
    }

    pub fn permissions(&self, path: &TaskPath) -> Result<String> {
        // SAFETY: a normal COM call.
        Ok(String::from_utf16_lossy(&unsafe { self.task(path)?.GetSecurityDescriptor(PERMISSIONS)? }))
    }

    /// The task in the words of the app. An error if it has something that the app does not offer.
    pub fn draft(&self, path: &TaskPath) -> Result<TaskDraft> {
        // SAFETY: normal COM calls. Collections of the Task Scheduler start at 1.
        unsafe {
            let definition = self.task(path)?.Definition()?;
            let settings = definition.Settings()?;
            let triggers = definition.Triggers()?;
            let actions = definition.Actions()?;
            if number(|value| actions.Count(value))? != 1 {
                return Err(unexpected("several actions"));
            }
            let program = actions.get_Item(1)?.cast::<IExecAction>()?;
            let information = definition.RegistrationInfo()?;
            Ok(TaskDraft {
                description: text(|value| information.Description(value))?,
                enabled: flag(|value| settings.Enabled(value))?,
                run_as: self.run_as(&definition.Principal()?)?,
                starts: (1..=number(|value| triggers.Count(value))?)
                    .map(|ix| self.start(&triggers.get_Item(ix)?))
                    .collect::<Result<_>>()?,
                program: Program {
                    command: text(|value| program.Path(value))?,
                    arguments: text(|value| program.Arguments(value))?,
                    folder: text(|value| program.WorkingDirectory(value))?,
                },
                options: TaskOptions {
                    run_if_missed: flag(|value| settings.StartWhenAvailable(value))?,
                    start_on_battery: !flag(|value| settings.DisallowStartIfOnBatteries(value))?,
                    keep_on_battery: !flag(|value| settings.StopIfGoingOnBatteries(value))?,
                    time_limit: seconds(|value| settings.ExecutionTimeLimit(value))?,
                    if_running: match number(|value| settings.MultipleInstances(value))? {
                        TASK_INSTANCES_PARALLEL => IfRunning::Parallel,
                        TASK_INSTANCES_QUEUE => IfRunning::Queue,
                        TASK_INSTANCES_IGNORE_NEW => IfRunning::Ignore,
                        TASK_INSTANCES_STOP_EXISTING => IfRunning::StopExisting,
                        other => return Err(unexpected(&format!("{other:?}"))),
                    },
                },
            })
        }
    }

    fn run_as(&self, principal: &IPrincipal) -> Result<RunAs> {
        // SAFETY: normal COM calls.
        let (user, logon, level) = unsafe {
            (
                text(|value| principal.UserId(value))?,
                number(|value| principal.LogonType(value))?,
                number(|value| principal.RunLevel(value))?,
            )
        };
        match logon {
            TASK_LOGON_INTERACTIVE_TOKEN if is_account(&user, &self.me) => {
                Ok(if level == TASK_RUNLEVEL_HIGHEST { RunAs::MeWithFullRights } else { RunAs::Me })
            }
            TASK_LOGON_SERVICE_ACCOUNT if is_account(&user, "S-1-5-18") => Ok(RunAs::System),
            TASK_LOGON_SERVICE_ACCOUNT if is_account(&user, "S-1-5-19") => Ok(RunAs::LocalService),
            TASK_LOGON_SERVICE_ACCOUNT if is_account(&user, "S-1-5-20") => Ok(RunAs::NetworkService),
            _ => Err(unexpected(&format!("the account {user}, {logon:?}"))),
        }
    }

    fn start(&self, trigger: &ITrigger) -> Result<Start> {
        // SAFETY: normal COM calls, on the interface that goes with the kind that the trigger says.
        unsafe {
            let (mut delay, mut random_delay) = (None, None);
            let schedule = match number(|value| trigger.Type(value))? {
                TASK_TRIGGER_TIME => {
                    let trigger = trigger.cast::<ITimeTrigger>()?;
                    random_delay = seconds(|value| trigger.RandomDelay(value))?;
                    Schedule::Once
                }
                TASK_TRIGGER_DAILY => {
                    let trigger = trigger.cast::<IDailyTrigger>()?;
                    random_delay = seconds(|value| trigger.RandomDelay(value))?;
                    Schedule::Daily { every: number(|value| trigger.DaysInterval(value))? as u16 }
                }
                TASK_TRIGGER_WEEKLY => {
                    let trigger = trigger.cast::<IWeeklyTrigger>()?;
                    random_delay = seconds(|value| trigger.RandomDelay(value))?;
                    let weekdays = number(|value| trigger.DaysOfWeek(value))? as u32;
                    Schedule::Weekly {
                        every: number(|value| trigger.WeeksInterval(value))? as u16,
                        weekdays: bits(weekdays, 7).collect(),
                    }
                }
                TASK_TRIGGER_MONTHLY => {
                    let trigger = trigger.cast::<IMonthlyTrigger>()?;
                    random_delay = seconds(|value| trigger.RandomDelay(value))?;
                    let days = number(|value| trigger.DaysOfMonth(value))? as u32;
                    let months = number(|value| trigger.MonthsOfYear(value))? as u32;
                    Schedule::Monthly {
                        days: bits(days, 31).map(|day| day + 1).collect(),
                        last: flag(|value| trigger.RunOnLastDayOfMonth(value))?,
                        months: bits(months, 12).map(|month| month + 1).collect(),
                    }
                }
                TASK_TRIGGER_LOGON => {
                    let trigger = trigger.cast::<ILogonTrigger>()?;
                    delay = seconds(|value| trigger.Delay(value))?;
                    let user = text(|value| trigger.UserId(value))?;
                    if !user.is_empty() && !is_account(&user, &self.me) {
                        return Err(unexpected("the sign-in of another user"));
                    }
                    Schedule::SignIn { anyone: user.is_empty() }
                }
                TASK_TRIGGER_BOOT => {
                    let trigger = trigger.cast::<IBootTrigger>()?;
                    delay = seconds(|value| trigger.Delay(value))?;
                    Schedule::Startup
                }
                TASK_TRIGGER_EVENT => {
                    let trigger = trigger.cast::<IEventTrigger>()?;
                    delay = seconds(|value| trigger.Delay(value))?;
                    let values = trigger.ValueQueries()?;
                    let values = (1..=number(|value| values.Count(value))?).map(|ix| {
                        let pair = values.get_Item(ix)?;
                        Ok(EventValue {
                            name: text(|value| pair.Name(value))?,
                            query: text(|value| pair.Value(value))?,
                        })
                    });
                    Schedule::Event(EventStart {
                        question: EventQuestion::read(&text(|value| trigger.Subscription(value))?),
                        values: values.collect::<Result<_>>()?,
                    })
                }
                other => return Err(unexpected(&format!("{other:?}"))),
            };
            let repetition = trigger.Repetition()?;
            let repeat = match seconds(|value| repetition.Interval(value))? {
                None => None,
                Some(every) => Some(Repeat {
                    every,
                    lasting: seconds(|value| repetition.Duration(value))?,
                    stop_at_end: flag(|value| repetition.StopAtDurationEnd(value))?,
                }),
            };
            Ok(Start {
                schedule,
                enabled: flag(|value| trigger.Enabled(value))?,
                from: moment(|value| trigger.StartBoundary(value))?,
                until: moment(|value| trigger.EndBoundary(value))?,
                repeat,
                delay,
                random_delay,
                time_limit: seconds(|value| trigger.ExecutionTimeLimit(value))?,
            })
        }
    }
}
