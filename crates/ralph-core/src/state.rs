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
pub struct Proposal {
    pub branch: String,
    pub notes: String,
    pub demos: Vec<Demo>,
    #[serde(default)]
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Feature,
    Fix,
}

impl Kind {
    const MARK: &str = "kind:";

    pub fn read(notes: &str) -> (Self, &str) {
        let notes = notes.trim_start();
        let (first, rest) = notes.split_once('\n').unwrap_or((notes, ""));
        let first = first.trim().to_lowercase();
        match first.strip_prefix(Self::MARK).map(str::trim) {
            Some(named) if named.starts_with("fix") => (Self::Fix, rest.trim_start()),
            Some(_) => (Self::Feature, rest.trim_start()),
            None => (Self::Feature, notes),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Demo {
    pub flow: String,
    pub screenshots: Vec<PathBuf>,
    pub transcript: Option<PathBuf>,
    pub video: Option<PathBuf>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Box<Demo>>,
}

impl Demo {
    pub fn shareable(&self) -> Option<&PathBuf> {
        self.video.as_ref().or(self.screenshots.last())
    }

    pub fn files(&self) -> impl Iterator<Item = &PathBuf> {
        self.video.iter().chain(&self.transcript).chain(&self.screenshots)
    }

    pub fn shows_something(&self) -> bool {
        self.files().next().is_some()
    }

    pub fn shows_the_same_as(&self, other: &Demo) -> bool {
        let printed = |demo: &Demo| demo.transcript.as_ref().and_then(|path| std::fs::read_to_string(path).ok());
        self.screenshots.is_empty() && other.screenshots.is_empty() && printed(self) == printed(other)
    }

    pub fn describe(&self) -> String {
        let listed = |demo: &Demo| -> Vec<String> { demo.files().map(|path| format!("  {}", path.display())).collect() };
        let before = self
            .before
            .as_ref()
            .map(|before| format!("\nbefore the change:\n{}", listed(before).join("\n")))
            .unwrap_or_default();
        format!("demo of {}:\n{}{before}", self.flow, listed(self).join("\n"))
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
    pub proposal: Option<Proposal>,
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
                        proposal: None,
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
            Event::DemoUploaded { flow, url, before } => {
                let uploaded = self.demos.iter_mut().filter(|demo| demo.flow == *flow);
                let shown = uploaded.filter_map(|demo| if *before { demo.before.as_deref_mut() } else { Some(demo) });
                shown.for_each(|demo| demo.url = Some(url.clone()));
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
            Event::ProposalMocked {
                branch,
                notes,
                demos,
                kind,
                ..
            } => {
                self.proposal = Some(Proposal {
                    branch: branch.clone(),
                    notes: notes.clone(),
                    demos: demos.clone(),
                    kind: *kind,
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
            Event::ApprovalRequested { phase, artifact, content } => self.wait(Waiting::Approval {
                phase: phase.clone(),
                artifact: artifact.clone(),
                content: content.clone(),
            }),
            Event::Approved { .. } | Event::RevisionRequested { .. } => self.leave(Status::Running),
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
