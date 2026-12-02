use std::path::{Path, PathBuf};

use iced::widget::{markdown, text_editor};
use ralph_core::command::{Command, Outcome};
use ralph_core::engine::Engine;
use ralph_core::fragments::{FragmentDetail, FragmentInfo, FragmentSource};
use ralph_core::id::RunId;
use ralph_core::present;
pub use ralph_core::present::{Entry, Section, Step, Tone};
use ralph_core::state::{RunState, RunSummary, Waiting};

const RECENTS: usize = 8;
const SETUP_STEPS: [&str; 1] = ["setup"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    New,
    Runs,
    Repository,
    Agents,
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
    NewPressed,
    SetupHintChanged(String),
    SetupPressed,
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
    pub caption: String,
    pub transcript: Option<PathBuf>,
}

pub struct App {
    shot: usize,
    playing: bool,
    transcript: Option<(PathBuf, String)>,
    engine: Engine,
    runs: Vec<RunSummary>,
    selected: Option<RunId>,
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
    note: String,
    error: Option<String>,
    profile_lines: Vec<String>,
    pipeline_lines: Vec<String>,
    environment_lines: Vec<String>,
    flow_lines: Vec<String>,
    fragment_rows: Vec<FragmentInfo>,
    viewed: Option<FragmentDetail>,
    editor: text_editor::Content,
    setup_hint: String,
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
        let mut app = Self {
            shot: 0,
            playing: false,
            transcript: None,
            engine,
            runs: Vec::new(),
            selected: None,
            log: Vec::new(),
            review: None,
            phases: Vec::new(),
            tab: Tab::New,
            next_seq: 0,
            prompt: String::new(),
            auto: false,
            pause: false,
            answers: Vec::new(),
            feedback: String::new(),
            note: String::new(),
            error: None,
            profile_lines: Vec::new(),
            pipeline_lines: Vec::new(),
            environment_lines: Vec::new(),
            flow_lines: Vec::new(),
            fragment_rows: Vec::new(),
            viewed: None,
            editor: text_editor::Content::new(),
            setup_hint: String::new(),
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

    fn view_fragment(&mut self, name: &str) {
        match self.engine.fragments().and_then(|fragments| fragments.get(name)) {
            Ok(fragment) => {
                self.editor = text_editor::Content::with_text(&fragment.text);
                self.viewed = Some(fragment);
                self.tab = Tab::Agents;
            }
            Err(error) => self.error = Some(error.to_string()),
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
                    self.tab = Tab::Runs;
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
            Message::CancelPressed => {
                if let Some(run) = self.selected.clone() {
                    self.dispatch(Command::CancelRun { run });
                }
            }
            Message::RunSelected(run) => {
                self.tab = Tab::Runs;
                self.select(run);
            }
            Message::FragmentSelected(name) => self.view_fragment(&name),
            Message::FragmentEdited(action) => {
                self.notice = None;
                self.editor.perform(action);
            }
            Message::FragmentSavePressed => {
                if let Some(name) = self.viewed.as_ref().map(|viewed| viewed.name.clone()) {
                    let text = self.editor.text();
                    if self.dispatch(Command::SaveFragment { name: name.clone(), text }).is_some() {
                        self.view_fragment(&name);
                        self.notice = Some("Saved for this repository. Later runs use it.".into());
                    }
                }
            }
            Message::FragmentResetPressed => {
                if let Some(name) = self.viewed.as_ref().map(|viewed| viewed.name.clone())
                    && self.dispatch(Command::ResetFragment { name: name.clone() }).is_some()
                {
                    self.view_fragment(&name);
                    self.notice = Some("Back to the built-in instructions.".into());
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
            Message::OpenPressed | Message::RepositoryPicked(None) => {}
            Message::RepositoryPicked(Some(repo)) => {
                self.engine = Engine::open(repo);
                self.arrive();
            }
            Message::TabSelected(tab) => {
                self.tab = tab;
                self.error = None;
                self.notice = None;
            }
            Message::Opened(target) => self.error = open::that_detached(&target).err().map(|error| format!("{target}: {error}")),
            Message::ShotSelected(shot) => {
                self.playing = false;
                self.show(shot);
            }
            Message::ShotStepped(forward) => {
                self.playing = false;
                self.step(forward);
            }
            Message::PlayToggled => {
                self.playing = !self.playing;
                if self.playing && self.shot + 1 >= self.shots().len() {
                    self.show(0);
                }
            }
            Message::Beat => {
                self.step(true);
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

    pub fn steps(&self) -> Vec<(String, Step)> {
        let setup: Vec<String> = SETUP_STEPS.map(String::from).to_vec();
        self.selected_state()
            .map(|state| present::steps(if state.setup.is_some() { &setup } else { &self.phases }, state))
            .unwrap_or_default()
    }

    pub fn sections(&self) -> Vec<Section> {
        self.selected_state().map(present::sections).unwrap_or_default()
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

    pub fn answers(&self) -> &[String] {
        &self.answers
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

    pub fn pipeline_lines(&self) -> &[String] {
        &self.pipeline_lines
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
        let numbered = |title: &str, paths: &[PathBuf], transcript: Option<&PathBuf>| -> Vec<Shot> {
            let shot = |(index, path): (usize, &PathBuf)| Shot {
                path: path.clone(),
                caption: format!("{title}, {} of {}", index + 1, paths.len()),
                transcript: transcript.cloned(),
            };
            paths.iter().enumerate().map(shot).collect()
        };
        if matches!(self.waiting(), Some(Waiting::Approval { artifact, .. }) if artifact == "prototype") {
            return numbered("Prototype", self.prototype_screenshots(), None);
        }
        let demos = self.selected_run().map(|run| run.state.demos.as_slice()).unwrap_or_default();
        demos
            .iter()
            .flat_map(|demo| numbered(&demo.flow, &demo.screenshots, demo.transcript.as_ref()))
            .collect()
    }

    pub fn shot(&self) -> usize {
        self.shot
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn transcript(&self) -> Option<&str> {
        self.transcript.as_ref().map(|(_, text)| text.as_str())
    }

    fn step(&mut self, forward: bool) {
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
        let demos = self.selected_run().map(|run| run.state.demos.as_slice()).unwrap_or_default();
        let wanted = match shots.get(self.shot) {
            Some(shot) => shot.transcript.clone(),
            None => demos.iter().find_map(|demo| demo.transcript.clone()),
        };
        if wanted.as_ref() != self.transcript.as_ref().map(|(path, _)| path) {
            self.transcript = wanted.and_then(|path| std::fs::read_to_string(&path).ok().map(|text| (path, text)));
        }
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
        self.shot = 0;
        self.playing = false;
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
            self.fragment_rows = fragments.list();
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
