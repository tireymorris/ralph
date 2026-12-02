use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::event::{Event, Record};
use crate::id::RunId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pending,
    Running,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
}

impl Status {
    pub fn is_terminal(self) -> bool {
        matches!(self, Status::Completed | Status::Failed | Status::Cancelled)
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Pending => "pending",
            Status::Running => "running",
            Status::Cancelling => "cancelling",
            Status::Completed => "completed",
            Status::Failed => "failed",
            Status::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunState {
    pub status: Status,
    pub prompt: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub error: Option<String>,
    pub worktree: Option<PathBuf>,
    pub branch: Option<String>,
    pub phase: Option<String>,
    pub event_count: u64,
}

impl RunState {
    pub fn fold<'a>(records: impl IntoIterator<Item = &'a Record>) -> Option<Self> {
        let mut state: Option<Self> = None;
        for record in records {
            match (&mut state, &record.event) {
                (None, Event::RunCreated { prompt }) => {
                    state = Some(Self {
                        status: Status::Pending,
                        prompt: prompt.clone(),
                        created_at_ms: record.at_ms,
                        updated_at_ms: record.at_ms,
                        error: None,
                        worktree: None,
                        branch: None,
                        phase: None,
                        event_count: 1,
                    });
                }
                (Some(state), _) => state.apply(record),
                (None, _) => {}
            }
        }
        state
    }

    pub fn apply(&mut self, record: &Record) {
        self.updated_at_ms = record.at_ms;
        self.event_count += 1;
        match &record.event {
            Event::RunCreated { .. }
            | Event::Output { .. }
            | Event::PhaseCompleted { .. }
            | Event::CheckStarted { .. }
            | Event::CheckFinished { .. } => {}
            Event::PhaseStarted { phase, .. } => self.phase = Some(phase.clone()),
            Event::RunStarted => self.status = Status::Running,
            Event::WorktreeCreated { path, branch } => {
                self.worktree = Some(path.clone());
                self.branch = Some(branch.clone());
            }
            Event::CancelRequested => self.status = Status::Cancelling,
            Event::RunCompleted => self.status = Status::Completed,
            Event::RunCancelled => self.status = Status::Cancelled,
            Event::RunFailed { error } => {
                self.status = Status::Failed;
                self.error = Some(error.clone());
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunSummary {
    pub id: RunId,
    #[serde(flatten)]
    pub state: RunState,
}
