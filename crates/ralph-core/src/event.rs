use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    RunCreated {
        prompt: String,
    },
    RunStarted,
    WorktreeCreated {
        path: PathBuf,
        branch: String,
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
        output: String,
    },
    Output {
        text: String,
    },
    CancelRequested,
    RunCompleted,
    RunFailed {
        error: String,
    },
    RunCancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub seq: u64,
    pub at_ms: u64,
    #[serde(flatten)]
    pub event: Event,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Control {
    Cancel,
}

impl Event {
    pub fn describe(&self) -> String {
        match self {
            Event::RunCreated { prompt } => format!("created: {prompt}"),
            Event::RunStarted => "started".into(),
            Event::WorktreeCreated { path, branch } => format!("worktree {} on branch {branch}", path.display()),
            Event::PhaseStarted { phase, kind } => format!("phase {phase} started ({kind})"),
            Event::PhaseCompleted { phase } => format!("phase {phase} completed"),
            Event::CheckStarted { command, run, .. } => format!("check {command}: {run}"),
            Event::CheckFinished { command, passed: true, .. } => format!("check {command} passed"),
            Event::CheckFinished { command, output, .. } => format!("check {command} failed\n{output}"),
            Event::Output { text } => text.clone(),
            Event::CancelRequested => "cancel requested".into(),
            Event::RunCompleted => "completed".into(),
            Event::RunFailed { error } => format!("failed: {error}"),
            Event::RunCancelled => "cancelled".into(),
        }
    }
}
