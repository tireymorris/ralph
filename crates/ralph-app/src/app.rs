use std::path::PathBuf;

use iced::widget::markdown;
use ralph_core::command::{Capability, Command, Outcome};
use ralph_core::engine::Engine;
use ralph_core::event::Event;
use ralph_core::id::RunId;
use ralph_core::state::{Demo, RunState, RunSummary, Status, Waiting};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Runs,
    Repository,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Done,
    Current,
    Failed,
    Pending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Phase,
    Plain,
    Quiet,
    Good,
    Bad,
    Wait,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub tone: Tone,
    pub text: String,
}

impl Entry {
    fn of(event: &Event) -> Option<Self> {
        if matches!(event, Event::PhaseCompleted { .. } | Event::RunCreated { .. }) {
            return None;
        }
        let described = event.describe();
        let first_line = || described.lines().next().unwrap_or_default().trim_end_matches(':').to_owned();
        let (tone, text) = match event {
            Event::PhaseStarted { phase, .. } => (Tone::Phase, phase.clone()),
            Event::Output { text } if text.starts_with("skipped:") => (Tone::Quiet, described),
            Event::Output { .. } => (Tone::Plain, described),
            Event::RunCompleted | Event::Approved { .. } | Event::QuestionsAnswered { .. } | Event::DifferencesAccepted { .. } => {
                (Tone::Good, described)
            }
            Event::PullRequestOpened { .. } | Event::DemoUploaded { .. } => (Tone::Good, described),
            Event::CheckFinished { passed, expect, .. } => {
                let as_expected = *passed == (*expect == ralph_core::event::Expect::Pass);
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
            Event::WorktreeCreated { branch, .. } => (Tone::Quiet, format!("working on branch {branch}")),
            Event::DemoRecorded { demo, failure: None, .. } => {
                let video = if demo.video.is_some() { "a video and " } else { "" };
                let shots = demo.screenshots.len();
                let noun = if shots == 1 { "screenshot" } else { "screenshots" };
                (Tone::Good, format!("recorded a demo of {}: {video}{shots} {noun}", demo.flow))
            }
            Event::DemoRecorded { .. } => (Tone::Bad, first_line()),
            Event::RunFailed { .. } | Event::RunCancelled | Event::CancelRequested => (Tone::Bad, described),
            Event::QuestionsAsked { .. } | Event::ApprovalRequested { .. } => (Tone::Wait, first_line()),
            Event::RevisionRequested { .. } | Event::RecoveryStarted { .. } => (Tone::Wait, described),
            _ => (Tone::Quiet, described),
        };
        Some(Self { tone, text })
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    PromptChanged(String),
    AutoToggled(bool),
    PauseToggled(bool),
    StartPressed,
    CancelPressed,
    AnswerChanged(usize, String),
    AnswersSubmitted,
    FeedbackChanged(String),
    RevisePressed,
    ApprovePressed,
    RunSelected(RunId),
    FragmentSelected(String),
    TabSelected(Tab),
    Opened(String),
    Tick,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRow {
    pub id: RunId,
    pub status: &'static str,
    pub prompt: String,
    pub selected: bool,
    pub updated_at_ms: u64,
}

pub struct App {
    engine: Engine,
    runs: Vec<RunSummary>,
    selected: Option<RunId>,
    timeline: Vec<String>,
    log: Vec<Entry>,
    review: Option<(String, Vec<markdown::Item>)>,
    phases: Vec<String>,
    tab: Tab,
    next_seq: u64,
    prompt: String,
    auto: bool,
    pause: bool,
    answers: Vec<String>,
    feedback: String,
    error: Option<String>,
    profile_lines: Vec<String>,
    pipeline_lines: Vec<String>,
    environment_lines: Vec<String>,
    flow_lines: Vec<String>,
    fragment_rows: Vec<(String, &'static str)>,
    viewed_fragment: Option<(String, String)>,
}

impl App {
    pub fn new(engine: Engine) -> Self {
        let mut app = Self {
            engine,
            runs: Vec::new(),
            selected: None,
            timeline: Vec::new(),
            log: Vec::new(),
            review: None,
            phases: Vec::new(),
            tab: Tab::Runs,
            next_seq: 0,
            prompt: String::new(),
            auto: false,
            pause: false,
            answers: Vec::new(),
            feedback: String::new(),
            error: None,
            profile_lines: Vec::new(),
            pipeline_lines: Vec::new(),
            environment_lines: Vec::new(),
            flow_lines: Vec::new(),
            fragment_rows: Vec::new(),
            viewed_fragment: None,
        };
        app.refresh();
        if let Some(latest) = app.runs.first().map(|run| run.id.clone()) {
            app.select(latest);
        }
        app
    }

    pub fn surface_for(capability: Capability) -> &'static str {
        match capability {
            Capability::StartRun => "prompt composer",
            Capability::CancelRun => "cancel button",
            Capability::AnswerQuestions => "question form",
            Capability::Approve => "approve button",
            Capability::Revise => "request changes form",
            Capability::ListRuns => "run list",
            Capability::ShowRun => "run header",
            Capability::ListSlices => "slice list",
            Capability::ShowPrototype => "prototype screenshots",
            Capability::WatchRun => "run timeline",
            Capability::ShowProfile => "profile panel",
            Capability::ListFragments => "fragment list",
            Capability::ShowFragment => "fragment viewer",
            Capability::ShowPipeline => "pipeline panel",
            Capability::ShowEnvironment => "environment panel",
            Capability::ListFlows => "flow list",
            Capability::ShowFlowResults => "flow results",
            Capability::ShowDifferences => "difference list",
            Capability::ShowDemo => "demo gallery",
        }
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::PromptChanged(prompt) => {
                self.prompt = prompt;
                self.error = None;
            }
            Message::StartPressed => {
                if let Some(Outcome::RunStarted { run }) = self.dispatch(Command::StartRun {
                    prompt: self.prompt.clone(),
                    auto: self.auto,
                    pause: self.pause,
                }) {
                    self.prompt.clear();
                    self.select(run);
                }
            }
            Message::AutoToggled(auto) => self.auto = auto,
            Message::PauseToggled(pause) => self.pause = pause,
            Message::AnswerChanged(index, answer) => {
                if let Some(slot) = self.answers.get_mut(index) {
                    *slot = answer;
                }
            }
            Message::AnswersSubmitted => {
                if let Some(run) = self.selected.clone() {
                    let answers = self.answers.clone();
                    self.dispatch(Command::AnswerQuestions { run, answers });
                }
            }
            Message::FeedbackChanged(feedback) => {
                self.feedback = feedback;
                self.error = None;
            }
            Message::RevisePressed => {
                if let Some(run) = self.selected.clone() {
                    let feedback = self.feedback.clone();
                    if self.dispatch(Command::Revise { run, feedback }).is_some() {
                        self.feedback.clear();
                    }
                }
            }
            Message::ApprovePressed => {
                if let Some(run) = self.selected.clone() {
                    self.dispatch(Command::Approve { run });
                }
            }
            Message::CancelPressed => {
                if let Some(run) = self.selected.clone() {
                    self.dispatch(Command::CancelRun { run });
                }
            }
            Message::RunSelected(run) => {
                self.viewed_fragment = None;
                self.tab = Tab::Runs;
                self.select(run);
            }
            Message::FragmentSelected(name) => match self.engine.fragments().and_then(|fragments| fragments.get(&name)) {
                Ok(fragment) => {
                    self.viewed_fragment = Some((fragment.name, fragment.text));
                    self.tab = Tab::Repository;
                }
                Err(error) => self.error = Some(error.to_string()),
            },
            Message::TabSelected(tab) => self.tab = tab,
            Message::Opened(target) => self.error = open::that_detached(&target).err().map(|error| format!("{target}: {error}")),
            Message::Tick => self.refresh(),
        }
    }

    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn log(&self) -> &[Entry] {
        &self.log
    }

    pub fn review(&self) -> Option<&[markdown::Item]> {
        self.review.as_ref().map(|(_, items)| items.as_slice())
    }

    pub fn selected_state(&self) -> Option<&RunState> {
        self.selected_run().map(|run| &run.state)
    }

    pub fn steps(&self) -> Vec<(String, Step)> {
        let Some(state) = self.selected_state() else {
            return Vec::new();
        };
        let finished = state.status == Status::Completed;
        let stopped = state.status.is_terminal() && !finished;
        let current = state
            .phase
            .as_ref()
            .and_then(|phase| self.phases.iter().position(|name| name == phase));
        let step = |index: usize| match current {
            _ if finished => Step::Done,
            Some(current) if index < current => Step::Done,
            Some(current) if index == current && stopped => Step::Failed,
            Some(current) if index == current => Step::Current,
            _ => Step::Pending,
        };
        self.phases
            .iter()
            .enumerate()
            .map(|(index, name)| (name.clone(), step(index)))
            .collect()
    }

    pub fn auto(&self) -> bool {
        self.auto
    }

    pub fn pause(&self) -> bool {
        self.pause
    }

    pub fn waiting(&self) -> Option<&Waiting> {
        self.selected_run().and_then(|run| run.state.waiting.as_ref())
    }

    pub fn answers(&self) -> &[String] {
        &self.answers
    }

    pub fn feedback(&self) -> &str {
        &self.feedback
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn profile_lines(&self) -> &[String] {
        &self.profile_lines
    }

    pub fn pipeline_lines(&self) -> &[String] {
        &self.pipeline_lines
    }

    pub fn environment_lines(&self) -> &[String] {
        &self.environment_lines
    }

    pub fn flow_lines(&self) -> &[String] {
        &self.flow_lines
    }

    pub fn fragment_rows(&self) -> &[(String, &'static str)] {
        &self.fragment_rows
    }

    pub fn viewed_fragment(&self) -> Option<(&str, &str)> {
        self.viewed_fragment.as_ref().map(|(name, text)| (name.as_str(), text.as_str()))
    }

    pub fn timeline(&self) -> &[String] {
        &self.timeline
    }

    pub fn repo_label(&self) -> String {
        self.engine.repo().display().to_string()
    }

    pub fn run_rows(&self) -> Vec<RunRow> {
        self.runs
            .iter()
            .map(|run| RunRow {
                id: run.id.clone(),
                status: run.state.status.label(),
                prompt: run.state.prompt.clone(),
                updated_at_ms: run.state.updated_at_ms,
                selected: self.selected.as_ref() == Some(&run.id),
            })
            .collect()
    }

    pub fn slice_lines(&self) -> Vec<String> {
        let slices = self.selected_run().map(|run| run.state.slices.as_slice()).unwrap_or_default();
        slices
            .iter()
            .enumerate()
            .map(|(index, state)| {
                let (slice, status) = (&state.slice, state.status.label());
                format!("{}. {} ({status}): {}", index + 1, slice.name, slice.outcome)
            })
            .collect()
    }

    pub fn flow_result_lines(&self) -> Vec<String> {
        let flows = self.selected_run().map(|run| run.state.flows.as_slice()).unwrap_or_default();
        flows.iter().map(|flow| flow.describe()).collect()
    }

    pub fn difference_lines(&self) -> Vec<String> {
        let differences = self.selected_run().map(|run| run.state.differences.as_slice()).unwrap_or_default();
        differences.iter().map(|sorted| sorted.describe()).collect()
    }

    pub fn demo_lines(&self) -> Vec<String> {
        let demos = self.selected_run().map(|run| run.state.demos.as_slice()).unwrap_or_default();
        let files = |demo: &Demo| demo.files().map(|path| format!("  {}", path.display())).collect::<Vec<_>>();
        demos
            .iter()
            .flat_map(|demo| std::iter::once(demo.flow.clone()).chain(files(demo)))
            .collect()
    }

    pub fn gallery(&self) -> Vec<PathBuf> {
        if matches!(self.waiting(), Some(Waiting::Approval { artifact, .. }) if artifact == "prototype") {
            return self.prototype_screenshots().to_vec();
        }
        let demos = self.selected_run().map(|run| run.state.demos.as_slice()).unwrap_or_default();
        demos.iter().flat_map(|demo| demo.screenshots.iter().cloned()).collect()
    }

    pub fn prototype_screenshots(&self) -> &[PathBuf] {
        let prototype = self.selected_run().and_then(|run| run.state.prototype.as_ref());
        prototype.map(|prototype| prototype.screenshots.as_slice()).unwrap_or_default()
    }

    pub fn selected_status(&self) -> Option<&'static str> {
        self.selected_run().map(|run| run.state.status.label())
    }

    pub fn can_cancel(&self) -> bool {
        self.selected_run().is_some_and(|run| !run.state.status.is_terminal())
    }

    fn selected_run(&self) -> Option<&RunSummary> {
        self.runs.iter().find(|run| self.selected.as_ref() == Some(&run.id))
    }

    fn dispatch(&mut self, command: Command) -> Option<Outcome> {
        let result = self.engine.dispatch(command);
        self.error = result.as_ref().err().map(ToString::to_string);
        self.refresh();
        result.ok()
    }

    fn select(&mut self, run: RunId) {
        self.selected = Some(run);
        self.timeline.clear();
        self.log.clear();
        self.next_seq = 0;
        self.refresh();
    }

    fn refresh(&mut self) {
        self.profile_lines = match self.engine.profile() {
            Ok(profile) => profile.describe(),
            Err(error) => vec![error.to_string()],
        };
        self.pipeline_lines = match self.engine.pipeline() {
            Ok(pipeline) => {
                self.phases = pipeline.phases.iter().map(|phase| phase.name.clone()).collect();
                pipeline.describe()
            }
            Err(error) => vec![error.to_string()],
        };
        self.environment_lines = match self.engine.environment() {
            Ok(environment) => environment.map(|environment| environment.describe()).unwrap_or_default(),
            Err(error) => vec![error.to_string()],
        };
        self.flow_lines = match self.engine.flows() {
            Ok(flows) => flows.iter().map(|flow| flow.summary()).collect(),
            Err(error) => vec![error.to_string()],
        };
        if let Ok(fragments) = self.engine.fragments() {
            self.fragment_rows = fragments.list().into_iter().map(|f| (f.name, f.source.label())).collect();
        }
        match self.engine.runs() {
            Ok(runs) => self.runs = runs,
            Err(error) => self.error = Some(error.to_string()),
        }
        let questions = match self.waiting() {
            Some(Waiting::Answers { questions, .. }) => questions.len(),
            _ => 0,
        };
        self.answers.resize(questions, String::new());
        let content = match self.waiting() {
            Some(Waiting::Approval { content, .. }) => Some(content.clone()),
            _ => None,
        };
        if content.as_ref() != self.review.as_ref().map(|(source, _)| source) {
            self.review = content.map(|content| {
                let items = markdown::parse(&content).collect();
                (content, items)
            });
        }
        let Some(run) = &self.selected else { return };
        if let Ok(records) = self.engine.events(run, self.next_seq) {
            for record in records {
                self.next_seq = record.seq + 1;
                self.log.extend(Entry::of(&record.event));
                self.timeline.push(record.event.describe());
            }
        }
    }
}
