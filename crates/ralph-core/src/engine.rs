use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::command::{Command, Outcome};
use crate::config::{self, EnvConfig, RepoConfig};
use crate::error::{Error, Result};
use crate::event::{Control, Event, Record};
use crate::flow::{self, Flow};
use crate::fragments::{self, Fragments};
use crate::git;
use crate::id::RunId;
use crate::pipeline::{Phase, Pipeline, RawPhase};
use crate::profile::Profile;
use crate::runner::Runner;
use crate::state::{RunState, RunSummary, Status, Waiting};
use crate::store::RunStore;
use crate::worker;
use crate::workspace::{CONFIG_DIR_ENV, Workspace};

const POLL: Duration = Duration::from_millis(20);
pub const SETUP_PROMPT: &str = "Set up this repository";
const ABANDONED: &str = "Ralph stopped unexpectedly while working on this. Follow up to pick it back up.";
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

pub trait Spawner: Send + Sync {
    fn spawn(&self, workspace: &Workspace, run: &RunId) -> std::result::Result<(), String>;
}

pub struct ProcessSpawner;

impl Spawner for ProcessSpawner {
    fn spawn(&self, workspace: &Workspace, run: &RunId) -> std::result::Result<(), String> {
        let exe = std::env::current_exe().map_err(|err| err.to_string())?;
        let mut command = std::process::Command::new(exe);
        command.arg(worker::WORKER_ARG).arg(&workspace.repo).arg(run.as_str());
        if let Some(user_dir) = &workspace.user_dir {
            command.env(CONFIG_DIR_ENV, user_dir);
        }
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command.spawn().map(drop).map_err(|err| err.to_string())
    }
}

pub struct ThreadSpawner {
    runner: Arc<dyn Runner>,
}

impl ThreadSpawner {
    pub fn new(runner: Arc<dyn Runner>) -> Self {
        Self { runner }
    }
}

impl Spawner for ThreadSpawner {
    fn spawn(&self, workspace: &Workspace, run: &RunId) -> std::result::Result<(), String> {
        let (workspace, run, runner) = (workspace.clone(), run.clone(), Arc::clone(&self.runner));
        std::thread::spawn(move || {
            let _ = worker::run(&workspace, &run, runner.as_ref());
        });
        Ok(())
    }
}

pub struct Engine {
    workspace: Workspace,
    store: RunStore,
    spawner: Box<dyn Spawner>,
}

impl Engine {
    pub fn open(repo: impl Into<PathBuf>) -> Self {
        Self::new(Workspace::from_env(repo), Box::new(ProcessSpawner))
    }

    pub fn with_spawner(repo: impl Into<PathBuf>, spawner: Box<dyn Spawner>) -> Self {
        Self::new(Workspace::new(repo), spawner)
    }

    fn new(workspace: Workspace, spawner: Box<dyn Spawner>) -> Self {
        Self {
            store: RunStore::for_repo(&workspace.repo),
            workspace,
            spawner,
        }
    }

    pub fn user_dir(mut self, user_dir: impl Into<PathBuf>) -> Self {
        self.workspace.user_dir = Some(user_dir.into());
        self
    }

    pub fn repo(&self) -> &Path {
        &self.workspace.repo
    }

    pub fn is_repository(&self) -> bool {
        git::is_repository(&self.workspace.repo)
    }

    pub fn dispatch(&self, command: Command) -> Result<Outcome> {
        match command {
            Command::StartRun { prompt, auto, pause } => self.start_run(prompt.trim(), auto, pause),
            Command::CancelRun { run } => self.cancel_run(run),
            Command::AnswerQuestions { run, answers } => {
                let state = self.store.state(&run)?;
                match &state.waiting {
                    Some(Waiting::Answers { questions, .. }) if questions.len() == answers.len() => {}
                    Some(Waiting::Answers { questions, .. }) => {
                        return Err(Error::AnswerCount {
                            expected: questions.len(),
                            given: answers.len(),
                        });
                    }
                    _ => return Err(Error::NotWaiting { run, what: "answers" }),
                }
                self.reply(&run, &state, Control::Answer { answers })?;
                Ok(Outcome::Answered { run })
            }
            Command::Approve { run } => {
                self.reply_to_approval(&run, Control::Approve)?;
                Ok(Outcome::Approved { run })
            }
            Command::Decline { run } => {
                self.reply_to_approval(&run, Control::Skip)?;
                Ok(Outcome::Declined { run })
            }
            Command::Revise { run, feedback } => {
                let feedback = feedback.trim().to_owned();
                if feedback.is_empty() {
                    return Err(Error::EmptyFeedback);
                }
                self.reply_to_approval(&run, Control::Revise { feedback })?;
                Ok(Outcome::RevisionRequested { run })
            }
            Command::SetUp { hint, auto } => self.set_up(hint.trim(), auto),
            Command::SaveFragment { name, text } => {
                fragments::save(&self.workspace.repo, &name, &text)?;
                Ok(Outcome::FragmentSaved { name })
            }
            Command::ResetFragment { name } => {
                fragments::reset(&self.workspace.repo, &name)?;
                Ok(Outcome::FragmentReset { name })
            }
            Command::SavePipeline { steps } => self.save_pipeline(&steps),
            Command::ResetPipeline => self.save_pipeline(&[]),
            Command::Steer { run, note } => self.steer(run, note.trim()),
            Command::FollowUp { run, feedback } => self.follow_up(run, feedback.trim()),
        }
    }

    pub fn steps(&self) -> Result<Vec<RawPhase>> {
        Ok(self.pipeline()?.phases.iter().map(Phase::to_raw).collect())
    }

    fn save_pipeline(&self, steps: &[RawPhase]) -> Result<Outcome> {
        let repo = &self.workspace.repo;
        let path = config::config_path(repo);
        let setup = self.workspace.setup()?;
        if !steps.is_empty() {
            Pipeline::resolve(steps, &setup.profile, &self.fragments()?, &path)?;
        }
        let existing = std::fs::read_to_string(&path).unwrap_or_default();
        let invalid = |message: String| Error::Config {
            path: path.clone(),
            message,
        };
        let merged = config::with_pipeline(&existing, steps).map_err(|error| invalid(error.to_string()))?;
        toml::from_str::<RepoConfig>(&merged).map_err(|error| invalid(error.to_string()))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(Error::io(dir))?;
        }
        std::fs::write(&path, merged).map_err(Error::io(&path))?;
        Ok(Outcome::PipelineSaved)
    }

    pub fn profile(&self) -> Result<Profile> {
        Ok(self.workspace.setup()?.profile)
    }

    pub fn fragments(&self) -> Result<Fragments> {
        Ok(self.workspace.setup()?.fragments)
    }

    pub fn pipeline(&self) -> Result<Pipeline> {
        Ok(self.workspace.setup()?.pipeline)
    }

    pub fn flows(&self) -> Result<Vec<Flow>> {
        flow::load_all(&self.workspace.repo)
    }

    pub fn environment(&self) -> Result<Option<EnvConfig>> {
        Ok(RepoConfig::load(&self.workspace.repo)?.env)
    }

    pub fn runs(&self) -> Result<Vec<RunSummary>> {
        let mut runs = self.store.list()?;
        for run in &mut runs {
            if run.state.status.is_terminal() || !self.store.abandoned(&run.id) {
                continue;
            }
            if !self.store.state(&run.id)?.status.is_terminal() {
                self.store.append(
                    &run.id,
                    Event::RunFailed {
                        error: ABANDONED.to_owned(),
                    },
                )?;
            }
            self.store.release(&run.id);
            run.state = self.store.state(&run.id)?;
        }
        Ok(runs)
    }

    pub fn run(&self, run: &RunId) -> Result<RunSummary> {
        Ok(RunSummary {
            id: run.clone(),
            state: self.store.state(run)?,
        })
    }

    pub fn events(&self, run: &RunId, from_seq: u64) -> Result<Vec<Record>> {
        self.store.events(run, from_seq)
    }

    pub fn wait_until_finished(&self, run: &RunId, timeout: Duration) -> Result<RunState> {
        self.wait_until(run, timeout, |state| state.status.is_terminal())
    }

    pub fn wait_until_settled(&self, run: &RunId, timeout: Duration) -> Result<RunState> {
        self.wait_until(run, timeout, |state| state.status.is_terminal() || state.status == Status::Waiting)
    }

    fn wait_until(&self, run: &RunId, timeout: Duration, done: impl Fn(&RunState) -> bool) -> Result<RunState> {
        let deadline = Instant::now() + timeout;
        loop {
            let state = self.store.state(run)?;
            if done(&state) {
                return Ok(state);
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout { run: run.clone() });
            }
            std::thread::sleep(POLL);
        }
    }

    fn reply_to_approval(&self, run: &RunId, control: Control) -> Result<()> {
        let state = self.store.state(run)?;
        if !matches!(state.waiting, Some(Waiting::Approval { .. })) {
            return Err(Error::NotWaiting {
                run: run.clone(),
                what: "approval",
            });
        }
        self.reply(run, &state, control)
    }

    fn reply(&self, run: &RunId, seen: &RunState, control: Control) -> Result<()> {
        self.store.send_control(run, control)?;
        self.wait_until(run, REPLY_TIMEOUT, |state| state.event_count > seen.event_count)
            .map(drop)
            .map_err(|_| Error::WorkerUnresponsive { run: run.clone() })
    }

    fn start_run(&self, prompt: &str, auto: bool, pause: bool) -> Result<Outcome> {
        if prompt.is_empty() {
            return Err(Error::EmptyPrompt);
        }
        git::ensure_ready(&self.workspace.repo)?;
        self.workspace.setup()?;
        let run = self.store.create_run(prompt, auto, pause)?;
        self.spawn(run.clone())?;
        Ok(Outcome::RunStarted { run })
    }

    fn set_up(&self, hint: &str, auto: bool) -> Result<Outcome> {
        git::ensure_ready(&self.workspace.repo)?;
        self.workspace.setup()?;
        let run = self.store.create_run(SETUP_PROMPT, auto, false)?;
        self.store.append(&run, Event::SetupRequested { hint: hint.to_owned() })?;
        self.spawn(run.clone())?;
        Ok(Outcome::RunStarted { run })
    }

    fn steer(&self, run: RunId, note: &str) -> Result<Outcome> {
        if note.is_empty() {
            return Err(Error::EmptyFeedback);
        }
        if self.store.state(&run)?.status.is_terminal() {
            return Err(Error::RunFinished { run });
        }
        self.store.append(&run, Event::Steered { note: note.to_owned() })?;
        self.store.send_control(&run, Control::Steer)?;
        Ok(Outcome::Steered { run })
    }

    fn follow_up(&self, run: RunId, feedback: &str) -> Result<Outcome> {
        if feedback.is_empty() {
            return Err(Error::EmptyFeedback);
        }
        let status = self.store.state(&run)?.status;
        if !status.is_terminal() {
            return Err(Error::RunNotFinished { run });
        }
        self.store.append(
            &run,
            Event::FollowUpRequested {
                feedback: feedback.to_owned(),
                resume: status != Status::Completed,
            },
        )?;
        self.store.send_control(&run, Control::FollowUp)?;
        self.spawn(run.clone())?;
        Ok(Outcome::FollowUpStarted { run })
    }

    fn spawn(&self, run: RunId) -> Result<()> {
        let Err(reason) = self.spawner.spawn(&self.workspace, &run) else {
            return Ok(());
        };
        let error = format!("could not start worker: {reason}");
        self.store.append(&run, Event::RunFailed { error })?;
        Err(Error::Spawn { run, reason })
    }

    fn cancel_run(&self, run: RunId) -> Result<Outcome> {
        if self.store.state(&run)?.status.is_terminal() {
            return Err(Error::RunFinished { run });
        }
        self.store.send_control(&run, Control::Cancel)?;
        Ok(Outcome::CancelRequested { run })
    }
}
