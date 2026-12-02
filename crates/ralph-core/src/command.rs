use serde::Serialize;

use crate::id::RunId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    StartRun { prompt: String },
    CancelRun { run: RunId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    StartRun,
    CancelRun,
}

impl CommandKind {
    pub const ALL: [CommandKind; 2] = [CommandKind::StartRun, CommandKind::CancelRun];
}

impl Command {
    pub fn kind(&self) -> CommandKind {
        match self {
            Command::StartRun { .. } => CommandKind::StartRun,
            Command::CancelRun { .. } => CommandKind::CancelRun,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    RunStarted { run: RunId },
    CancelRequested { run: RunId },
}
