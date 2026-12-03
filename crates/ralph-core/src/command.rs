use serde::Serialize;

use crate::id::RunId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    StartRun { prompt: String, auto: bool, pause: bool },
    CancelRun { run: RunId },
    DiscardRun { run: RunId },
    Approve { run: RunId },
    Revise { run: RunId, feedback: String },
    Decline { run: RunId },
    Steer { run: RunId, note: String },
    FollowUp { run: RunId, feedback: String },
    SetUp { hint: String, auto: bool },
    SaveFragment { name: String, text: String },
    ResetFragment { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    StartRun,
    CancelRun,
    DiscardRun,
    Approve,
    Revise,
    Decline,
    Steer,
    FollowUp,
    SetUp,
    ListRuns,
    ShowRun,
    ListSlices,
    ShowProposal,
    WatchRun,
    ShowProfile,
    ListFragments,
    ShowFragment,
    SaveFragment,
    ResetFragment,
    ShowEnvironment,
    ListFlows,
    ShowFlowResults,
    ShowDifferences,
    ShowDemo,
}

impl Capability {
    pub const ALL: [Capability; 24] = [
        Capability::StartRun,
        Capability::CancelRun,
        Capability::DiscardRun,
        Capability::Approve,
        Capability::Revise,
        Capability::Decline,
        Capability::Steer,
        Capability::FollowUp,
        Capability::SetUp,
        Capability::ListRuns,
        Capability::ShowRun,
        Capability::ListSlices,
        Capability::ShowProposal,
        Capability::WatchRun,
        Capability::ShowProfile,
        Capability::ListFragments,
        Capability::ShowFragment,
        Capability::SaveFragment,
        Capability::ResetFragment,
        Capability::ShowEnvironment,
        Capability::ListFlows,
        Capability::ShowFlowResults,
        Capability::ShowDifferences,
        Capability::ShowDemo,
    ];
}

impl Command {
    pub fn capability(&self) -> Capability {
        match self {
            Command::StartRun { .. } => Capability::StartRun,
            Command::CancelRun { .. } => Capability::CancelRun,
            Command::DiscardRun { .. } => Capability::DiscardRun,
            Command::Approve { .. } => Capability::Approve,
            Command::Revise { .. } => Capability::Revise,
            Command::Decline { .. } => Capability::Decline,
            Command::Steer { .. } => Capability::Steer,
            Command::FollowUp { .. } => Capability::FollowUp,
            Command::SetUp { .. } => Capability::SetUp,
            Command::SaveFragment { .. } => Capability::SaveFragment,
            Command::ResetFragment { .. } => Capability::ResetFragment,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    RunStarted { run: RunId },
    CancelRequested { run: RunId },
    Discarded { run: RunId },
    Approved { run: RunId },
    Declined { run: RunId },
    RevisionRequested { run: RunId },
    Steered { run: RunId },
    FollowUpStarted { run: RunId },
    FragmentSaved { name: String },
    FragmentReset { name: String },
}
