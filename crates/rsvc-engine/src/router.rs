//! Decides who makes a change: this program, which has only the rights of the user, or the one with administrator rights.

use rsvc_core::{
    change::{Command, Refusal},
    protocol::Answer,
    source::{ChangeError, ChangeSource, Problem, TaskControl},
    task_change::{self, Side},
};

/// The ordinary tasks of the user are created, edited and deleted here, without the permission prompt. Whatever controls this
/// program could do the same without it, so the prompt would protect nothing. The rest goes to the helper.
pub struct Router<T, H> {
    tasks: T,
    helper: H,
}

impl<T: TaskControl, H: ChangeSource> Router<T, H> {
    pub fn new(tasks: T, helper: H) -> Self {
        Self { tasks, helper }
    }

    /// What would be refused is refused here: the user gives a permission only for something that can be done. The helper
    /// checks everything again.
    fn ask_helper(&mut self, commands: &[Command]) -> Result<Answer, ChangeError> {
        match task_change::check(&mut self.tasks, Side::Helper, commands) {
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

impl<T: TaskControl, H: ChangeSource> ChangeSource for Router<T, H> {
    fn execute(&mut self, commands: &[Command]) -> Result<Answer, ChangeError> {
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
