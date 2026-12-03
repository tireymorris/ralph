use std::path::{Path, PathBuf};

use iced::widget::{markdown, text_editor};
use ralph_core::command::{Command, Outcome};
use ralph_core::config::{RepoConfig, config_path};
use ralph_core::engine::Engine;
use ralph_core::fragments::{FragmentDetail, FragmentInfo, FragmentSource};
use ralph_core::id::RunId;
use ralph_core::pipeline::{self, PHASES, Stage};
use ralph_core::present;
pub use ralph_core::present::{Entry, Section, Step, Tone};
use ralph_core::runner::DEFAULT_RUNNER;
use ralph_core::state::{Demo, Kind, RunState, RunSummary, Waiting};

const RECENTS: usize = 8;
const SETUP_STEPS: [&str; 1] = ["setup"];
const PROPOSAL: &str = "proposal";
const SETUP: &str = "Set up";
const TOUR: &str = "tour";
const FRAMES: &str = "frames";
const STOP: &str = "## ";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    New,
    Runs,
    Repository,
    Instructions,
}

#[derive(Debug, Clone)]
pub enum Message {
    PromptChanged(String),
    PromptEdited(text_editor::Action),
    FeedbackEdited(text_editor::Action),
    AutoToggled(bool),
    PauseToggled(bool),
    StartPressed,
    CancelPressed,
    DiscardPressed,
    DiscardConfirmed,
    DiscardDropped,
    FeedbackChanged(String),
    RevisePressed,
    ApprovePressed,
    NewPressed,
    SetupHintChanged(String),
    SetupPressed,
    RunnerSelected(String),
    FragmentEdited(text_editor::Action),
    FragmentSavePressed,
    FragmentResetPressed,
    OpenPressed,
    RepositoryPicked(Option<PathBuf>),
    NoteChanged(String),
    NotePressed,
    RunSelected(RunId),
    FragmentSelected(String),
    TabSelected(Tab),
    DeclinePressed,
    DetailsToggled,
    ExpandToggled,
    Escaped,
    StopSelected(usize),
    StopStepped(bool),
    ShotSelected(usize),
    ShotStepped(bool),
    PlayToggled,
    Beat,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shot {
    pub path: PathBuf,
    pub flow: String,
    pub caption: String,
    pub transcript: Option<PathBuf>,
    pub before: Option<PathBuf>,
}

pub struct App {
    shot: usize,
    playing: bool,
    reel: Vec<PathBuf>,
    reel_before: Vec<PathBuf>,
    details_open: bool,
    discarding: bool,
    expanded: bool,
    frame: usize,
    transcript: Option<(PathBuf, String)>,
    engine: Engine,
    runs: Vec<RunSummary>,
    selected: Option<RunId>,
    log: Vec<Entry>,
    review: Option<(String, Vec<markdown::Item>)>,
    tour: Vec<(String, Vec<markdown::Item>)>,
    stop: usize,
    tab: Tab,
    next_seq: u64,
    prompt: String,
    auto: bool,
    pause: bool,
    feedback: String,
    note: String,
    error: Option<String>,
    profile_lines: Vec<String>,
    environment_lines: Vec<String>,
    flow_lines: Vec<String>,
    fragment_rows: Vec<FragmentInfo>,
    viewed: Option<FragmentDetail>,
    editor: text_editor::Content,
    composer: text_editor::Content,
    critique: text_editor::Content,
    setup_hint: String,
    runner: String,
    notice: Option<String>,
    recents: Vec<PathBuf>,
    recents_file: Option<PathBuf>,
}

impl App {
    pub fn new(engine: Engine) -> Self {
        Self::start(engine, None)
    }

    pub fn with_recents(engine: Engine, file: PathBuf) -> Self {
        Self::start(engine, Some(file))
    }

    fn start(engine: Engine, recents_file: Option<PathBuf>) -> Self {
        let listed = recents_file.as_ref().and_then(|file| std::fs::read_to_string(file).ok());
        let recents = listed.unwrap_or_default().lines().map(PathBuf::from).collect();
        let runner = configured_runner(engine.repo());
        let mut app = Self {
            shot: 0,
            playing: false,
            reel: Vec::new(),
            reel_before: Vec::new(),
            details_open: false,
            discarding: false,
            expanded: false,
            frame: 0,
            transcript: None,
            engine,
            runs: Vec::new(),
            selected: None,
            log: Vec::new(),
            review: None,
            tour: Vec::new(),
            stop: 0,
            tab: Tab::New,
            next_seq: 0,
            prompt: String::new(),
            auto: false,
            pause: false,
            feedback: String::new(),
            note: String::new(),
            error: None,
            profile_lines: Vec::new(),
            environment_lines: Vec::new(),
            flow_lines: Vec::new(),
            fragment_rows: Vec::new(),
            viewed: None,
            editor: text_editor::Content::new(),
            composer: text_editor::Content::new(),
            critique: text_editor::Content::new(),
            setup_hint: String::new(),
            runner,
            notice: None,
            recents,
            recents_file,
        };
        app.arrive();
        app
    }

    fn arrive(&mut self) {
        self.selected = None;
        self.log.clear();
        self.next_seq = 0;
        self.viewed = None;
        self.tab = Tab::New;
        self.error = None;
        self.notice = None;
        if self.is_repository() {
            let repo = self.engine.repo().to_owned();
            self.recents.retain(|known| *known != repo);
            self.recents.insert(0, repo);
            self.recents.truncate(RECENTS);
            if let Some(file) = &self.recents_file {
                let listed: Vec<String> = self.recents.iter().map(|path| path.display().to_string()).collect();
                let _ = file.parent().map(std::fs::create_dir_all);
                let _ = std::fs::write(file, listed.join("\n"));
            }
        }
        self.refresh();
        if let Some(latest) = self.runs.first().map(|run| run.id.clone()) {
            self.tab = Tab::Runs;
            self.select(latest);
        }
    }

    pub fn is_repository(&self) -> bool {
        self.engine.is_repository()
    }

    pub fn recents(&self) -> Vec<&Path> {
        let here = self.engine.repo();
        self.recents.iter().map(PathBuf::as_path).filter(|path| *path != here).collect()
    }

    pub fn setup_hint(&self) -> &str {
        &self.setup_hint
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn composer(&self) -> &text_editor::Content {
        &self.composer
    }

    pub fn critique(&self) -> &text_editor::Content {
        &self.critique
    }

    pub fn editor(&self) -> &text_editor::Content {
        &self.editor
    }

    pub fn edited(&self) -> bool {
        let viewed = self.viewed.as_ref();
        viewed.is_some_and(|viewed| viewed.text.trim_end() != self.editor.text().trim_end())
    }

    pub fn can_reset(&self) -> bool {
        self.viewed.as_ref().is_some_and(|viewed| viewed.source == FragmentSource::Repo)
    }

    fn save_fragment(&mut self) {
        let Some(name) = self.viewed.as_ref().map(|viewed| viewed.name.clone()) else {
            return;
        };
        let text = self.editor.text();
        if self.dispatch(Command::SaveFragment { name: name.clone(), text }).is_some() {
            self.view_fragment(&name);
            self.notice = Some("Saved. Changes you start from now on use it.".into());
        }
    }

    fn view_fragment(&mut self, name: &str) {
        match self.engine.fragments().and_then(|fragments| fragments.get(name)) {
            Ok(fragment) => {
                self.editor = text_editor::Content::with_text(&fragment.text);
                self.viewed = Some(fragment);
                self.tab = Tab::Instructions;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub fn update(&mut self, message: Message) {
        self.apply(message);
        if typed(&self.composer) != self.prompt {
            self.composer = text_editor::Content::with_text(&self.prompt);
        }
        if typed(&self.critique) != self.feedback {
            self.critique = text_editor::Content::with_text(&self.feedback);
        }
    }

    fn apply(&mut self, message: Message) {
        match message {
            Message::PromptEdited(action) => {
                self.composer.perform(action);
                self.prompt = typed(&self.composer);
                self.error = None;
            }
            Message::FeedbackEdited(action) => {
                self.critique.perform(action);
                self.feedback = typed(&self.critique);
                self.error = None;
            }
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
                    self.tab = Tab::Runs;
                    self.select(run);
                }
            }
            Message::AutoToggled(auto) => self.auto = auto,
            Message::PauseToggled(pause) => self.pause = pause,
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
            Message::NoteChanged(note) => {
                self.note = note;
                self.error = None;
            }
            Message::NotePressed => {
                if let Some(run) = self.selected.clone() {
                    let text = self.note.clone();
                    let command = if self.can_cancel() {
                        Command::Steer { run, note: text }
                    } else {
                        Command::FollowUp { run, feedback: text }
                    };
                    if self.dispatch(command).is_some() {
                        self.note.clear();
                    }
                }
            }
            Message::ApprovePressed => {
                if let Some(run) = self.selected.clone() {
                    self.dispatch(Command::Approve { run });
                }
            }
            Message::DeclinePressed => {
                if let Some(run) = self.selected.clone() {
                    self.dispatch(Command::Decline { run });
                }
            }
            Message::DetailsToggled => self.details_open = !self.details_open,
            Message::ExpandToggled => self.expanded = !self.expanded && !self.shots().is_empty(),
            Message::Escaped => self.expanded = false,
            Message::CancelPressed => {
                if let Some(run) = self.selected.clone() {
                    self.dispatch(Command::CancelRun { run });
                }
            }
            Message::DiscardPressed => self.discarding = true,
            Message::DiscardDropped => self.discarding = false,
            Message::DiscardConfirmed => {
                if let Some(run) = self.selected.take() {
                    self.discarding = false;
                    self.dispatch(Command::DiscardRun { run });
                }
            }
            Message::RunSelected(run) => {
                self.tab = Tab::Runs;
                self.select(run);
            }
            Message::FragmentSelected(name) => {
                self.notice = None;
                self.view_fragment(&name);
            }
            Message::FragmentEdited(action) => {
                self.notice = None;
                self.editor.perform(action);
            }
            Message::FragmentSavePressed => self.save_fragment(),
            Message::FragmentResetPressed => {
                if let Some(name) = self.viewed.as_ref().map(|viewed| viewed.name.clone())
                    && self.dispatch(Command::ResetFragment { name: name.clone() }).is_some()
                {
                    self.view_fragment(&name);
                    self.notice = Some("Back to Ralph's own instructions.".into());
                }
            }
            Message::NewPressed => {
                self.tab = Tab::New;
                self.error = None;
            }
            Message::SetupHintChanged(hint) => self.setup_hint = hint,
            Message::SetupPressed => {
                let command = Command::SetUp {
                    hint: self.setup_hint.clone(),
                    auto: false,
                };
                if let Some(Outcome::RunStarted { run }) = self.dispatch(command) {
                    self.setup_hint.clear();
                    self.tab = Tab::Runs;
                    self.select(run);
                }
            }
            Message::RunnerSelected(label) => self.save_runner(&label),
            Message::OpenPressed | Message::RepositoryPicked(None) => {}
            Message::RepositoryPicked(Some(repo)) => {
                self.engine = Engine::open(repo);
                self.runner = configured_runner(self.engine.repo());
                self.arrive();
            }
            Message::TabSelected(tab) => {
                self.tab = tab;
                if tab == Tab::Instructions && self.viewed.is_none() {
                    let first = self.fragment_rows.first().map(|info| info.name.clone());
                    first.iter().for_each(|name| self.view_fragment(name));
                }
                self.error = None;
                self.notice = None;
            }
            Message::Opened(target) => self.error = open::that_detached(&target).err().map(|error| format!("{target}: {error}")),
            Message::StopSelected(stop) => self.stop = stop.min(self.tour.len().saturating_sub(1)),
            Message::StopStepped(forward) => {
                let last = self.tour.len().saturating_sub(1);
                self.stop = if forward {
                    (self.stop + 1).min(last)
                } else {
                    self.stop.saturating_sub(1)
                };
            }
            Message::ShotSelected(shot) => {
                self.reel.clear();
                self.reel_before.clear();
                self.playing = false;
                self.show(shot);
            }
            Message::ShotStepped(forward) => {
                self.reel.clear();
                self.reel_before.clear();
                self.playing = false;
                self.advance(forward);
            }
            Message::PlayToggled => {
                self.playing = !self.playing;
                let shot = self.shots().get(self.shot).cloned();
                let filmed = |path: Option<&PathBuf>| path.filter(|_| self.playing).map(|path| frames(path)).unwrap_or_default();
                self.reel_before = filmed(shot.as_ref().and_then(|shot| shot.before.as_ref()));
                self.reel = filmed(shot.as_ref().map(|shot| &shot.path));
                self.frame = 0;
                if self.playing && self.reel.is_empty() && self.shot + 1 >= self.shots().len() {
                    self.show(0);
                }
            }
            Message::Beat if !self.reel.is_empty() => {
                self.frame += 1;
                if self.frame >= self.reel.len() {
                    self.reel.clear();
                    self.reel_before.clear();
                    self.playing = false;
                }
            }
            Message::Beat => {
                self.advance(true);
                self.playing = self.playing && self.shot + 1 < self.shots().len();
            }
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

    pub fn tour(&self) -> &[(String, Vec<markdown::Item>)] {
        &self.tour
    }

    pub fn tour_stop(&self) -> usize {
        self.stop
    }

    pub fn stages(&self) -> Vec<(&'static str, Step)> {
        let Some(state) = self.selected_state() else {
            return Vec::new();
        };
        if state.setup.is_some() {
            let steps = present::steps(&SETUP_STEPS.map(String::from), state);
            return steps.into_iter().map(|(_, step)| (SETUP, step)).collect();
        }
        let steps = present::steps(&pipeline::names(), state);
        let overall = |stage: Stage| {
            let within = PHASES.iter().zip(&steps).filter(|(phase, _)| phase.stage == stage);
            let found: Vec<Step> = within.map(|(_, (_, step))| *step).collect();
            if found.contains(&Step::Failed) {
                Step::Failed
            } else if found.iter().all(|step| *step == Step::Done) {
                Step::Done
            } else if found.iter().all(|step| *step == Step::Pending) {
                Step::Pending
            } else {
                Step::Current
            }
        };
        Stage::ALL.map(|stage| (stage.title(), overall(stage))).to_vec()
    }

    pub fn step_name(&self) -> Option<&str> {
        self.selected_state().and_then(|state| state.phase.as_deref())
    }

    pub fn expanded(&self) -> bool {
        self.expanded && !self.shots().is_empty()
    }

    pub fn video(&self) -> Option<&PathBuf> {
        self.recorded()?.video.as_ref()
    }

    pub fn video_before(&self) -> Option<&PathBuf> {
        self.recorded()?.before.as_ref()?.video.as_ref()
    }

    fn recorded(&self) -> Option<&Demo> {
        let flow = self.shots().get(self.shot).map(|shot| shot.flow.clone())?;
        self.recordings().iter().find(|demo| demo.flow == flow)
    }

    pub fn fixing(&self) -> bool {
        let proposal = self.selected_state().and_then(|state| state.proposal.as_ref());
        proposal.is_some_and(|proposal| proposal.kind == Kind::Fix)
    }

    pub fn details_open(&self) -> bool {
        self.details_open
    }

    pub fn sections(&self) -> Vec<Section> {
        let reviewing = matches!(self.waiting(), Some(Waiting::Approval { artifact, .. }) if artifact == "differences" || artifact == TOUR);
        let mut sections = self.selected_state().map(present::sections).unwrap_or_default();
        sections.retain(|section| !(reviewing && section.title == "Differences"));
        sections
    }

    pub fn selected_state(&self) -> Option<&RunState> {
        self.selected_run().map(|run| &run.state)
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

    pub fn note(&self) -> &str {
        &self.note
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

    pub fn runner_label(&self) -> &str {
        match self.runner.as_str() {
            "pi" => "Pi",
            "mock" => "Mock",
            "claude" => "Claude Code",
            custom => custom,
        }
    }

    pub fn environment_lines(&self) -> &[String] {
        &self.environment_lines
    }

    pub fn flow_lines(&self) -> &[String] {
        &self.flow_lines
    }

    pub fn fragment_rows(&self) -> &[FragmentInfo] {
        &self.fragment_rows
    }

    pub fn viewed_fragment(&self) -> Option<&FragmentDetail> {
        self.viewed.as_ref()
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

    pub fn gallery(&self) -> Vec<PathBuf> {
        self.shots().into_iter().map(|shot| shot.path).collect()
    }

    pub fn shots(&self) -> Vec<Shot> {
        let numbered = |demo: &Demo| -> Vec<Shot> {
            let earlier = demo.before.as_ref().map(|before| before.screenshots.as_slice()).unwrap_or_default();
            let shot = |(index, path): (usize, &PathBuf)| Shot {
                path: path.clone(),
                flow: demo.flow.clone(),
                caption: format!("{}, {} of {}", demo.flow, index + 1, demo.screenshots.len()),
                transcript: demo.transcript.clone(),
                before: earlier.get(index).or(earlier.last()).cloned(),
            };
            demo.screenshots.iter().enumerate().map(shot).collect()
        };
        self.recordings().iter().flat_map(numbered).collect()
    }

    fn proposing(&self) -> bool {
        matches!(self.waiting(), Some(Waiting::Approval { artifact, .. }) if artifact == PROPOSAL)
    }

    fn recordings(&self) -> &[Demo] {
        let Some(state) = self.selected_state() else { return &[] };
        match state.proposal.as_ref().filter(|_| self.proposing()) {
            Some(proposal) => &proposal.demos,
            None => &state.demos,
        }
    }

    pub fn shot(&self) -> usize {
        self.shot
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn frame(&self) -> Option<&PathBuf> {
        self.reel.get(self.frame)
    }

    pub fn frame_before(&self) -> Option<&PathBuf> {
        let along = self.frame * self.reel_before.len() / self.reel.len().max(1);
        self.reel_before.get(along).or(self.reel_before.last())
    }

    pub fn transcript(&self) -> Option<&str> {
        self.transcript.as_ref().map(|(_, text)| text.as_str())
    }

    fn advance(&mut self, forward: bool) {
        let last = self.shots().len().saturating_sub(1);
        self.show(if forward {
            (self.shot + 1).min(last)
        } else {
            self.shot.saturating_sub(1)
        });
    }

    fn show(&mut self, shot: usize) {
        self.shot = shot;
        self.read_transcript();
    }

    fn read_transcript(&mut self) {
        let shots = self.shots();
        self.shot = self.shot.min(shots.len().saturating_sub(1));
        let wanted = match shots.get(self.shot) {
            Some(shot) => shot.transcript.clone(),
            None => self.recordings().iter().find_map(|demo| demo.transcript.clone()),
        };
        if wanted.as_ref() != self.transcript.as_ref().map(|(path, _)| path) {
            self.transcript = wanted.and_then(|path| std::fs::read_to_string(&path).ok().map(|text| (path, text)));
        }
    }

    pub fn selected_status(&self) -> Option<&'static str> {
        self.selected_run().map(|run| run.state.status.label())
    }

    pub fn can_cancel(&self) -> bool {
        self.selected_run().is_some_and(|run| !run.state.status.is_terminal())
    }

    pub fn can_discard(&self) -> bool {
        self.selected_run().is_some_and(|run| run.state.status.is_terminal())
    }

    pub fn discarding(&self) -> bool {
        self.discarding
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
        self.shot = 0;
        self.playing = false;
        self.expanded = false;
        self.details_open = false;
        self.discarding = false;
        self.log.clear();
        self.next_seq = 0;
        self.refresh();
    }

    fn save_runner(&mut self, label: &str) {
        let runner = match label {
            "Claude Code" => "claude",
            "Pi" => "pi",
            "Mock" => "mock",
            custom => custom,
        };
        let path = config_path(self.engine.repo());
        let current = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => {
                self.error = Some(format!("{}: {error}", path.display()));
                return;
            }
        };
        let mut config = if current.trim().is_empty() {
            toml::Value::Table(toml::map::Map::new())
        } else {
            match toml::from_str::<toml::Value>(&current) {
                Ok(config) => config,
                Err(error) => {
                    self.error = Some(format!("{}: {error}", path.display()));
                    return;
                }
            }
        };
        let Some(table) = config.as_table_mut() else {
            self.error = Some(format!("{}: expected a TOML table", path.display()));
            return;
        };
        table.insert("runner".into(), toml::Value::String(runner.into()));
        let serialized = match toml::to_string_pretty(&config) {
            Ok(text) => text,
            Err(error) => {
                self.error = Some(format!("{}: {error}", path.display()));
                return;
            }
        };
        let Some(parent) = path.parent() else { return };
        if let Err(error) = std::fs::create_dir_all(parent).and_then(|()| std::fs::write(&path, serialized)) {
            self.error = Some(format!("{}: {error}", path.display()));
            return;
        }
        self.runner = runner.into();
        self.error = None;
        self.notice = Some(format!("Saved. New changes will use {}.", self.runner_label()));
    }

    fn refresh(&mut self) {
        self.profile_lines = match self.engine.profile() {
            Ok(profile) => profile.describe(),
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
            self.fragment_rows = fragments.list();
        }
        match self.engine.runs() {
            Ok(runs) => self.runs = runs,
            Err(error) => self.error = Some(error.to_string()),
        }
        let (content, touring) = match self.waiting() {
            Some(Waiting::Approval { content, artifact, .. }) => (Some(content.clone()), artifact == TOUR),
            _ => (None, false),
        };
        if content.as_ref() != self.review.as_ref().map(|(source, _)| source) {
            self.stop = 0;
            self.tour = content.as_deref().filter(|_| touring).map(stops).unwrap_or_default();
            self.review = content.map(|content| {
                let items = markdown::parse(&content).collect();
                (content, items)
            });
        }
        self.read_transcript();
        let Some(run) = self.selected.clone() else { return };
        let worktree = self.selected_state().and_then(|state| state.worktree.clone());
        let places: Vec<String> = worktree
            .into_iter()
            .chain([self.engine.repo().to_owned()])
            .map(|path| path.display().to_string())
            .collect();
        if let Ok(records) = self.engine.events(&run, self.next_seq) {
            for record in records {
                self.next_seq = record.seq + 1;
                let entry = Entry::of(&record.event).map(|mut entry| {
                    for place in &places {
                        entry.text = entry.text.replace(&format!("{place}/"), "").replace(place.as_str(), ".");
                    }
                    entry
                });
                self.log.extend(entry);
            }
        }
    }
}

fn configured_runner(repo: &Path) -> String {
    RepoConfig::load(repo)
        .ok()
        .and_then(|config| config.runner)
        .unwrap_or_else(|| DEFAULT_RUNNER.into())
}

fn stops(content: &str) -> Vec<(String, Vec<markdown::Item>)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    for line in content.lines() {
        match (line.strip_prefix(STOP), sections.last_mut()) {
            (Some(heading), _) => sections.push((heading.to_owned(), String::new())),
            (None, Some((_, body))) => {
                body.push_str(line);
                body.push('\n');
            }
            (None, None) => {}
        }
    }
    sections
        .into_iter()
        .map(|(heading, body)| (heading, markdown::parse(&body).collect()))
        .collect()
}

fn typed(content: &text_editor::Content) -> String {
    content.text().trim_end_matches('\n').to_owned()
}

fn frames(shot: &Path) -> Vec<PathBuf> {
    let recorded = shot.parent().map(|demo| demo.join(FRAMES));
    let mut frames: Vec<PathBuf> = recorded
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    frames.sort();
    frames
}
