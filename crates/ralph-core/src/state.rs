use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::compare::Sorted;
use crate::event::{Event, Record};
use crate::flow::StepFailure;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SliceStatus {
    Pending,
    Building,
    Built,
    Stopped,
}

impl SliceStatus {
    pub fn label(self) -> &'static str {
        match self {
            SliceStatus::Pending => "pending",
            SliceStatus::Building => "building",
            SliceStatus::Built => "built",
            SliceStatus::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Prototype {
    pub branch: String,
    pub notes: String,
    pub screenshots: Vec<PathBuf>,
    #[serde(default)]
    pub demos: Vec<Demo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Demo {
    pub flow: String,
    pub screenshots: Vec<PathBuf>,
    pub transcript: Option<PathBuf>,
    pub video: Option<PathBuf>,
    #[serde(default)]
    pub url: Option<String>,
}

impl Demo {
    pub fn shareable(&self) -> Option<&PathBuf> {
        self.video.as_ref().or(self.screenshots.last())
    }

    pub fn files(&self) -> impl Iterator<Item = &PathBuf> {
        self.video.iter().chain(&self.transcript).chain(&self.screenshots)
    }

    pub fn describe(&self) -> String {
        let files: Vec<String> = self.files().map(|path| format!("  {}", path.display())).collect();
        format!("demo of {}:\n{}", self.flow, files.join("\n"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FlowState {
    pub flow: String,
    pub target: String,
    pub snapshots: Vec<String>,
    pub dir: PathBuf,
    pub failure: Option<StepFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SliceState {
    #[serde(flatten)]
    pub slice: Slice,
    pub status: SliceStatus,
    pub branch: Option<String>,
    pub pull_request: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunState {
    pub status: Status,
    pub prompt: String,
    pub auto: bool,
    pub pause: bool,
    pub waiting: Option<Waiting>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub error: Option<String>,
    pub worktree: Option<PathBuf>,
    pub branch: Option<String>,
    pub phase: Option<String>,
    pub pull_requests: Vec<String>,
    pub prototype: Option<Prototype>,
    pub slices: Vec<SliceState>,
    pub flows: Vec<FlowState>,
    pub differences: Vec<Sorted>,
    pub demos: Vec<Demo>,
    pub notes: Vec<String>,
    pub setup: Option<String>,
    #[serde(skip)]
    pub base: String,
    #[serde(skip)]
    pub done: BTreeSet<String>,
    #[serde(skip)]
    pub extended: bool,
    #[serde(skip)]
    pub extension: Option<String>,
    pub event_count: u64,
}

impl RunState {
    pub fn fold<'a>(records: impl IntoIterator<Item = &'a Record>) -> Option<Self> {
        let mut state: Option<Self> = None;
        for record in records {
            match (&mut state, &record.event) {
                (None, Event::RunCreated { prompt, auto, pause }) => {
                    state = Some(Self {
                        status: Status::Pending,
                        prompt: prompt.clone(),
                        auto: *auto,
                        pause: *pause,
                        waiting: None,
                        created_at_ms: record.at_ms,
                        updated_at_ms: record.at_ms,
                        error: None,
                        worktree: None,
                        branch: None,
                        phase: None,
                        pull_requests: Vec::new(),
                        prototype: None,
                        slices: Vec::new(),
                        flows: Vec::new(),
                        differences: Vec::new(),
                        demos: Vec::new(),
                        notes: Vec::new(),
                        setup: None,
                        base: String::new(),
                        done: BTreeSet::new(),
                        extended: false,
                        extension: None,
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
            | Event::CheckStarted { .. }
            | Event::CheckFinished { .. }
            | Event::ReviewFinished { .. }
            | Event::EnvironmentSaved { .. }
            | Event::RecoveryStarted { .. } => {}
            Event::FlowReplayed {
                flow,
                target,
                snapshots,
                dir,
                failure,
                ..
            } => {
                self.flows.retain(|known| (&known.flow, &known.target) != (flow, target));
                self.flows.push(FlowState {
                    flow: flow.clone(),
                    target: target.clone(),
                    snapshots: snapshots.clone(),
                    dir: dir.clone(),
                    failure: failure.clone(),
                });
            }
            Event::DemoUploaded { flow, url } => {
                let uploaded = self.demos.iter_mut().filter(|demo| demo.flow == *flow);
                uploaded.for_each(|demo| demo.url = Some(url.clone()));
            }
            Event::DemoRecorded { demo, .. } => {
                self.demos.retain(|known| known.flow != demo.flow);
                self.demos.push(demo.clone());
            }
            Event::DifferencesFound { differences, .. } => self.differences = differences.clone(),
            Event::DifferencesAccepted { ids, .. } => {
                let accepted = self.differences.iter_mut().filter(|sorted| ids.contains(&sorted.difference.id));
                accepted.for_each(|sorted| sorted.accepted = true);
            }
            Event::PrototypeBuilt {
                branch,
                notes,
                screenshots,
                demos,
                ..
            } => {
                self.prototype = Some(Prototype {
                    branch: branch.clone(),
                    notes: notes.clone(),
                    screenshots: screenshots.clone(),
                    demos: demos.clone(),
                });
            }
            Event::SlicesPlanned { slices, .. } => {
                self.slices = slices
                    .iter()
                    .map(|slice| SliceState {
                        slice: slice.clone(),
                        status: SliceStatus::Pending,
                        branch: None,
                        pull_request: None,
                    })
                    .collect();
            }
            Event::SliceStarted { index, branch, .. } => {
                if let Some(slice) = self.slice_mut(*index) {
                    slice.status = SliceStatus::Building;
                    slice.branch = Some(branch.clone());
                }
            }
            Event::SliceCompleted { index } => {
                if let Some(slice) = self.slice_mut(*index) {
                    slice.status = SliceStatus::Built;
                }
            }
            Event::PullRequestOpened { url, slice } => {
                self.pull_requests.push(url.clone());
                if let Some(slice) = slice.and_then(|index| self.slice_mut(index)) {
                    slice.pull_request = Some(url.clone());
                }
            }
            Event::PhaseStarted { phase, .. } => self.phase = Some(phase.clone()),
            Event::PhaseCompleted { phase } => {
                self.done.insert(phase.clone());
            }
            Event::SetupRequested { hint } => self.setup = Some(hint.clone()),
            Event::Steered { note } => self.notes.push(note.clone()),
            Event::FollowUpRequested { feedback, resume } => {
                self.leave(Status::Pending);
                self.error = None;
                self.notes.push(feedback.clone());
                if !resume {
                    self.done.clear();
                    self.extended = true;
                    self.extension = Some(feedback.clone());
                }
            }
            Event::SliceAdded { slice } => {
                self.extension = None;
                self.slices.push(SliceState {
                    slice: slice.clone(),
                    status: SliceStatus::Pending,
                    branch: None,
                    pull_request: None,
                });
            }
            Event::RunStarted => self.status = Status::Running,
            Event::WorktreeCreated { path, branch, base } => {
                self.worktree = Some(path.clone());
                self.branch = Some(branch.clone());
                self.base.clone_from(base);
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
        if status.is_terminal() {
            for slice in self.slices.iter_mut().filter(|slice| slice.status == SliceStatus::Building) {
                slice.status = SliceStatus::Stopped;
            }
        }
    }

    fn slice_mut(&mut self, index: u32) -> Option<&mut SliceState> {
        self.slices.get_mut((index as usize).checked_sub(1)?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunSummary {
    pub id: RunId,
    #[serde(flatten)]
    pub state: RunState,
}
