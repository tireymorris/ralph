use std::path::{Path, PathBuf};

use iced::widget::{markdown, text_editor};
use ralph_core::command::{Command, Outcome};
use ralph_core::engine::Engine;
use ralph_core::fragments::{FragmentDetail, FragmentInfo, FragmentSource};
use ralph_core::id::RunId;
use ralph_core::pipeline::{Pipeline, RawPhase};
use ralph_core::present;
pub use ralph_core::present::{Entry, Section, Step, Tone};
use ralph_core::state::{Demo, RunState, RunSummary, Waiting};

const RECENTS: usize = 8;
const SETUP_STEPS: [&str; 1] = ["setup"];
const SINGLE_KINDS: [&str; 8] = ["ask", "prototype", "plan", "slices", "review", "verify", "demo", "publish"];
const PROTOTYPE: &str = "prototype";
const STAGES: [&str; 4] = ["Proposal", "Plan", "Build", "Result"];
const TOUR: &str = "tour";
const FRAMES: &str = "frames";
const STOP: &str = "## ";
const NEW_STEP: &str = "new-step";
const NEW_CHECK: &str = "check";
const STARTER: &str = "\
You are working on a change inside a git worktree created for this task. Work only in the current directory.

{% include \"task\" %}
{% include \"repo-context\" %}

Say here what this step should do.

{% include \"conventions\" %}

{% include \"commit-rules\" %}
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    New,
    Runs,
    Repository,
    Steps,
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
    StepSelected(usize),
    StepRenamed(String),
    StepApproveToggled(bool),
    StepPerSliceToggled(bool),
    StepCommandsChanged(String),
    StepTriesChanged(String),
    StepMoved(bool),
    StepRemoved,
    StepAdded(&'static str),
    StepsResetPressed,
    DeclinePressed,
    DetailsToggled,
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
    pub caption: String,
    pub transcript: Option<PathBuf>,
}

pub struct App {
    steps: Vec<RawPhase>,
    saved_steps: Vec<RawPhase>,
    step: Option<usize>,
    shot: usize,
    playing: bool,
    reel: Vec<PathBuf>,
    details_open: bool,
    frame: usize,
    transcript: Option<(PathBuf, String)>,
    engine: Engine,
    runs: Vec<RunSummary>,
    selected: Option<RunId>,
    log: Vec<Entry>,
    review: Option<(String, Vec<markdown::Item>)>,
    tour: Vec<(String, Vec<markdown::Item>)>,
    stop: usize,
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
    composer: text_editor::Content,
    critique: text_editor::Content,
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
            steps: Vec::new(),
            saved_steps: Vec::new(),
            step: None,
            shot: 0,
            playing: false,
            reel: Vec::new(),
            details_open: false,
            frame: 0,
            transcript: None,
            engine,
            runs: Vec::new(),
            selected: None,
            log: Vec::new(),
            review: None,
            tour: Vec::new(),
            stop: 0,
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
            composer: text_editor::Content::new(),
            critique: text_editor::Content::new(),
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
        self.step = None;
        self.steps.clear();
        self.saved_steps.clear();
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

    pub fn step_rows(&self) -> &[RawPhase] {
        &self.steps
    }

    pub fn step(&self) -> Option<&RawPhase> {
        self.step.and_then(|index| self.steps.get(index))
    }

    pub fn step_index(&self) -> Option<usize> {
        self.step
    }

    pub fn steps_changed(&self) -> bool {
        self.steps != self.saved_steps
    }

    pub fn customised(&self) -> bool {
        let standard: Vec<RawPhase> = Pipeline::standard().phases.iter().map(|phase| phase.to_raw()).collect();
        self.saved_steps != standard
    }

    pub fn addable(&self) -> Vec<&'static str> {
        let missing = SINGLE_KINDS
            .into_iter()
            .filter(|kind| self.steps.iter().all(|step| step.kind != *kind));
        ["agent", "gate"].into_iter().chain(missing).collect()
    }

    fn known(&self, fragment: &str) -> bool {
        self.fragment_rows.iter().any(|info| info.name == fragment)
    }

    fn select_step(&mut self, index: usize) {
        let Some(step) = self.steps.get(index).cloned() else { return };
        self.step = Some(index);
        self.tab = Tab::Steps;
        self.notice = None;
        match step.prompt {
            Some(prompt) if self.known(&prompt) => self.view_fragment(&prompt),
            Some(prompt) => {
                self.editor = text_editor::Content::with_text(STARTER);
                self.viewed = Some(FragmentDetail {
                    title: prompt.clone(),
                    name: prompt,
                    source: FragmentSource::Builtin,
                    text: String::new(),
                });
            }
            None => self.viewed = None,
        }
    }

    fn edit_step(&mut self, change: impl FnOnce(&mut RawPhase)) {
        if let Some(step) = self.step.and_then(|index| self.steps.get_mut(index)) {
            change(step);
            self.notice = None;
        }
    }

    fn rename_step(&mut self, name: &str) {
        let name: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' })
            .collect();
        let Some(old) = self.step().map(|step| step.name.clone()) else {
            return;
        };
        let follows = self.step().is_some_and(|step| step.prompt.as_ref() == Some(&old)) && !self.known(&old);
        self.edit_step(|step| {
            step.name = name.clone();
            if follows {
                step.prompt = Some(name.clone());
            }
        });
        if let Some(viewed) = self.viewed.as_mut().filter(|_| follows) {
            viewed.name = name.clone();
            viewed.title = name;
        }
    }

    fn add_step(&mut self, kind: &'static str) {
        let unused = |base: &str| {
            let taken = |name: &str| self.steps.iter().any(|step| step.name == name);
            let numbered = (2..).map(|n| format!("{base}-{n}"));
            std::iter::once(base.to_owned())
                .chain(numbered)
                .find(|name| !taken(name))
                .unwrap_or_default()
        };
        let beside = self.step().and_then(|step| step.per_slice);
        let step = match kind {
            "agent" => {
                let name = unused(NEW_STEP);
                RawPhase {
                    prompt: Some(name.clone()),
                    name,
                    kind: kind.to_owned(),
                    per_slice: beside,
                    ..RawPhase::default()
                }
            }
            "gate" => RawPhase {
                name: unused(NEW_CHECK),
                kind: kind.to_owned(),
                commands: Some(vec!["test".to_owned()]),
                skip_missing: Some(true),
                fix: Some("fix".to_owned()),
                per_slice: beside,
                ..RawPhase::default()
            },
            _ => {
                let standard = Pipeline::standard();
                let Some(phase) = standard.phases.iter().find(|phase| phase.kind.label() == kind) else {
                    return;
                };
                let mut step = phase.to_raw();
                step.name = unused(&step.name);
                step
            }
        };
        let at = self.step.map_or(self.steps.len(), |index| (index + 1).min(self.steps.len()));
        self.steps.insert(at, step);
        self.select_step(at);
    }

    fn save_steps(&mut self) {
        if self.edited()
            && let Some(name) = self.viewed.as_ref().map(|viewed| viewed.name.clone())
        {
            let text = self.editor.text();
            if self.dispatch(Command::SaveFragment { name: name.clone(), text }).is_none() {
                return;
            }
            self.view_fragment(&name);
        }
        if self.steps_changed() {
            let steps = self.steps.clone();
            if self.dispatch(Command::SavePipeline { steps: steps.clone() }).is_none() {
                return;
            }
            self.saved_steps = steps;
        }
        self.notice = Some("Saved for this repository. Later changes use it.".into());
    }

    fn view_fragment(&mut self, name: &str) {
        match self.engine.fragments().and_then(|fragments| fragments.get(name)) {
            Ok(fragment) => {
                self.editor = text_editor::Content::with_text(&fragment.text);
                self.viewed = Some(fragment);
                self.tab = Tab::Steps;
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
            Message::DeclinePressed => {
                if let Some(run) = self.selected.clone() {
                    self.dispatch(Command::Decline { run });
                }
            }
            Message::DetailsToggled => self.details_open = !self.details_open,
            Message::CancelPressed => {
                if let Some(run) = self.selected.clone() {
                    self.dispatch(Command::CancelRun { run });
                }
            }
            Message::RunSelected(run) => {
                self.tab = Tab::Runs;
                self.select(run);
            }
            Message::FragmentSelected(name) => {
                self.step = None;
                self.view_fragment(&name);
            }
            Message::StepSelected(index) => self.select_step(index),
            Message::StepRenamed(name) => self.rename_step(&name),
            Message::StepApproveToggled(approve) => self.edit_step(|step| step.approve = Some(approve)),
            Message::StepPerSliceToggled(each) => self.edit_step(|step| step.per_slice = each.then_some(true)),
            Message::StepCommandsChanged(commands) => self.edit_step(|step| {
                step.commands = Some(commands.split(',').map(|command| command.trim_start().to_owned()).collect());
            }),
            Message::StepTriesChanged(tries) => {
                let tries = tries.trim().parse::<u32>().ok();
                self.edit_step(|step| {
                    if step.kind == "review" {
                        step.rounds = tries;
                    } else {
                        step.attempts = tries;
                    }
                });
            }
            Message::StepMoved(up) => {
                if let Some(index) = self.step {
                    let other = if up { index.checked_sub(1) } else { Some(index + 1) };
                    if let Some(other) = other.filter(|other| *other < self.steps.len()) {
                        self.steps.swap(index, other);
                        self.step = Some(other);
                        self.notice = None;
                    }
                }
            }
            Message::StepRemoved => {
                if let Some(index) = self.step.take().filter(|index| *index < self.steps.len()) {
                    self.steps.remove(index);
                    self.viewed = None;
                    self.notice = None;
                }
            }
            Message::StepAdded(kind) => self.add_step(kind),
            Message::StepsResetPressed => {
                if self.dispatch(Command::ResetPipeline).is_some() {
                    self.steps = self.saved_steps.clone();
                    self.step = None;
                    self.viewed = None;
                    self.notice = Some("Back to the standard steps.".into());
                }
            }
            Message::FragmentEdited(action) => {
                self.notice = None;
                self.editor.perform(action);
            }
            Message::FragmentSavePressed => self.save_steps(),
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
                self.playing = false;
                self.show(shot);
            }
            Message::ShotStepped(forward) => {
                self.reel.clear();
                self.playing = false;
                self.advance(forward);
            }
            Message::PlayToggled => {
                self.playing = !self.playing;
                self.reel = if self.playing { self.frames() } else { Vec::new() };
                self.frame = 0;
                if self.playing && self.reel.is_empty() && self.shot + 1 >= self.shots().len() {
                    self.show(0);
                }
            }
            Message::Beat if !self.reel.is_empty() => {
                self.frame += 1;
                if self.frame >= self.reel.len() {
                    self.reel.clear();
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

    pub fn steps(&self) -> Vec<(String, Step)> {
        let setup: Vec<String> = SETUP_STEPS.map(String::from).to_vec();
        self.selected_state()
            .map(|state| present::steps(if state.setup.is_some() { &setup } else { &self.phases }, state))
            .unwrap_or_default()
    }

    pub fn stages(&self) -> Vec<(&'static str, Step)> {
        let steps = self.steps();
        let mut built = false;
        let mut stages: Vec<(&'static str, Vec<Step>)> = Vec::new();
        for (name, step) in steps {
            let known = self.saved_steps.iter().find(|saved| saved.name == name);
            let per_slice = known.is_some_and(|saved| saved.per_slice == Some(true));
            built = built || per_slice;
            let stage = match known.map(|saved| saved.kind.as_str()) {
                None => "Set up",
                Some(_) if per_slice => STAGES[2],
                Some("ask" | "prototype") => STAGES[0],
                Some("verify" | "demo" | "publish") => STAGES[3],
                Some(_) if built => STAGES[3],
                Some(_) => STAGES[1],
            };
            match stages.last_mut().filter(|(last, _)| *last == stage) {
                Some((_, steps)) => steps.push(step),
                None => stages.push((stage, vec![step])),
            }
        }
        let overall = |steps: &[Step]| {
            if steps.contains(&Step::Failed) {
                Step::Failed
            } else if steps.iter().all(|step| *step == Step::Done) {
                Step::Done
            } else if steps.iter().all(|step| *step == Step::Pending) {
                Step::Pending
            } else {
                Step::Current
            }
        };
        stages.into_iter().map(|(stage, steps)| (stage, overall(&steps))).collect()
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
        let recorded = self.recordings();
        if recorded.is_empty() && self.proposing() {
            return numbered("Proposal", self.prototype_screenshots(), None);
        }
        recorded
            .iter()
            .flat_map(|demo| numbered(&demo.flow, &demo.screenshots, demo.transcript.as_ref()))
            .collect()
    }

    fn proposing(&self) -> bool {
        matches!(self.waiting(), Some(Waiting::Approval { artifact, .. }) if artifact == PROTOTYPE)
    }

    fn recordings(&self) -> &[Demo] {
        let Some(state) = self.selected_state() else { return &[] };
        match state.prototype.as_ref().filter(|_| self.proposing()) {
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

    fn frames(&self) -> Vec<PathBuf> {
        let shots = self.shots();
        let recorded = shots
            .get(self.shot)
            .and_then(|shot| shot.path.parent())
            .map(|demo| demo.join(FRAMES));
        let mut frames: Vec<PathBuf> = recorded
            .and_then(|dir| std::fs::read_dir(dir).ok())
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        frames.sort();
        frames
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
        if let Ok(steps) = self.engine.steps() {
            if !self.steps_changed() {
                self.steps = steps.clone();
            }
            self.saved_steps = steps;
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
