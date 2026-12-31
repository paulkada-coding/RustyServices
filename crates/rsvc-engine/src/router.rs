//! Decides who makes a change: this program, which has only the rights of the user, or the one with administrator rights.

use rsvc_core::{
    change::{Command, Refusal},
    log_change::{self, LogCopy, ToRead},
    protocol::Answer,
    source::{ChangeError, ChangeSource, LogStates, Problem, SourceError, StartupControl, TaskControl},
    startup_change,
    task_change::{self, Side},
};

/// The ordinary tasks of the user are created, edited and deleted here, and their startup apps turned on and off, without the
/// permission prompt. Whatever controls this program could do the same without it, so the prompt would protect nothing. The
/// rest goes to the helper.
pub struct Router<T, S, L, H> {
    tasks: T,
    startup: S,
    logs: L,
    helper: H,
}

impl<T: TaskControl, S: StartupControl, L: LogStates, H: ChangeSource> Router<T, S, L, H> {
    pub fn new(tasks: T, startup: S, logs: L, helper: H) -> Self {
        Self { tasks, startup, logs, helper }
    }

    /// Those of the user never go to the helper, also when Windows refuses: it could be running as somebody else.
    fn switch_startup(&mut self, commands: &[Command]) -> Result<Answer, ChangeError> {
        let [Command::SetStartup { id, .. }] = commands else {
            return Ok(Answer::Refused(Refusal::Invalid));
        };
        if startup_change::side(id) == Side::App {
            return Ok(startup_change::make(&mut self.startup, Side::App, commands));
        }
        let checked = startup_change::check(&mut self.startup, Side::Helper, commands);
        self.ask_if_possible(checked, commands)
    }

    /// What would be refused is refused here: the user gives a permission only for something that can be done. The helper
    /// checks everything again.
    fn ask_helper(&mut self, commands: &[Command]) -> Result<Answer, ChangeError> {
        let checked = task_change::check(&mut self.tasks, Side::Helper, commands);
        self.ask_if_possible(checked, commands)
    }

    fn ask_if_possible(
        &mut self,
        checked: Result<Result<(), Refusal>, SourceError>,
        commands: &[Command],
    ) -> Result<Answer, ChangeError> {
        match checked {
            Ok(Ok(())) => self.helper.execute(commands),
            Ok(Err(refusal)) => Ok(Answer::Refused(refusal)),
            Err(error) => {
                let problem = Problem::from(error);
                // With administrator rights the answer can be different.
                if is_denied(&problem) {
                    self.helper.execute(commands)
                } else {
                    Ok(Answer::Failed { done: 0, problem })
                }
            }
        }
    }
}

impl<T: TaskControl, S: StartupControl, L: LogStates, H: ChangeSource> ChangeSource for Router<T, S, L, H> {
    fn execute(&mut self, commands: &[Command]) -> Result<Answer, ChangeError> {
        if commands.iter().any(startup_change::is_startup) {
            return self.switch_startup(commands);
        }
        if commands.iter().any(log_change::is_log) {
            let checked = log_change::check(&mut self.logs, commands);
            return self.ask_if_possible(checked, commands);
        }
        if !commands.iter().any(task_change::is_definition) {
            return self.helper.execute(commands);
        }
        let [command] = commands else { return Ok(Answer::Refused(Refusal::Invalid)) };
        // The helper never accepts a whole definition, whatever it says.
        let only_here = matches!(command, Command::RestoreTask { .. });
        if !only_here && task_change::side(&mut self.tasks, command) != Some(Side::App) {
            return self.ask_helper(commands);
        }
        let answer = task_change::make(&mut self.tasks, Side::App, commands);
        let was_denied = matches!(&answer, Answer::Failed { done: 0, problem } if is_denied(problem));
        if only_here || !was_denied {
            return Ok(answer);
        }
        match self.ask_helper(commands)? {
            // The first problem explains more: this one can even be a consequence of it.
            Answer::Refused(refusal) if refusal != Refusal::Declined => Ok(answer),
            other => Ok(other),
        }
    }

    fn read_log(&mut self, what: &ToRead) -> Result<Answer, ChangeError> {
        self.helper.read_log(what)
    }

    fn forget_log(&mut self, copy: &LogCopy) {
        self.helper.forget_log(copy);
    }

    fn unlock(&mut self) -> Result<(), ChangeError> {
        self.helper.unlock()
    }

    fn lock(&mut self) -> bool {
        self.helper.lock()
    }
}

/// An old task of the user can belong to the administrators, for example if it was made by a program with their rights.
fn is_denied(problem: &Problem) -> bool {
    matches!(problem.code, 5 | 0x8007_0005)
}

#[cfg(test)]
#[path = "router_tests.rs"]
mod tests;
