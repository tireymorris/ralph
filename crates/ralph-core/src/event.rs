use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::compare::Sorted;
use crate::flow::StepFailure;
use crate::slice::{self, Slice};
use crate::state::Demo;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    RunCreated {
        prompt: String,
        #[serde(default)]
        auto: bool,
        #[serde(default)]
        pause: bool,
    },
    RunStarted,
    WorktreeCreated {
        path: PathBuf,
        branch: String,
        #[serde(default)]
        base: String,
    },
    PhaseStarted {
        phase: String,
        kind: String,
    },
    PhaseCompleted {
        phase: String,
    },
    CheckStarted {
        phase: String,
        command: String,
        run: String,
    },
    CheckFinished {
        phase: String,
        command: String,
        passed: bool,
        #[serde(default)]
        expect: Expect,
        output: String,
    },
    PrototypeBuilt {
        phase: String,
        branch: String,
        notes: String,
        screenshots: Vec<PathBuf>,
        #[serde(default)]
        demos: Vec<Demo>,
    },
    SlicesPlanned {
        phase: String,
        slices: Vec<Slice>,
    },
    SliceStarted {
        index: u32,
        name: String,
        branch: String,
    },
    SliceCompleted {
        index: u32,
    },
    ReviewFinished {
        phase: String,
        round: u32,
        findings: Vec<String>,
    },
    PullRequestOpened {
        url: String,
        #[serde(default)]
        slice: Option<u32>,
    },
    FlowReplayed {
        phase: String,
        flow: String,
        target: String,
        snapshots: Vec<String>,
        dir: PathBuf,
        failure: Option<StepFailure>,
    },
    DemoRecorded {
        phase: String,
        #[serde(flatten)]
        demo: Demo,
        failure: Option<StepFailure>,
    },
    DemoUploaded {
        flow: String,
        url: String,
    },
    DifferencesFound {
        phase: String,
        differences: Vec<Sorted>,
    },
    DifferencesAccepted {
        phase: String,
        ids: Vec<String>,
    },
    RecoveryStarted {
        phase: String,
        command: String,
        attempt: u32,
        attempts: u32,
    },
    Output {
        text: String,
    },
    QuestionsAsked {
        phase: String,
        questions: Vec<String>,
    },
    QuestionsAnswered {
        phase: String,
        answers: Vec<String>,
    },
    ApprovalRequested {
        phase: String,
        artifact: String,
        content: String,
    },
    Approved {
        phase: String,
        artifact: String,
    },
    RevisionRequested {
        phase: String,
        feedback: String,
    },
    SetupRequested {
        hint: String,
    },
    EnvironmentSaved {
        flows: Vec<String>,
    },
    Steered {
        note: String,
    },
    FollowUpRequested {
        feedback: String,
        resume: bool,
    },
    SliceAdded {
        slice: Slice,
    },
    CancelRequested,
    RunCompleted,
    RunFailed {
        error: String,
    },
    RunCancelled,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expect {
    #[default]
    Pass,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub seq: u64,
    pub at_ms: u64,
    #[serde(flatten)]
    pub event: Event,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Control {
    Cancel,
    Answer { answers: Vec<String> },
    Approve,
    Revise { feedback: String },
    Skip,
    Steer,
    FollowUp,
}

impl Event {
    pub fn describe(&self) -> String {
        match self {
            Event::RunCreated { prompt, .. } => format!("created: {prompt}"),
            Event::RunStarted => "started".into(),
            Event::WorktreeCreated { path, branch, .. } => format!("worktree {} on branch {branch}", path.display()),
            Event::PhaseStarted { phase, kind } => format!("phase {phase} started ({kind})"),
            Event::PhaseCompleted { phase } => format!("phase {phase} completed"),
            Event::CheckStarted { command, run, .. } => format!("check {command}: {run}"),
            Event::CheckFinished {
                command,
                passed,
                expect,
                output,
                ..
            } => match (passed, expect) {
                (true, Expect::Pass) => format!("check {command} passed"),
                (false, Expect::Fail) => format!("check {command} failed, as it should before the change is made"),
                (true, Expect::Fail) => format!("check {command} passed, but it should fail before the change is made"),
                (false, Expect::Pass) => format!("check {command} failed\n{output}"),
            },
            Event::ReviewFinished { round, findings, .. } if findings.is_empty() => format!("review round {round}: nothing to change"),
            Event::ReviewFinished { round, findings, .. } => {
                let listed: Vec<String> = findings.iter().map(|finding| format!("- {finding}")).collect();
                format!("review round {round}: {} to address\n{}", findings.len(), listed.join("\n"))
            }
            Event::PrototypeBuilt { branch, demos, .. } if !demos.is_empty() => {
                let noun = if demos.len() == 1 { "recording" } else { "recordings" };
                format!("proposal mocked on {branch} with {} {noun}", demos.len())
            }
            Event::PrototypeBuilt { branch, screenshots, .. } => {
                format!("prototype built on {branch} with {} screenshots", screenshots.len())
            }
            Event::SlicesPlanned { slices, .. } => format!("planned {} slices:\n{}", slices.len(), slice::describe(slices)),
            Event::SliceStarted { index, name, branch } => format!("slice {index} started: {name} (branch {branch})"),
            Event::SliceCompleted { index } => format!("slice {index} completed"),
            Event::PullRequestOpened { url, slice: Some(slice) } => format!("pull request for slice {slice} opened: {url}"),
            Event::PullRequestOpened { url, slice: None } => format!("pull request opened: {url}"),
            Event::FlowReplayed {
                flow,
                target,
                snapshots,
                failure: None,
                ..
            } => {
                let noun = if snapshots.len() == 1 { "snapshot" } else { "snapshots" };
                format!("flow {flow} passed on the {target} ({} {noun})", snapshots.len())
            }
            Event::FlowReplayed {
                flow,
                target,
                failure: Some(failure),
                ..
            } => format!(
                "flow {flow} failed on the {target} at step {}, {}:\n{}",
                failure.step, failure.description, failure.message
            ),
            Event::DemoRecorded { demo, failure, .. } => {
                let stopped = failure
                    .as_ref()
                    .map(|failure| {
                        format!(
                            "demo of {} stopped at step {}, {}: {}\n",
                            demo.flow, failure.step, failure.description, failure.message
                        )
                    })
                    .unwrap_or_default();
                format!("{stopped}{}", demo.describe())
            }
            Event::DemoUploaded { flow, url } => format!("demo of {flow} uploaded: {url}"),
            Event::DifferencesFound { differences, .. } if differences.is_empty() => {
                "no differences between before and after the change".to_owned()
            }
            Event::DifferencesFound { differences, .. } => {
                let lines: Vec<String> = differences.iter().map(Sorted::describe).collect();
                format!("differences between before and after the change:\n{}", lines.join("\n"))
            }
            Event::DifferencesAccepted { ids, .. } => {
                let noun = if ids.len() == 1 { "difference" } else { "differences" };
                format!("accepted {} {noun}", ids.len())
            }
            Event::RecoveryStarted {
                command,
                attempt,
                attempts,
                ..
            } => {
                format!("sending the {command} result back to the agent (attempt {attempt} of {attempts})")
            }
            Event::Output { text } => text.clone(),
            Event::QuestionsAsked { questions, .. } => {
                let numbered: Vec<String> = questions.iter().enumerate().map(|(i, q)| format!("{}. {q}", i + 1)).collect();
                format!("waiting for answers:\n{}", numbered.join("\n"))
            }
            Event::QuestionsAnswered { .. } => "answers received".into(),
            Event::ApprovalRequested { artifact, content, .. } => {
                format!("waiting for approval of the {artifact}:\n{}", content.trim_end())
            }
            Event::Approved { artifact, .. } => format!("{artifact} approved"),
            Event::RevisionRequested { feedback, .. } => format!("changes requested: {feedback}"),
            Event::SetupRequested { hint } if hint.is_empty() => "working out how to start this application".into(),
            Event::SetupRequested { hint } => format!("working out how to start this application: {hint}"),
            Event::EnvironmentSaved { flows } if flows.is_empty() => "saved the environment to .ralph/config.toml".into(),
            Event::EnvironmentSaved { flows } => {
                format!(
                    "saved the environment to .ralph/config.toml and flows to .ralph/flows: {}",
                    flows.join(", ")
                )
            }
            Event::Steered { note } => format!("note: {note}"),
            Event::FollowUpRequested { feedback, .. } => format!("follow-up: {feedback}"),
            Event::SliceAdded { slice } => format!("added a slice: {}", slice.name),
            Event::CancelRequested => "cancel requested".into(),
            Event::RunCompleted => "completed".into(),
            Event::RunFailed { error } => format!("failed: {error}"),
            Event::RunCancelled => "cancelled".into(),
        }
    }
}
