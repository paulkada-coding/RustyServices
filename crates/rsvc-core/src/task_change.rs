//! Creates, edits and deletes tasks. The same code runs in the app, for the ordinary tasks of its user, and in the program
//! with administrator rights, for all the others: they check the same things.

use crate::{
    change::{Command, Refusal},
    protocol::Answer,
    source::{SourceError, TaskControl},
};

/// Who is making the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// With the rights of the user. It refuses whatever is not an ordinary task.
    App,
    /// With administrator rights. It asks the user in a window of its own.
    Helper,
}

/// Whether the command is one of those that are executed here.
pub fn is_definition(command: &Command) -> bool {
    matches!(
        command,
        Command::CreateTask { .. }
            | Command::EditTask { .. }
            | Command::DeleteTask { .. }
            | Command::RestoreTask { .. }
    )
}

/// Where a change has to be made. `None`: not one of these commands. It reads the task, because the command alone does not
/// say who owns it.
pub fn side(tasks: &mut dyn TaskControl, command: &Command) -> Option<Side> {
    let _ = (tasks, command);
    todo!("session: rules")
}

/// Reads the task again and applies all the rules, without asking the user nor changing anything.
pub fn check(
    tasks: &mut dyn TaskControl,
    side: Side,
    commands: &[Command],
) -> Result<Result<(), Refusal>, SourceError> {
    let _ = (tasks, side, commands);
    todo!("session: rules")
}

/// Checks, asks the user if it has to, makes the change and reads the task back. There is only one of these commands in a
/// change.
pub fn make(tasks: &mut dyn TaskControl, side: Side, commands: &[Command]) -> Answer {
    let _ = (tasks, side, commands);
    todo!("session: rules")
}
