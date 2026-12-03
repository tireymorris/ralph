use serde::Serialize;

use crate::id::RunId;
use crate::pipeline::RawPhase;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    StartRun { prompt: String, auto: bool, pause: bool },
    CancelRun { run: RunId },
    AnswerQuestions { run: RunId, answers: Vec<String> },
    Approve { run: RunId },
    Revise { run: RunId, feedback: String },
    Decline { run: RunId },
    Steer { run: RunId, note: String },
    FollowUp { run: RunId, feedback: String },
    SetUp { hint: String, auto: bool },
    SaveFragment { name: String, text: String },
    ResetFragment { name: String },
    SavePipeline { steps: Vec<RawPhase> },
    ResetPipeline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    StartRun,
    CancelRun,
    AnswerQuestions,
    Approve,
    Revise,
    Decline,
    Steer,
    FollowUp,
    SetUp,
    ListRuns,
    ShowRun,
    ListSlices,
    ShowPrototype,
    WatchRun,
    ShowProfile,
    ListFragments,
    ShowFragment,
    SaveFragment,
    ResetFragment,
    SavePipeline,
    ResetPipeline,
    ShowPipeline,
    ShowEnvironment,
    ListFlows,
    ShowFlowResults,
    ShowDifferences,
    ShowDemo,
}

impl Capability {
    pub const ALL: [Capability; 27] = [
        Capability::StartRun,
        Capability::CancelRun,
        Capability::AnswerQuestions,
        Capability::Approve,
        Capability::Revise,
        Capability::Decline,
        Capability::Steer,
        Capability::FollowUp,
        Capability::SetUp,
        Capability::ListRuns,
        Capability::ShowRun,
        Capability::ListSlices,
        Capability::ShowPrototype,
        Capability::WatchRun,
        Capability::ShowProfile,
        Capability::ListFragments,
        Capability::ShowFragment,
        Capability::SaveFragment,
        Capability::ResetFragment,
        Capability::SavePipeline,
        Capability::ResetPipeline,
        Capability::ShowPipeline,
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
            Command::AnswerQuestions { .. } => Capability::AnswerQuestions,
            Command::Approve { .. } => Capability::Approve,
            Command::Revise { .. } => Capability::Revise,
            Command::Decline { .. } => Capability::Decline,
            Command::Steer { .. } => Capability::Steer,
            Command::FollowUp { .. } => Capability::FollowUp,
            Command::SetUp { .. } => Capability::SetUp,
            Command::SaveFragment { .. } => Capability::SaveFragment,
            Command::ResetFragment { .. } => Capability::ResetFragment,
            Command::SavePipeline { .. } => Capability::SavePipeline,
            Command::ResetPipeline => Capability::ResetPipeline,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    RunStarted { run: RunId },
    CancelRequested { run: RunId },
    Answered { run: RunId },
    Approved { run: RunId },
    Declined { run: RunId },
    RevisionRequested { run: RunId },
    Steered { run: RunId },
    FollowUpStarted { run: RunId },
    FragmentSaved { name: String },
    FragmentReset { name: String },
    PipelineSaved,
}
