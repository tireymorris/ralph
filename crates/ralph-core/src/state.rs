use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::event::{Event, Record};
use crate::id::RunId;
use crate::slice::Slice;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pending,
    Running,
    Waiting,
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
            Status::Waiting => "waiting",
            Status::Cancelling => "cancelling",
            Status::Completed => "completed",
            Status::Failed => "failed",
            Status::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "for", rename_all = "snake_case")]
pub enum Waiting {
    Answers { phase: String, questions: Vec<String> },
    Approval { phase: String, artifact: String, content: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunState {
    pub status: Status,
    pub prompt: String,
    pub auto: bool,
    pub waiting: Option<Waiting>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub error: Option<String>,
    pub worktree: Option<PathBuf>,
    pub branch: Option<String>,
    pub phase: Option<String>,
    pub pull_request: Option<String>,
    pub slices: Vec<Slice>,
    pub event_count: u64,
}

impl RunState {
    pub fn fold<'a>(records: impl IntoIterator<Item = &'a Record>) -> Option<Self> {
        let mut state: Option<Self> = None;
        for record in records {
            match (&mut state, &record.event) {
                (None, Event::RunCreated { prompt, auto }) => {
                    state = Some(Self {
                        status: Status::Pending,
                        prompt: prompt.clone(),
                        auto: *auto,
                        waiting: None,
                        created_at_ms: record.at_ms,
                        updated_at_ms: record.at_ms,
                        error: None,
                        worktree: None,
                        branch: None,
                        phase: None,
                        pull_request: None,
                        slices: Vec::new(),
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
            | Event::CheckFinished { .. }
            | Event::ReviewFinished { .. }
            | Event::RecoveryStarted { .. } => {}
            Event::SlicesPlanned { slices, .. } => self.slices.clone_from(slices),
            Event::PullRequestOpened { url } => self.pull_request = Some(url.clone()),
            Event::PhaseStarted { phase, .. } => self.phase = Some(phase.clone()),
            Event::RunStarted => self.status = Status::Running,
            Event::WorktreeCreated { path, branch, .. } => {
                self.worktree = Some(path.clone());
                self.branch = Some(branch.clone());
            }
            Event::QuestionsAsked { phase, questions } => self.wait(Waiting::Answers {
                phase: phase.clone(),
                questions: questions.clone(),
            }),
            Event::ApprovalRequested { phase, artifact, content } => self.wait(Waiting::Approval {
                phase: phase.clone(),
                artifact: artifact.clone(),
                content: content.clone(),
            }),
            Event::QuestionsAnswered { .. } | Event::Approved { .. } | Event::RevisionRequested { .. } => self.leave(Status::Running),
            Event::CancelRequested => self.leave(Status::Cancelling),
            Event::RunCompleted => self.leave(Status::Completed),
            Event::RunCancelled => self.leave(Status::Cancelled),
            Event::RunFailed { error } => {
                self.leave(Status::Failed);
                self.error = Some(error.clone());
            }
        }
    }

    fn wait(&mut self, waiting: Waiting) {
        self.status = Status::Waiting;
        self.waiting = Some(waiting);
    }

    fn leave(&mut self, status: Status) {
        self.status = status;
        self.waiting = None;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunSummary {
    pub id: RunId,
    #[serde(flatten)]
    pub state: RunState,
}
