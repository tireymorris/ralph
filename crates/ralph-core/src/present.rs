use serde::Serialize;

use crate::compare::{Sorted, Verdict};
use crate::event::{Event, Expect};
use crate::state::{Demo, FlowState, RunState, SliceState, SliceStatus, Status};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Phase,
    Plain,
    Quiet,
    Good,
    Bad,
    Wait,
    Busy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub tone: Tone,
    pub text: String,
}

impl Entry {
    pub fn of(event: &Event) -> Option<Self> {
        if matches!(event, Event::PhaseCompleted { .. } | Event::RunCreated { .. }) {
            return None;
        }
        let described = event.describe();
        let first_line = || described.lines().next().unwrap_or_default().trim_end_matches(':').to_owned();
        let (tone, text) = match event {
            Event::PhaseStarted { phase, .. } => (Tone::Phase, phase.clone()),
            Event::Output { text } if text.starts_with("skipped:") => (Tone::Quiet, described),
            Event::Output { .. } => (Tone::Plain, described),
            Event::RunCompleted => (Tone::Good, "Done".to_owned()),
            Event::Approved { artifact, .. } => (Tone::Good, format!("You approved {}", reviewed(artifact))),
            Event::DifferencesAccepted { .. } => (Tone::Good, described),
            Event::PullRequestOpened { .. } | Event::DemoUploaded { .. } => (Tone::Good, described),
            Event::CheckFinished { passed, expect, .. } => {
                let as_expected = *passed == (*expect == Expect::Pass);
                (if as_expected { Tone::Good } else { Tone::Bad }, first_line())
            }
            Event::FlowReplayed { failure, target, .. } => {
                let tone = if failure.is_none() {
                    Tone::Good
                } else if target == "base" {
                    Tone::Quiet
                } else {
                    Tone::Bad
                };
                (tone, first_line())
            }
            Event::DifferencesFound { differences, .. } if !differences.is_empty() => {
                let count = differences.len();
                let noun = if count == 1 { "difference" } else { "differences" };
                (Tone::Quiet, format!("{count} {noun} between before and after the change"))
            }
            Event::WorktreeCreated { branch, .. } => (Tone::Quiet, format!("working on branch {branch}")),
            Event::DemoRecorded { demo, failure: None, .. } => {
                let video = if demo.video.is_some() { "a video and " } else { "" };
                let shots = demo.screenshots.len();
                let noun = if shots == 1 { "screenshot" } else { "screenshots" };
                (Tone::Good, format!("recorded a demo of {}: {video}{shots} {noun}", demo.flow))
            }
            Event::DemoRecorded { .. } => (Tone::Bad, first_line()),
            Event::RunFailed { .. } | Event::RunCancelled | Event::CancelRequested => (Tone::Bad, described),
            Event::ApprovalRequested { artifact, .. } => (Tone::Wait, format!("Waiting for you to review {}", reviewed(artifact))),
            Event::RevisionRequested { .. } | Event::RecoveryStarted { .. } | Event::Steered { .. } | Event::FollowUpRequested { .. } => {
                (Tone::Wait, described)
            }
            _ => (Tone::Quiet, described),
        };
        Some(Self { tone, text })
    }
}

fn reviewed(artifact: &str) -> String {
    match artifact {
        "tour" | "differences" => "the result".to_owned(),
        "environment" => "the setup".to_owned(),
        _ if artifact.starts_with("pull-request") => "the pull requests".to_owned(),
        _ if artifact.starts_with("slice ") => artifact.to_owned(),
        _ => format!("the {artifact}"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Done,
    Current,
    Failed,
    Pending,
}

pub fn steps(phases: &[String], state: &RunState) -> Vec<(String, Step)> {
    let finished = state.status == Status::Completed;
    let stopped = state.status.is_terminal() && !finished;
    let current = state.phase.as_ref().and_then(|phase| phases.iter().position(|name| name == phase));
    let step = |index: usize| match current {
        _ if finished => Step::Done,
        Some(current) if index < current => Step::Done,
        Some(current) if index == current && stopped => Step::Failed,
        Some(current) if index == current => Step::Current,
        _ => Step::Pending,
    };
    phases.iter().enumerate().map(|(index, name)| (name.clone(), step(index))).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub text: &'static str,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub label: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Row {
    pub tone: Option<Tone>,
    pub title: String,
    pub note: String,
    pub tags: Vec<Tag>,
    pub detail: String,
    pub points: Vec<String>,
    pub code: String,
    pub links: Vec<Link>,
}

impl Row {
    pub fn text(&self) -> String {
        let note = if self.note.is_empty() {
            String::new()
        } else {
            format!(" ({})", self.note)
        };
        let tags: String = self.tags.iter().map(|tag| format!(" [{}]", tag.text)).collect();
        let indented = |line: &str| format!("   {line}");
        let mut lines = vec![format!("{}{note}{tags}", self.title)];
        lines.extend(self.detail.lines().map(indented));
        lines.extend(self.points.iter().map(|point| format!("   - {point}")));
        lines.extend(self.links.iter().map(|link| indented(&link.target)));
        lines.extend(self.code.lines().map(str::to_owned));
        lines.join("\n")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub rows: Vec<Row>,
}

impl Section {
    pub fn text(&self) -> Vec<String> {
        self.rows.iter().map(Row::text).collect()
    }
}

pub fn sections(state: &RunState) -> Vec<Section> {
    let all = [
        pull_requests(&state.pull_requests),
        differences(&state.differences),
        slices(&state.slices),
        flows(&state.flows, state.setup.is_none()),
        demos(&state.demos),
    ];
    all.into_iter().filter(|section| !section.rows.is_empty()).collect()
}

pub fn pull_requests(urls: &[String]) -> Section {
    let rows = urls.iter().map(|url| Row {
        title: format!("#{}", url.rsplit('/').next().unwrap_or(url)),
        links: vec![link(url, url)],
        ..Row::default()
    });
    Section {
        title: "Pull requests",
        rows: rows.collect(),
    }
}

pub fn slices(slices: &[SliceState]) -> Section {
    let rows = slices.iter().enumerate().map(|(index, state)| Row {
        tone: Some(match state.status {
            SliceStatus::Pending => Tone::Quiet,
            SliceStatus::Building => Tone::Busy,
            SliceStatus::Built => Tone::Good,
            SliceStatus::Stopped => Tone::Bad,
        }),
        title: format!("{}. {}", index + 1, state.slice.name),
        note: match &state.branch {
            Some(branch) => format!("{} on {branch}", state.status.label()),
            None => state.status.label().to_owned(),
        },
        detail: state.slice.outcome.clone(),
        points: state.slice.tests.clone(),
        links: state.pull_request.iter().map(|url| link(url, url)).collect(),
        ..Row::default()
    });
    Section {
        title: "Build",
        rows: rows.collect(),
    }
}

pub fn flows(flows: &[FlowState], compared: bool) -> Section {
    let rows = flows.iter().map(|flow| {
        let count = flow.snapshots.len();
        let (tone, detail) = match &flow.failure {
            Some(failure) => (
                if flow.target == "base" { Tone::Quiet } else { Tone::Bad },
                format!("failed at step {}, {}: {}", failure.step, failure.description, failure.message),
            ),
            None => (
                Tone::Good,
                format!("passed, {count} {}", if count == 1 { "snapshot" } else { "snapshots" }),
            ),
        };
        Row {
            tone: Some(tone),
            title: flow.flow.clone(),
            note: if compared {
                format!("on the {}", flow.target)
            } else {
                String::new()
            },
            detail,
            links: vec![link("snapshots", &flow.dir.to_string_lossy())],
            ..Row::default()
        }
    });
    Section {
        title: "Flows",
        rows: rows.collect(),
    }
}

pub fn differences(differences: &[Sorted]) -> Section {
    let rows = differences.iter().map(|sorted| {
        let verdict = match sorted.verdict {
            Some(Verdict::Intended) => Some(tag("intended", Tone::Good)),
            Some(Verdict::Regression) => Some(tag("possible regression", Tone::Bad)),
            None if sorted.accepted => None,
            None => Some(tag("not sorted", Tone::Quiet)),
        };
        Row {
            title: format!("{}/{}", sorted.difference.flow, sorted.difference.snapshot),
            note: sorted.difference.kind.label().to_owned(),
            tags: verdict
                .into_iter()
                .chain(sorted.accepted.then(|| tag("accepted", Tone::Busy)))
                .collect(),
            detail: sorted.reason.clone(),
            code: sorted.difference.diff.clone(),
            ..Row::default()
        }
    });
    Section {
        title: "Before and after",
        rows: rows.collect(),
    }
}

pub fn demos(demos: &[Demo]) -> Section {
    let rows = demos.iter().map(|demo| {
        let files = demo.files().map(|path| {
            let name = path
                .file_name()
                .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy());
            link(&name, &path.to_string_lossy())
        });
        Row {
            title: demo.flow.clone(),
            links: files.chain(demo.url.iter().map(|url| link(url, url))).collect(),
            ..Row::default()
        }
    });
    Section {
        title: "Demo",
        rows: rows.collect(),
    }
}

fn tag(text: &'static str, tone: Tone) -> Tag {
    Tag { text, tone }
}

fn link(label: &str, target: &str) -> Link {
    Link {
        label: label.to_owned(),
        target: target.to_owned(),
    }
}
