use serde::Serialize;

use crate::id::RunId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    StartRun { prompt: String },
    CancelRun { run: RunId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    StartRun,
    CancelRun,
    ListRuns,
    ShowRun,
    WatchRun,
    ShowProfile,
    ListFragments,
    ShowFragment,
    ShowPipeline,
}

impl Capability {
    pub const ALL: [Capability; 9] = [
        Capability::StartRun,
        Capability::CancelRun,
        Capability::ListRuns,
        Capability::ShowRun,
        Capability::WatchRun,
        Capability::ShowProfile,
        Capability::ListFragments,
        Capability::ShowFragment,
        Capability::ShowPipeline,
    ];
}

impl Command {
    pub fn capability(&self) -> Capability {
        match self {
            Command::StartRun { .. } => Capability::StartRun,
            Command::CancelRun { .. } => Capability::CancelRun,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    RunStarted { run: RunId },
    CancelRequested { run: RunId },
}
