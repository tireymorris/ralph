use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

use crate::chrome;
use crate::compare::{self, Accepted, Difference, Normaliser, Sorted, Verdict};
use crate::config::{self, EnvConfig, RepoConfig};
use crate::environment;
use crate::error::Result;
use crate::event::{Control, Event, Expect};
use crate::flow::{self, Flow, Replay};
use crate::fragments::Fragments;
use crate::git;
use crate::id::RunId;
use crate::pipeline::{DESIGN, Gate, PROTOTYPE, PULL_REQUEST, Phase, PhaseKind, Plan, Publish, SLICES, Verify};
use crate::process;
use crate::profile::Profile;
use crate::runner::{self, RunContext, Runner, RunnerError};
use crate::slice::{self, Slice};
use crate::state::{Demo, SliceStatus};
use crate::store::{self, RunStore};
use crate::tour;
use crate::video;
use crate::workspace::{Setup, Workspace};

pub const WORKER_ARG: &str = "__worker";
const CHECK_POLL: Duration = Duration::from_millis(50);
const OUTPUT_TAIL_LINES: usize = 40;
const COMPLETION_ATTEMPTS: u32 = 2;
const SLICES_FILE: &str = "slices.toml";
const SLICE_PAUSE: &str = "slice";
const CHANGE: &str = "change";
const BASE: &str = "base";
const DEMO: &str = "demo";
const FLOWS_PATH: &str = ".ralph/flows";
const DIFFERENCES: &str = "differences";
const VERIFICATION: &str = "verification";
const TOUR: &str = "tour";
const PLAN: &str = "plan";
const PLAN_REVIEW: &str = "plan-review";
const PROPOSAL: &str = "proposal";
const PROPOSAL_COMMIT: &str = "add the flow the proposal was shown with";
const NOTHING_TO_SHOW: &str = "nothing to show";
const DEMO_STOP: &str = "The demo";
const CHANGES: &str = "changes";
const ACCEPTED_FILE: &str = "accepted.json";
const SLUG_CHARS: usize = 40;
const SETUP: &str = "setup";
const ENVIRONMENT: &str = "environment";
const ENVIRONMENT_FILE: &str = "environment.toml";
const SETUP_ATTEMPTS: u32 = 3;
const SETUP_COMMIT: &str = "set up ralph";
const SLICE_NAME_CHARS: usize = 60;
const KEPT_OUT: [&str; 2] = ["-body", "-questions"];

enum Stop {
    Cancelled,
    Failed(String),
}

impl<E: std::error::Error> From<E> for Stop {
    fn from(error: E) -> Self {
        Stop::Failed(error.to_string())
    }
}

struct Worker<'a> {
    workspace: &'a Workspace,
    store: RunStore,
    id: &'a RunId,
    runner: &'a dyn Runner,
    cancel_seen: Cell<bool>,
}

pub fn run(workspace: &Workspace, id: &RunId, runner: &dyn Runner) -> Result<()> {
    let worker = Worker {
        workspace,
        store: RunStore::for_repo(&workspace.repo),
        id,
        runner,
        cancel_seen: Cell::new(false),
    };
    let alive = worker.store.hold(id);
    let terminal = match worker.execute() {
        Ok(()) => Event::RunCompleted,
        Err(Stop::Cancelled) => Event::RunCancelled,
        Err(Stop::Failed(error)) => Event::RunFailed { error },
    };
    let ended = worker.store.append(id, terminal);
    drop(alive);
    worker.store.release(id);
    ended
}

struct Failure {
    command: String,
    run: String,
    output: String,
    message: String,
}

#[derive(Clone, Copy)]
struct Brief<'a> {
    prompt: &'a str,
    profile: &'a Profile,
    fragments: &'a Fragments,
    phase: &'a str,
    workdir: &'a Path,
    base: &'a str,
    run_base: &'a str,
    branch: &'a str,
    prototype_dir: &'a Path,
    flows: bool,
    turn: Option<&'a SliceTurn<'a>>,
}

struct SliceTurn<'a> {
    index: u32,
    total: usize,
    slice: &'a Slice,
    base: String,
    feedback: Option<String>,
}

impl Brief<'_> {
    fn context(&self, artifacts: &Artifacts, artifact_path: Option<&Path>, feedback: Option<&str>, failure: Option<&Failure>) -> Value {
        json!({
            "prompt": self.prompt,
            "profile": self.profile,
            "phase": self.phase,
            "base": self.base,
            "branch": self.branch,
            "artifact_path": artifact_path,
            "prototype_dir": self.prototype_dir,
            "flows": self.flows,
            "artifact": artifact_path.and_then(Path::file_stem).and_then(|stem| stem.to_str()),
            "artifacts": artifacts,
            "feedback": feedback,
            "slice": self.turn.map(|turn| json!({
                "index": turn.index,
                "total": turn.total,
                "name": turn.slice.name,
                "outcome": turn.slice.outcome,
                "tests": turn.slice.tests,
                "feedback": turn.feedback,
            })),
            "failure": failure.map(|failure| json!({ "command": failure.command, "run": failure.run, "output": failure.output })),
        })
    }
}

type Artifacts = BTreeMap<String, String>;

struct Session {
    prompt: String,
    auto: bool,
    pause: bool,
    profile: Profile,
    fragments: Fragments,
    workdir: PathBuf,
    base: String,
    branch: String,
    artifacts: Artifacts,
    slices: Vec<Slice>,
    stack: Vec<Built>,
    start_branch: Option<String>,
    prototype_dir: PathBuf,
    environment: Option<EnvConfig>,
    normaliser: Normaliser,
    changed: bool,
    published: bool,
}

struct Checks<'a> {
    environment: Option<&'a EnvConfig>,
    normaliser: &'a Normaliser,
    wait: bool,
}

struct Replayed {
    replay: Replay,
}

impl Replayed {
    fn failure(&self, phase: &str) -> Option<Failure> {
        let failure = self.replay.failure.as_ref()?;
        let flow = &self.replay.flow;
        Some(Failure {
            command: flow.clone(),
            message: format!(
                "{phase}: flow {flow} failed at step {}, {}\n{}",
                failure.step, failure.description, failure.message
            ),
            run: failure.description.clone(),
            output: failure.message.clone(),
        })
    }
}

struct Built {
    index: u32,
    slice: Slice,
    branch: String,
    base: String,
    published: bool,
}

struct Target<'a> {
    turn: Option<SliceTurn<'a>>,
    artifact: String,
    branch: &'a str,
    into: &'a str,
    base: &'a str,
}

impl Worker<'_> {
    fn execute(&self) -> std::result::Result<(), Stop> {
        let state = self.store.state(self.id)?;
        self.emit(Event::RunStarted)?;
        let Setup {
            profile,
            fragments,
            pipeline,
            environment,
            normalise,
        } = self.workspace.setup()?;

        let (workdir, branch, base) = match &state.worktree {
            Some(path) if path.is_dir() => {
                let branch = git::current_branch(path).or_else(|| state.branch.clone()).unwrap_or_default();
                (path.clone(), branch, state.base.clone())
            }
            Some(path) => {
                return Err(Stop::Failed(format!(
                    "the worktree at {} is gone, so this run cannot continue",
                    path.display()
                )));
            }
            None => {
                let workdir = store::worktree_dir(&self.workspace.repo, self.id);
                let branch = format!("ralph/{}", self.id);
                let base = git::head(&self.workspace.repo)?;
                git::add_worktree(&self.workspace.repo, &workdir, &branch)?;
                self.emit(Event::WorktreeCreated {
                    path: workdir.clone(),
                    branch: branch.clone(),
                    base: base.clone(),
                })?;
                (workdir, branch, base)
            }
        };

        let mut slices: Vec<Slice> = state.slices.iter().map(|known| known.slice.clone()).collect();
        let mut stack = Vec::new();
        let mut tip = base.clone();
        for (position, known) in state.slices.iter().enumerate() {
            let (SliceStatus::Built, Some(branch)) = (known.status, &known.branch) else {
                break;
            };
            stack.push(Built {
                index: position as u32 + 1,
                slice: known.slice.clone(),
                branch: branch.clone(),
                base: tip,
                published: known.pull_request.is_some(),
            });
            tip = git::tip(&workdir, branch)?;
        }
        let group = pipeline.phases.iter().position(|phase| phase.per_slice);
        if let (Some(feedback), Some(_), None) = (&state.extension, group, &state.setup) {
            let slice = Slice {
                name: headline(feedback),
                outcome: feedback.clone(),
                tests: Vec::new(),
            };
            self.emit(Event::SliceAdded { slice: slice.clone() })?;
            slices.push(slice);
        }
        let mut artifacts = if state.worktree.is_some() {
            self.saved_artifacts()
        } else {
            Artifacts::new()
        };
        if !slices.is_empty() {
            artifacts.insert(SLICES.to_owned(), slice::describe(&slices));
        }

        let mut session = Session {
            prompt: state.prompt,
            auto: state.auto,
            pause: state.pause,
            profile,
            fragments,
            workdir,
            base,
            branch,
            artifacts,
            slices,
            stack,
            start_branch: git::current_branch(&self.workspace.repo),
            prototype_dir: self.store.artifact_path(self.id, PROTOTYPE),
            environment,
            normaliser: Normaliser::new(&normalise).map_err(Stop::Failed)?,
            changed: false,
            published: !state.pull_requests.is_empty(),
        };
        if let Some(hint) = &state.setup {
            return self.setup_phase(&mut session, hint);
        }
        let mut at = 0;
        while let Some(phase) = pipeline.phases.get(at) {
            if phase.per_slice {
                let group = pipeline.phases[at..].iter().take_while(|phase| phase.per_slice).count();
                self.build_slices(&mut session, &pipeline.phases[at..at + group])?;
                at += group;
                continue;
            }
            let planned = state.extended && group.is_some_and(|group| at < group);
            if !planned && !state.done.contains(&phase.name) {
                self.run_phase(&mut session, phase, None)?;
            }
            at += 1;
        }
        Ok(())
    }

    fn setup_phase(&self, session: &mut Session, hint: &str) -> std::result::Result<(), Stop> {
        self.emit(Event::PhaseStarted {
            phase: SETUP.to_owned(),
            kind: SETUP.to_owned(),
        })?;
        let path = self.artifact_file(ENVIRONMENT_FILE);
        let current = session
            .environment
            .as_ref()
            .and_then(|environment| toml::to_string(environment).ok());
        let mut feedback: Option<String> = None;
        let mut tries = 0;
        let (environment, flows) = loop {
            let context = json!({
                "profile": session.profile,
                "hint": hint,
                "current": current,
                "artifact_path": path,
                "feedback": feedback,
            });
            self.run_agent(&session.fragments.render(SETUP, &context)?, &session.workdir, Some(&path))?;
            let (environment, flows) = match self.try_environment(session, &path)? {
                Ok(working) => working,
                Err(problem) if tries == SETUP_ATTEMPTS => {
                    return Err(Stop::Failed(format!("{SETUP}: the environment still does not work\n{problem}")));
                }
                Err(problem) => {
                    tries += 1;
                    self.note("the environment did not work as written; sending it back")?;
                    feedback = Some(problem);
                    continue;
                }
            };
            if session.auto {
                break (environment, flows);
            }
            let mut content = vec!["Ralph started your app like this, and it worked:".to_owned(), String::new()];
            content.extend(environment.describe().into_iter().map(|line| match line.split_once(": ") {
                Some((name, value)) => format!("- {name}: `{value}`"),
                None => format!("- {line}"),
            }));
            if !flows.is_empty() {
                content.extend([String::new(), "Starter flows, which all passed:".to_owned(), String::new()]);
                content.extend(flows.iter().map(|flow| format!("- {}", flow.summary())));
            }
            content.extend([
                String::new(),
                "Approve and Ralph saves this in `.ralph/` and commits it, so every change can use it.".to_owned(),
            ]);
            let mark = self.store.controls(self.id)?.len();
            self.emit(Event::ApprovalRequested {
                phase: SETUP.to_owned(),
                artifact: ENVIRONMENT.to_owned(),
                content: content.join("\n"),
            })?;
            match self.reply(mark, |control| matches!(control, Control::Approve | Control::Revise { .. }))? {
                Control::Revise { feedback: text } => {
                    self.emit(Event::RevisionRequested {
                        phase: SETUP.to_owned(),
                        feedback: text.clone(),
                    })?;
                    feedback = Some(text);
                    tries = 0;
                }
                _ => {
                    self.emit(Event::Approved {
                        phase: SETUP.to_owned(),
                        artifact: ENVIRONMENT.to_owned(),
                    })?;
                    break (environment, flows);
                }
            }
        };

        let repo = &self.workspace.repo;
        let config_path = config::config_path(repo);
        let existing = std::fs::read_to_string(&config_path).unwrap_or_default();
        let merged = with_environment(
            &existing,
            &toml::to_string(&environment).map_err(|error| Stop::Failed(error.to_string()))?,
        );
        if let Err(error) = toml::from_str::<RepoConfig>(&merged) {
            return Err(Stop::Failed(format!(
                "{SETUP}: could not add the environment to {}: {}",
                config_path.display(),
                error.message()
            )));
        }
        std::fs::create_dir_all(config::config_dir(repo))?;
        std::fs::write(&config_path, merged)?;
        let saved = flow::flows_dir(repo);
        for flow in &flows {
            let file = format!("{}.toml", flow.name);
            std::fs::create_dir_all(&saved)?;
            std::fs::copy(flow::flows_dir(&session.workdir).join(&file), saved.join(&file))?;
        }
        let mut paths = vec![".ralph/config.toml"];
        if !flows.is_empty() {
            paths.push(FLOWS_PATH);
        }
        self.emit(Event::EnvironmentSaved {
            flows: flows.into_iter().map(|flow| flow.name).collect(),
        })?;
        match git::commit_only(repo, &paths, SETUP_COMMIT) {
            Ok(()) => self.note(&format!("committed it as \"{SETUP_COMMIT}\", so every change starts with it"))?,
            Err(error) => self.note(&format!(
                "could not commit it ({error}); commit .ralph/config.toml and .ralph/flows yourself so changes can use them"
            ))?,
        }
        Ok(self.emit(Event::PhaseCompleted { phase: SETUP.to_owned() })?)
    }

    fn try_environment(
        &self,
        session: &Session,
        written: &Path,
    ) -> std::result::Result<std::result::Result<(EnvConfig, Vec<Flow>), String>, Stop> {
        let Ok(text) = std::fs::read_to_string(written) else {
            return Ok(Err(format!("Nothing was written to {}.", written.display())));
        };
        let body: Vec<&str> = text.lines().filter(|line| !line.trim_start().starts_with("```")).collect();
        let environment: EnvConfig = match toml::from_str(&body.join("\n")) {
            Ok(environment) => environment,
            Err(error) => return Ok(Err(format!("What you wrote is not a valid environment: {}", error.message()))),
        };
        let flows = match flow::load_all(&session.workdir) {
            Ok(flows) => flows,
            Err(error) => return Ok(Err(format!("A flow could not be read: {error}"))),
        };
        let brief = Brief {
            prompt: &session.prompt,
            profile: &session.profile,
            fragments: &session.fragments,
            phase: SETUP,
            workdir: &session.workdir,
            base: &session.base,
            run_base: &session.base,
            branch: &session.branch,
            prototype_dir: &session.prototype_dir,
            flows: true,
            turn: None,
        };
        let checks = Checks {
            environment: Some(&environment),
            normaliser: &session.normaliser,
            wait: false,
        };
        let failed = match self.replay_flows(&brief, &flows, &checks, CHANGE, &session.workdir) {
            Ok(replayed) => replayed
                .iter()
                .find_map(|replayed| replayed.failure(SETUP))
                .map(|failure| failure.message),
            Err(Stop::Failed(problem)) => Some(problem),
            Err(stop) => return Err(stop),
        };
        Ok(failed.map_or(Ok((environment, flows)), Err))
    }

    fn saved_artifacts(&self) -> Artifacts {
        let Ok(entries) = std::fs::read_dir(self.store.artifact_path(self.id, "")) else {
            return Artifacts::new();
        };
        entries
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let name = path.file_stem()?.to_str()?.to_owned();
                let kept = path.extension().is_some_and(|extension| extension == "md") && !KEPT_OUT.iter().any(|end| name.ends_with(end));
                kept.then(|| std::fs::read_to_string(&path).ok().map(|text| (name, text)))?
            })
            .collect()
    }

    fn build_slices(&self, session: &mut Session, phases: &[Phase]) -> std::result::Result<(), Stop> {
        let slices = session.slices.clone();
        let total = slices.len();
        for (position, slice) in slices.iter().enumerate() {
            let index = position as u32 + 1;
            if session.stack.iter().any(|built| built.index == index) {
                continue;
            }
            let branch = format!("ralph/{}-{index}-{}", self.id, slug(&slice.name));
            let before = session.stack.last().map(|built| built.branch.clone());
            let base = if git::has_branch(&session.workdir, &branch) {
                git::switch(&session.workdir, &branch)?;
                match &before {
                    Some(before) => git::tip(&session.workdir, before)?,
                    None => session.base.clone(),
                }
            } else {
                if let Some(before) = &before {
                    git::switch(&session.workdir, before)?;
                }
                git::switch_to_new_branch(&session.workdir, &branch)?;
                git::head(&session.workdir)?
            };
            session.branch.clone_from(&branch);
            let mut turn = SliceTurn {
                index,
                total,
                slice,
                base,
                feedback: None,
            };
            self.emit(Event::SliceStarted {
                index,
                name: slice.name.clone(),
                branch,
            })?;
            loop {
                for phase in phases {
                    self.run_phase(session, phase, Some(&turn))?;
                }
                if !session.pause || position + 1 == total {
                    break;
                }
                let artifact = format!("slice {index}, {}", slice.name);
                let mark = self.store.controls(self.id)?.len();
                self.emit(Event::ApprovalRequested {
                    phase: SLICE_PAUSE.to_owned(),
                    artifact: artifact.clone(),
                    content: git::summary_since(&session.workdir, &turn.base)?,
                })?;
                match self.reply(mark, |control| matches!(control, Control::Approve | Control::Revise { .. }))? {
                    Control::Revise { feedback } => {
                        self.emit(Event::RevisionRequested {
                            phase: SLICE_PAUSE.to_owned(),
                            feedback: feedback.clone(),
                        })?;
                        turn.feedback = Some(feedback);
                    }
                    _ => {
                        self.emit(Event::Approved {
                            phase: SLICE_PAUSE.to_owned(),
                            artifact,
                        })?;
                        break;
                    }
                }
            }
            session.stack.push(Built {
                index,
                slice: slice.clone(),
                branch: session.branch.clone(),
                base: turn.base,
                published: false,
            });
            self.emit(Event::SliceCompleted { index })?;
        }
        Ok(())
    }

    fn run_phase(&self, session: &mut Session, phase: &Phase, turn: Option<&SliceTurn<'_>>) -> std::result::Result<(), Stop> {
        if self.cancelled() {
            return Err(Stop::Cancelled);
        }
        self.emit(Event::PhaseStarted {
            phase: phase.name.clone(),
            kind: phase.kind.label().to_owned(),
        })?;
        let auto = session.auto;
        let brief = Brief {
            prompt: &session.prompt,
            profile: &session.profile,
            fragments: &session.fragments,
            phase: &phase.name,
            workdir: &session.workdir,
            base: turn.map_or(&session.base, |turn| &turn.base),
            run_base: &session.base,
            branch: &session.branch,
            prototype_dir: &session.prototype_dir,
            flows: session.environment.is_some() || flow::flows_dir(&session.workdir).is_dir(),
            turn,
        };
        let artifacts = &mut session.artifacts;
        let before = git::snapshot(brief.workdir)?;
        match &phase.kind {
            PhaseKind::Agent {
                prompt: fragment,
                produces,
                requires,
                approve,
            } => self.agent_phase(&brief, fragment, produces.as_deref(), requires, *approve && !auto, artifacts)?,
            PhaseKind::Review {
                prompt: fragment,
                fix,
                rounds,
            } => self.review_phase(&brief, fragment, fix, *rounds, artifacts)?,
            PhaseKind::Slices { prompt: fragment, approve } => {
                session.slices = self.slices_phase(&brief, fragment, *approve && !auto, artifacts)?;
            }
            PhaseKind::Prototype { prompt: fragment, approve } => {
                self.prototype_phase(&brief, fragment, *approve && !auto, session.environment.as_ref(), artifacts)?
            }
            PhaseKind::Plan(plan) => {
                session.slices = self.plan_phase(&brief, plan, plan.approve && !auto, artifacts)?;
            }
            PhaseKind::Publish(publish) => self.publish_phase(
                &brief,
                publish,
                &session.stack,
                session.start_branch.as_deref(),
                session.published,
                artifacts,
            )?,
            PhaseKind::Ask { .. } if auto => self.note("skipped: this run does not stop for questions")?,
            PhaseKind::Ask { prompt: fragment } => self.ask_phase(&brief, fragment, artifacts)?,
            PhaseKind::Gate(gate) if gate.when_changed && !session.changed => self.note("skipped: the phase before changed nothing")?,
            PhaseKind::Gate(gate) => self.gate_phase(&brief, gate, artifacts)?,
            PhaseKind::Demo => self.demo_phase(&brief, session.environment.as_ref()).map(drop)?,
            PhaseKind::Verify(verify) => {
                let checks = Checks {
                    environment: session.environment.as_ref(),
                    normaliser: &session.normaliser,
                    wait: !auto,
                };
                self.verify_phase(&brief, verify, &checks, artifacts)?
            }
        }
        if !matches!(phase.kind, PhaseKind::Gate(_)) {
            session.changed = git::snapshot(&session.workdir)? != before;
        }
        Ok(self.emit(Event::PhaseCompleted { phase: phase.name.clone() })?)
    }

    fn agent_phase(
        &self,
        brief: &Brief<'_>,
        fragment: &str,
        produces: Option<&str>,
        requires: &[String],
        approve: bool,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<(), Stop> {
        let mut feedback: Option<String> = None;
        let mut completions = 0;
        loop {
            let content = self.produce(brief, fragment, produces, feedback.as_deref(), artifacts)?;
            let (Some(artifact), Some(content)) = (produces, content) else {
                return Ok(());
            };
            artifacts.insert(artifact.to_owned(), content.clone());
            let missing = missing_parts(&content, requires);
            if !missing.is_empty() {
                let missing = missing.join(", ");
                if completions == COMPLETION_ATTEMPTS {
                    return Err(Stop::Failed(format!("{}: the {artifact} is still missing {missing}", brief.phase)));
                }
                completions += 1;
                self.note(&format!("the {artifact} is missing {missing}; sending it back"))?;
                feedback = Some(format!(
                    "The document is missing these required parts: {missing}. Add them and keep the rest."
                ));
                continue;
            }
            if !approve {
                return Ok(());
            }
            let mark = self.store.controls(self.id)?.len();
            self.emit(Event::ApprovalRequested {
                phase: brief.phase.to_owned(),
                artifact: artifact.to_owned(),
                content,
            })?;
            match self.reply(mark, |control| matches!(control, Control::Approve | Control::Revise { .. }))? {
                Control::Revise { feedback: text } => {
                    self.emit(Event::RevisionRequested {
                        phase: brief.phase.to_owned(),
                        feedback: text.clone(),
                    })?;
                    feedback = Some(text);
                }
                _ => {
                    return Ok(self.emit(Event::Approved {
                        phase: brief.phase.to_owned(),
                        artifact: artifact.to_owned(),
                    })?);
                }
            }
        }
    }

    fn ask_phase(&self, brief: &Brief<'_>, fragment: &str, artifacts: &mut Artifacts) -> std::result::Result<(), Stop> {
        let asked = format!("{}-questions", brief.phase);
        let content = self.produce(brief, fragment, Some(&asked), None, artifacts)?.unwrap_or_default();
        let questions = list_items(&content);
        if questions.is_empty() {
            return self.note("no questions");
        }
        let mark = self.store.controls(self.id)?.len();
        self.emit(Event::QuestionsAsked {
            phase: brief.phase.to_owned(),
            questions: questions.clone(),
        })?;
        let Control::Answer { answers } = self.reply(mark, |control| matches!(control, Control::Answer { .. }))? else {
            return Ok(());
        };
        let record: Vec<String> = questions.iter().zip(&answers).map(|(q, a)| format!("Q: {q}\nA: {a}")).collect();
        let record = record.join("\n\n");
        std::fs::write(self.artifact_file(brief.phase), &record)?;
        artifacts.insert(brief.phase.to_owned(), record);
        Ok(self.emit(Event::QuestionsAnswered {
            phase: brief.phase.to_owned(),
            answers,
        })?)
    }

    fn produce(
        &self,
        brief: &Brief<'_>,
        fragment: &str,
        artifact: Option<&str>,
        feedback: Option<&str>,
        artifacts: &Artifacts,
    ) -> std::result::Result<Option<String>, Stop> {
        let path = artifact.map(|name| self.artifact_file(name));
        let context = brief.context(artifacts, path.as_deref(), feedback, None);
        self.run_agent(&brief.fragments.render(fragment, &context)?, brief.workdir, path.as_deref())?;
        let (Some(name), Some(path)) = (artifact, path) else {
            return Ok(None);
        };
        std::fs::read_to_string(&path)
            .map(Some)
            .map_err(|_| Stop::Failed(format!("{}: the agent did not write the {name} to {}", brief.phase, path.display())))
    }

    fn artifact_file(&self, name: &str) -> PathBuf {
        let file = if name.contains('.') {
            name.to_owned()
        } else {
            format!("{name}.md")
        };
        self.store.artifact_path(self.id, &file)
    }

    fn reply(&self, mark: usize, wanted: fn(&Control) -> bool) -> std::result::Result<Control, Stop> {
        loop {
            if self.cancelled() || !self.store.has_run(self.id) {
                return Err(Stop::Cancelled);
            }
            if let Some(control) = self.store.controls(self.id)?.into_iter().skip(mark).find(wanted) {
                return Ok(control);
            }
            std::thread::sleep(CHECK_POLL);
        }
    }

    fn note(&self, text: &str) -> std::result::Result<(), Stop> {
        Ok(self.emit(Event::Output { text: text.to_owned() })?)
    }

    fn run_agent(&self, prompt: &str, workdir: &Path, artifact: Option<&Path>) -> std::result::Result<(), Stop> {
        loop {
            let heard = self.steers();
            let prompt = with_notes(prompt, &self.store.state(self.id)?.notes);
            let mut emit = |text: String| {
                let _ = self.store.append(self.id, Event::Output { text });
            };
            let mut interrupted = || self.cancelled() || self.steers() > heard;
            let mut context = RunContext {
                workdir,
                artifact,
                emit: &mut emit,
                cancelled: &mut interrupted,
            };
            match self.runner.run(&prompt, &mut context) {
                Ok(()) => return Ok(()),
                Err(RunnerError::Failed(error)) => return Err(Stop::Failed(error)),
                Err(RunnerError::Cancelled) if self.cancel_seen.get() => return Err(Stop::Cancelled),
                Err(RunnerError::Cancelled) => self.note("starting this step again with your note")?,
            }
        }
    }

    fn steers(&self) -> usize {
        let controls = self.store.controls(self.id).unwrap_or_default();
        controls.iter().filter(|control| **control == Control::Steer).count()
    }

    fn slices_phase(
        &self,
        brief: &Brief<'_>,
        fragment: &str,
        approve: bool,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<Vec<Slice>, Stop> {
        let mut feedback: Option<String> = None;
        loop {
            let slices = self.draft_slices(brief, fragment, feedback.take(), artifacts)?;
            if approve {
                if let Some(text) = self.ask(brief.phase, SLICES, slice::describe(&slices))? {
                    feedback = Some(text);
                    continue;
                }
                self.emit(Event::Approved {
                    phase: brief.phase.to_owned(),
                    artifact: SLICES.to_owned(),
                })?;
            }
            self.emit(Event::SlicesPlanned {
                phase: brief.phase.to_owned(),
                slices: slices.clone(),
            })?;
            return Ok(slices);
        }
    }

    fn draft_slices(
        &self,
        brief: &Brief<'_>,
        fragment: &str,
        mut feedback: Option<String>,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<Vec<Slice>, Stop> {
        let mut completions = 0;
        loop {
            let written = self
                .produce(brief, fragment, Some(SLICES_FILE), feedback.as_deref(), artifacts)?
                .unwrap_or_default();
            match slice::parse(&written) {
                Ok(slices) => {
                    artifacts.insert(SLICES.to_owned(), slice::describe(&slices));
                    return Ok(slices);
                }
                Err(problem) if completions == COMPLETION_ATTEMPTS => {
                    return Err(Stop::Failed(format!(
                        "{}: the slice list is still not valid: {problem}",
                        brief.phase
                    )));
                }
                Err(problem) => {
                    completions += 1;
                    self.note(&format!("the slice list is not valid: {problem}; sending it back"))?;
                    feedback = Some(format!(
                        "The slice list could not be used: {problem}. Write the whole list again in the required format."
                    ));
                }
            }
        }
    }

    fn plan_phase(
        &self,
        brief: &Brief<'_>,
        plan: &Plan,
        approve: bool,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<Vec<Slice>, Stop> {
        let phase = brief.phase;
        let mut feedback: Option<String> = None;
        loop {
            let mut written = self
                .produce(brief, &plan.prompt, Some(DESIGN), feedback.as_deref(), artifacts)?
                .unwrap_or_default();
            artifacts.insert(DESIGN.to_owned(), written.clone());
            if let Some(review) = &plan.review {
                let findings = self.produce(brief, review, Some(PLAN_REVIEW), None, artifacts)?.unwrap_or_default();
                if !findings.trim().is_empty() {
                    self.note("a reviewer asked for changes to the plan; sending it back")?;
                    let asked = format!(
                        "A reviewer read the plan for code quality and asked for these changes:\n\n{}",
                        findings.trim()
                    );
                    written = self
                        .produce(brief, &plan.prompt, Some(DESIGN), Some(&asked), artifacts)?
                        .unwrap_or_default();
                    artifacts.insert(DESIGN.to_owned(), written.clone());
                }
            }
            let slices = self.draft_slices(brief, &plan.slices, None, artifacts)?;
            if approve {
                let content = format!("{}\n\n## The pull requests\n\n{}", written.trim(), slice::describe(&slices));
                if let Some(text) = self.ask(phase, PLAN, content)? {
                    feedback = Some(text);
                    continue;
                }
                self.emit(Event::Approved {
                    phase: phase.to_owned(),
                    artifact: PLAN.to_owned(),
                })?;
            }
            self.emit(Event::SlicesPlanned {
                phase: phase.to_owned(),
                slices: slices.clone(),
            })?;
            return Ok(slices);
        }
    }

    fn prototype_phase(
        &self,
        brief: &Brief<'_>,
        fragment: &str,
        approve: bool,
        environment: Option<&EnvConfig>,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<(), Stop> {
        let declares_ui = |line: &str| {
            let line = line.trim().to_lowercase();
            line.starts_with("user interface:") && line.contains("yes")
        };
        if artifacts.get(DESIGN).is_some_and(|design| !design.lines().any(declares_ui)) {
            return self.note("skipped: the design has no user interface");
        }
        let branch = format!("{}-prototype", brief.branch);
        std::fs::create_dir_all(brief.prototype_dir)?;
        git::switch_to_new_branch(brief.workdir, &branch)?;
        let built = self.build_prototype(brief, fragment, &branch, approve, environment, artifacts);
        git::switch_back(brief.workdir, brief.branch)?;
        let flows = built?;
        if flows.is_empty() {
            return Ok(());
        }
        git::take_from(brief.workdir, &branch, &flows)?;
        let paths: Vec<&str> = flows.iter().map(String::as_str).collect();
        git::commit_only(brief.workdir, &paths, PROPOSAL_COMMIT)?;
        self.note(&format!("kept {} for the real change to pass", flows.join(", ")))
    }

    fn build_prototype(
        &self,
        brief: &Brief<'_>,
        fragment: &str,
        branch: &str,
        approve: bool,
        environment: Option<&EnvConfig>,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<Vec<String>, Stop> {
        let mut feedback: Option<String> = None;
        let mut repairs = 0;
        loop {
            let notes = self
                .produce(brief, fragment, Some(PROTOTYPE), feedback.as_deref(), artifacts)?
                .unwrap_or_default();
            if notes.trim_start().to_lowercase().starts_with(NOTHING_TO_SHOW) {
                self.note(notes.trim())?;
                return Ok(Vec::new());
            }
            let written: Vec<String> = git::changed_files(brief.workdir, brief.run_base, FLOWS_PATH)?
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            let mut flows = flow::load_all(brief.workdir)?;
            flows.retain(|flow| {
                written
                    .iter()
                    .any(|path| Path::new(path).file_stem().is_some_and(|stem| stem.to_string_lossy() == flow.name))
            });
            let recorded = self.record(environment, &flows, brief.workdir, PROPOSAL)?;
            let broken = recorded
                .iter()
                .find_map(|(demo, failure)| failure.as_ref().map(|failure| (demo.flow.clone(), failure)));
            if let Some((flow, failure)) = broken.filter(|_| repairs < COMPLETION_ATTEMPTS) {
                repairs += 1;
                self.note(&format!("the flow {flow} stopped at step {}; sending it back", failure.step))?;
                feedback = Some(format!(
                    "Ralph replayed the flow {flow} against the mock and it stopped at step {}, {}: {}. Fix the mock or the flow so the whole flow passes.",
                    failure.step, failure.description, failure.message
                ));
                continue;
            }
            let demos: Vec<Demo> = recorded.into_iter().map(|(demo, _)| demo).collect();
            let mut screenshots: Vec<PathBuf> = std::fs::read_dir(brief.prototype_dir)?
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|path| path.extension().and_then(|extension| extension.to_str()).is_some_and(is_image))
                .collect();
            screenshots.sort();
            artifacts.insert(
                PROTOTYPE.to_owned(),
                format!("{}\n\nThe mock's code is on the branch {branch}.", notes.trim()),
            );
            let shown = if demos.is_empty() {
                plural(screenshots.len(), "screenshot", "screenshots")
            } else {
                plural(demos.len(), "recording", "recordings")
            };
            self.emit(Event::PrototypeBuilt {
                phase: brief.phase.to_owned(),
                branch: branch.to_owned(),
                notes: notes.clone(),
                screenshots,
                demos,
            })?;
            if !approve {
                return Ok(written);
            }
            let content = format!("{}\n\nIt is on the branch `{branch}`, with {shown} to look at.", notes.trim());
            match self.ask(brief.phase, PROTOTYPE, content)? {
                Some(text) => {
                    feedback = Some(text);
                    repairs = 0;
                }
                None => {
                    self.emit(Event::Approved {
                        phase: brief.phase.to_owned(),
                        artifact: PROTOTYPE.to_owned(),
                    })?;
                    return Ok(written);
                }
            }
        }
    }

    fn review_phase(
        &self,
        brief: &Brief<'_>,
        fragment: &str,
        fix: &str,
        rounds: u32,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<(), Stop> {
        let report = format!("{}-findings", brief.phase);
        for round in 1..=rounds {
            let _ = std::fs::remove_file(self.artifact_file(&report));
            let content = self.produce(brief, fragment, Some(&report), None, artifacts)?.unwrap_or_default();
            let findings = list_items(&content);
            self.emit(Event::ReviewFinished {
                phase: brief.phase.to_owned(),
                round,
                findings: findings.clone(),
            })?;
            if findings.is_empty() {
                return Ok(());
            }
            artifacts.insert(brief.phase.to_owned(), content);
            let context = brief.context(artifacts, None, None, None);
            self.run_agent(&brief.fragments.render(fix, &context)?, brief.workdir, None)?;
        }
        self.note("review rounds used up; the last fixes were not reviewed again")
    }

    fn publish_phase(
        &self,
        brief: &Brief<'_>,
        publish: &Publish,
        stack: &[Built],
        start_branch: Option<&str>,
        published: bool,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<(), Stop> {
        let (phase, remote) = (brief.phase, &publish.remote);
        if !git::has_remote(brief.workdir, remote) {
            return self.note(&format!("skipped: this repository has no remote named {remote}"));
        }
        if !git::has_commits_since(brief.workdir, brief.run_base)? {
            return self.note("skipped: there are no commits to publish");
        }
        let Some((program, args)) = publish.command.split_first() else {
            return Err(Stop::Failed(format!("{phase}: `command` is empty")));
        };
        let Some(start_branch) = start_branch else {
            return Err(Stop::Failed(format!(
                "{phase}: the run did not start from a branch, so there is nothing to base the pull request on"
            )));
        };

        if stack.is_empty() && published {
            git::push(brief.workdir, remote, brief.branch)?;
            return self.note(&format!("pushed {} to {remote}; its pull request is already open", brief.branch));
        }
        if !stack.is_empty() && stack.iter().all(|built| built.published) {
            return self.note("skipped: every slice already has a pull request");
        }

        let demos = self.store.state(self.id)?.demos;
        let total = stack.len();
        let whole = [Target {
            turn: None,
            artifact: PULL_REQUEST.to_owned(),
            branch: brief.branch,
            into: start_branch,
            base: brief.run_base,
        }];
        let stacked: Vec<Target<'_>> = stack
            .iter()
            .enumerate()
            .filter(|(_, built)| !built.published)
            .map(|(position, built)| Target {
                turn: Some(SliceTurn {
                    index: built.index,
                    total,
                    slice: &built.slice,
                    base: built.base.clone(),
                    feedback: None,
                }),
                artifact: format!("{PULL_REQUEST}-{}", built.index),
                branch: &built.branch,
                into: position.checked_sub(1).map_or(start_branch, |before| &stack[before].branch),
                base: &built.base,
            })
            .collect();
        let targets: &[Target<'_>] = if stack.is_empty() { &whole } else { &stacked };

        let mut feedback: Option<String> = None;
        let drafts = loop {
            let mut drafts = Vec::with_capacity(targets.len());
            for target in targets {
                let brief = Brief {
                    base: target.base,
                    branch: target.branch,
                    turn: target.turn.as_ref(),
                    ..*brief
                };
                let written = self.produce(&brief, &publish.prompt, Some(&target.artifact), feedback.as_deref(), artifacts)?;
                let written = written.unwrap_or_default();
                artifacts.insert(target.artifact.clone(), written.clone());
                let (title, body) = written.trim().split_once('\n').unwrap_or((written.trim(), ""));
                let title = title.trim_start_matches('#').trim().to_owned();
                if title.is_empty() {
                    return Err(Stop::Failed(format!("{phase}: the description for {} has no title", target.branch)));
                }
                drafts.push((title, body.trim().to_owned()));
            }
            if !publish.approve {
                break drafts;
            }
            let mut listed: Vec<String> = targets
                .iter()
                .zip(&drafts)
                .map(|(target, (title, body))| format!("{} into {}\n\n{title}\n\n{body}", target.branch, target.into))
                .collect();
            listed.extend(demo_plan(&demos, publish.demo_upload.as_deref()));
            self.note(&format!(
                "approving will push {} to {remote} and run {program}",
                plural(targets.len(), "branch", "branches")
            ))?;
            let mark = self.store.controls(self.id)?.len();
            self.emit(Event::ApprovalRequested {
                phase: phase.to_owned(),
                artifact: PULL_REQUEST.to_owned(),
                content: listed.join("\n\n---\n\n"),
            })?;
            match self.reply(mark, |control| {
                matches!(control, Control::Approve | Control::Skip | Control::Revise { .. })
            })? {
                Control::Revise { feedback: text } => {
                    self.emit(Event::RevisionRequested {
                        phase: phase.to_owned(),
                        feedback: text.clone(),
                    })?;
                    feedback = Some(text);
                }
                Control::Skip => return self.note("not published: the branches are ready in this repository"),
                _ => {
                    self.emit(Event::Approved {
                        phase: phase.to_owned(),
                        artifact: PULL_REQUEST.to_owned(),
                    })?;
                    break drafts;
                }
            }
        };

        let mut log = String::new();
        let shown = self.demo_section(&demos, publish.demo_upload.as_deref(), brief.workdir)?;
        for (position, (target, (title, body))) in targets.iter().zip(&drafts).enumerate() {
            let body_file = self.artifact_file(&format!("{}-body", target.artifact));
            let demo = shown.as_deref().filter(|_| position + 1 == targets.len()).unwrap_or_default();
            std::fs::write(&body_file, format!("{body}\n{demo}"))?;
            git::push(brief.workdir, remote, target.branch)?;
            self.note(&format!("pushed {} to {remote}", target.branch))?;
            let fill = |arg: &String| {
                arg.replace("{title}", title)
                    .replace("{body_file}", &body_file.to_string_lossy())
                    .replace("{branch}", target.branch)
                    .replace("{base}", target.into)
            };
            let ran = Command::new(program)
                .args(args.iter().map(fill))
                .current_dir(brief.workdir)
                .stdin(Stdio::null())
                .output()
                .map_err(|error| Stop::Failed(format!("{phase}: could not start {program}: {error}")))?;
            let output = format!("{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
            log.push_str(&output);
            std::fs::write(self.store.artifact_path(self.id, "publish.log"), &log)?;
            if !ran.status.success() {
                let output = process::tail(&output, OUTPUT_TAIL_LINES);
                return Err(Stop::Failed(format!("{phase}: {program} failed ({})\n{output}", ran.status)));
            }
            match output.lines().rev().map(str::trim).find(|line| line.contains("://")) {
                Some(url) => self.emit(Event::PullRequestOpened {
                    url: url.to_owned(),
                    slice: target.turn.as_ref().map(|turn| turn.index),
                })?,
                None => self.note("the pull request command printed no link")?,
            }
        }
        Ok(())
    }

    fn demo_section(&self, demos: &[Demo], upload: Option<&[String]>, workdir: &Path) -> std::result::Result<Option<String>, Stop> {
        let mut sections = Vec::new();
        for demo in demos {
            let mut parts = Vec::new();
            if let (Some(file), Some((program, args))) = (demo.shareable(), upload.and_then(<[String]>::split_first)) {
                let place = file.to_string_lossy();
                let ran = Command::new(program)
                    .args(args.iter().map(|arg| arg.replace("{file}", &place)))
                    .current_dir(workdir)
                    .stdin(Stdio::null())
                    .output();
                let printed = ran
                    .as_ref()
                    .map(|ran| String::from_utf8_lossy(&ran.stdout).into_owned())
                    .unwrap_or_default();
                let url = printed.lines().rev().map(str::trim).find(|line| line.contains("://"));
                match (ran.is_ok_and(|ran| ran.status.success()), url) {
                    (true, Some(url)) => {
                        self.emit(Event::DemoUploaded {
                            flow: demo.flow.clone(),
                            url: url.to_owned(),
                        })?;
                        let picture = file.extension().is_some_and(|extension| extension == "png");
                        parts.push(if picture {
                            format!("![{}]({url})", demo.flow)
                        } else {
                            url.to_owned()
                        });
                    }
                    _ => self.note(&format!(
                        "the demo of {} was not uploaded: {program} failed or printed no link",
                        demo.flow
                    ))?,
                }
            }
            if let Some(transcript) = demo.transcript.as_ref().and_then(|path| std::fs::read_to_string(path).ok()) {
                parts.push(format!("```text\n{}\n```", process::tail(&transcript, OUTPUT_TAIL_LINES)));
            }
            if !parts.is_empty() {
                sections.push(format!("### {}\n\n{}", demo.flow, parts.join("\n\n")));
            }
        }
        Ok((!sections.is_empty()).then(|| format!("\n## Demo\n\n{}\n", sections.join("\n\n"))))
    }

    fn gate_phase(&self, brief: &Brief<'_>, gate: &Gate, artifacts: &Artifacts) -> std::result::Result<(), Stop> {
        self.until_passing(brief, gate.fix.as_deref(), gate.attempts, artifacts, || {
            self.run_checks(brief, gate)
        })
    }

    fn until_passing(
        &self,
        brief: &Brief<'_>,
        fix: Option<&str>,
        attempts: u32,
        artifacts: &Artifacts,
        mut check: impl FnMut() -> std::result::Result<Option<Failure>, Stop>,
    ) -> std::result::Result<(), Stop> {
        let mut attempt = 0;
        loop {
            let Some(failure) = check()? else {
                return Ok(());
            };
            let Some(fragment) = fix.filter(|_| attempt < attempts) else {
                return Err(Stop::Failed(failure.message));
            };
            attempt += 1;
            self.emit(Event::RecoveryStarted {
                phase: brief.phase.to_owned(),
                command: failure.command.clone(),
                attempt,
                attempts,
            })?;
            let context = brief.context(artifacts, None, None, Some(&failure));
            self.run_agent(&brief.fragments.render(fragment, &context)?, brief.workdir, None)?;
        }
    }

    fn verify_phase(
        &self,
        brief: &Brief<'_>,
        verify: &Verify,
        checks: &Checks<'_>,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<(), Stop> {
        if flow::load_all(brief.workdir)?.is_empty() {
            self.note("skipped: there are no flows in .ralph/flows")?;
            return self.tour_alone(brief, verify, checks, artifacts);
        }
        let base_dir = self.store.artifact_path(self.id, BASE);
        let verified = self.verify_change(brief, verify, checks, &base_dir, artifacts);
        if base_dir.exists() {
            git::remove_worktree(&self.workspace.repo, &base_dir);
        }
        verified
    }

    fn verify_change(
        &self,
        brief: &Brief<'_>,
        verify: &Verify,
        checks: &Checks<'_>,
        base_dir: &Path,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<(), Stop> {
        let phase = brief.phase;
        let accepted_path = store::state_dir(&self.workspace.repo).join(ACCEPTED_FILE);
        let mut before: Option<(Vec<Flow>, Vec<Replayed>)> = None;
        let mut attempt = 0;
        loop {
            let mut after = Vec::new();
            self.until_passing(brief, verify.fix.as_deref(), verify.attempts, artifacts, || {
                let flows = flow::load_all(brief.workdir)?;
                after = self.replay_flows(brief, &flows, checks, CHANGE, brief.workdir)?;
                Ok(after.iter().find_map(|replayed| replayed.failure(phase)))
            })?;
            let flows = flow::load_all(brief.workdir)?;
            if before.as_ref().is_none_or(|(known, _)| *known != flows) {
                if !base_dir.exists() {
                    git::add_detached_worktree(&self.workspace.repo, base_dir, brief.run_base)?;
                }
                let replayed = self.replay_flows(brief, &flows, checks, BASE, base_dir)?;
                for failed in replayed.iter().filter(|replayed| replayed.replay.failure.is_some()) {
                    self.note(&format!(
                        "flow {} does not complete before the change; its later steps were still tried",
                        failed.replay.flow
                    ))?;
                }
                before = Some((flows, replayed));
            }
            let base = before.as_ref().map(|(_, replayed)| replayed.as_slice()).unwrap_or_default();
            let differences: Vec<Difference> = after
                .iter()
                .flat_map(|change| {
                    let base = base.iter().find(|base| base.replay.flow == change.replay.flow);
                    let snapshots = base.map(|base| base.replay.snapshots.as_slice()).unwrap_or_default();
                    compare::compare(&change.replay.flow, snapshots, &change.replay.snapshots)
                })
                .collect();
            let mut accepted = Accepted::load(&accepted_path)?;
            let (known, new): (Vec<Difference>, Vec<Difference>) =
                differences.into_iter().partition(|difference| accepted.contains(difference));
            if !known.is_empty() {
                self.note(&plural(known.len(), "difference accepted earlier", "differences accepted earlier"))?;
            }
            let mut found: Vec<Sorted> = known.into_iter().map(|difference| Sorted::unsorted(difference, true)).collect();
            let sorted = self.sort_differences(brief, verify, &new, artifacts)?;
            found.extend(sorted.iter().cloned());
            self.emit(Event::DifferencesFound {
                phase: phase.to_owned(),
                differences: found,
            })?;
            let reviewing = checks.wait && verify.approve;
            let demos = if verify.demo {
                self.demo_phase(brief, checks.environment)?
            } else {
                Vec::new()
            };
            let toured = if reviewing { self.tour(brief, verify, artifacts)? } else { None };
            if new.is_empty() && toured.is_none() {
                return Ok(());
            }
            let report = compare::report(&sorted);
            let (artifact, content) = match &toured {
                Some(toured) if new.is_empty() => (TOUR, with_demo(&demos, toured.render(tour::NOTHING_DIFFERS))),
                Some(toured) => (TOUR, with_demo(&demos, toured.render(&report))),
                None => (DIFFERENCES, report.clone()),
            };
            let accept = |accepted: &mut Accepted| -> std::result::Result<(), Stop> {
                if new.is_empty() {
                    return Ok(());
                }
                accepted.accept(&new);
                accepted.save(&accepted_path)?;
                Ok(self.emit(Event::DifferencesAccepted {
                    phase: phase.to_owned(),
                    ids: new.iter().map(|difference| difference.id.clone()).collect(),
                })?)
            };
            let feedback = if reviewing {
                let Some(feedback) = self.ask(phase, artifact, content)? else {
                    accept(&mut accepted)?;
                    return Ok(self.emit(Event::Approved {
                        phase: phase.to_owned(),
                        artifact: artifact.to_owned(),
                    })?);
                };
                Some(feedback)
            } else {
                let doubtful: Vec<String> = sorted
                    .iter()
                    .filter(|sorted| sorted.verdict != Some(Verdict::Intended))
                    .map(|sorted| sorted.difference.name())
                    .collect();
                if doubtful.is_empty() {
                    return accept(&mut accepted);
                }
                if attempt == verify.attempts {
                    return Err(Stop::Failed(format!(
                        "{phase}: possible regression in {}\n{report}",
                        doubtful.join(", ")
                    )));
                }
                attempt += 1;
                None
            };
            let Some(fix) = verify.fix.as_ref() else {
                return Err(Stop::Failed(format!(
                    "{phase}: the change was sent back, but this step has no `fix` instructions to send it to"
                )));
            };
            let context = brief.context(artifacts, None, feedback.as_deref(), None);
            self.run_agent(&brief.fragments.render(fix, &context)?, brief.workdir, None)?;
        }
    }

    fn ask(&self, phase: &str, artifact: &str, content: String) -> std::result::Result<Option<String>, Stop> {
        let mark = self.store.controls(self.id)?.len();
        self.emit(Event::ApprovalRequested {
            phase: phase.to_owned(),
            artifact: artifact.to_owned(),
            content,
        })?;
        let Control::Revise { feedback } = self.reply(mark, |control| matches!(control, Control::Approve | Control::Revise { .. }))? else {
            return Ok(None);
        };
        self.emit(Event::RevisionRequested {
            phase: phase.to_owned(),
            feedback: feedback.clone(),
        })?;
        Ok(Some(feedback))
    }

    fn tour_alone(
        &self,
        brief: &Brief<'_>,
        verify: &Verify,
        checks: &Checks<'_>,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<(), Stop> {
        let phase = brief.phase;
        if !(checks.wait && verify.approve) {
            return Ok(());
        }
        while let Some(toured) = self.tour(brief, verify, artifacts)? {
            let Some(feedback) = self.ask(phase, TOUR, toured.render(tour::NO_FLOWS))? else {
                return Ok(self.emit(Event::Approved {
                    phase: phase.to_owned(),
                    artifact: TOUR.to_owned(),
                })?);
            };
            let Some(fix) = verify.fix.as_ref() else {
                return Err(Stop::Failed(format!(
                    "{phase}: the change was sent back, but this step has no `fix` instructions to send it to"
                )));
            };
            let context = brief.context(artifacts, None, Some(&feedback), None);
            self.run_agent(&brief.fragments.render(fix, &context)?, brief.workdir, None)?;
        }
        Ok(())
    }

    fn tour(&self, brief: &Brief<'_>, verify: &Verify, artifacts: &mut Artifacts) -> std::result::Result<Option<tour::Tour>, Stop> {
        let Some(fragment) = verify.tour.as_ref() else {
            return Ok(None);
        };
        let hunks = tour::hunks(&git::diff_since(brief.workdir, brief.run_base)?);
        if hunks.is_empty() {
            return Ok(None);
        }
        artifacts.insert(CHANGES.to_owned(), tour::listing(&hunks));
        artifacts.insert(TOUR.to_owned(), String::new());
        let mut feedback: Option<String> = None;
        let mut stops = Vec::new();
        for completion in 0..=COMPLETION_ATTEMPTS {
            let written = self
                .produce(brief, fragment, Some(TOUR), feedback.as_deref(), artifacts)?
                .unwrap_or_default();
            stops = tour::parse(&written);
            let unplaced = tour::unplaced(&stops, &hunks);
            if !stops.is_empty() && unplaced.is_empty() {
                artifacts.insert(TOUR.to_owned(), written);
                break;
            }
            if completion < COMPLETION_ATTEMPTS {
                let unplaced = unplaced.join(", ");
                self.note(&format!("the tour leaves out {unplaced}; sending it back"))?;
                feedback = Some(format!(
                    "The tour has no stop in the required form for these hunks: {unplaced}. Write the whole tour again."
                ));
            }
        }
        artifacts.remove(CHANGES);
        self.note(&plural(
            stops.len(),
            "stop on the tour of the change",
            "stops on the tour of the change",
        ))?;
        Ok(Some(tour::Tour { stops, hunks }))
    }

    fn sort_differences(
        &self,
        brief: &Brief<'_>,
        verify: &Verify,
        differences: &[Difference],
        artifacts: &mut Artifacts,
    ) -> std::result::Result<Vec<Sorted>, Stop> {
        artifacts.insert(DIFFERENCES.to_owned(), compare::listing(differences));
        artifacts.insert(VERIFICATION.to_owned(), String::new());
        let unsorted = || {
            differences
                .iter()
                .map(|difference| Sorted::unsorted(difference.clone(), false))
                .collect()
        };
        let Some(triage) = verify.triage.as_ref().filter(|_| !differences.is_empty()) else {
            return Ok(unsorted());
        };
        let mut feedback: Option<String> = None;
        for completion in 0..=COMPLETION_ATTEMPTS {
            let written = self
                .produce(brief, triage, Some(VERIFICATION), feedback.as_deref(), artifacts)?
                .unwrap_or_default();
            match compare::sort(&written, differences) {
                Ok(sorted) => {
                    artifacts.insert(VERIFICATION.to_owned(), written);
                    return Ok(sorted);
                }
                Err(missing) if completion < COMPLETION_ATTEMPTS => {
                    let missing = missing.join(", ");
                    self.note(&format!("the report has no verdict for {missing}; sending it back"))?;
                    feedback = Some(format!(
                        "The report has no verdict in the required form for: {missing}. Write the whole report again."
                    ));
                }
                Err(_) => {}
            }
        }
        self.note("the differences could not be sorted; a person has to judge them")?;
        Ok(unsorted())
    }

    fn replay_flows(
        &self,
        brief: &Brief<'_>,
        flows: &[Flow],
        checks: &Checks<'_>,
        name: &str,
        dir: &Path,
    ) -> std::result::Result<Vec<Replayed>, Stop> {
        let running = match checks.environment {
            Some(config) => Some(self.start_environment(config, name, dir)?),
            None => None,
        };
        let url = running.as_ref().and_then(|running| running.url.as_deref());
        let target = flow::Target {
            url,
            dir,
            vars: running.as_ref().map(environment::Running::vars).unwrap_or_default(),
        };
        let port = running.as_ref().map(|running| format!(":{}", running.port)).unwrap_or_default();
        let place = dir.to_string_lossy();
        let literals = [
            (url.unwrap_or_default(), "<url>"),
            (port.as_str(), ":<port>"),
            (place.as_ref(), "<dir>"),
        ];
        let mut replayed = Vec::with_capacity(flows.len());
        for flow in flows {
            if self.cancelled() {
                return Err(Stop::Cancelled);
            }
            let mut replay = if name == CHANGE {
                flow::replay(flow, &target, &chrome::Installed)
            } else {
                flow::replay_past_failures(flow, &target, &chrome::Installed)
            };
            let saved = self.store.artifact_path(self.id, "flows").join(name).join(&flow.name);
            std::fs::create_dir_all(&saved)?;
            for snapshot in &mut replay.snapshots {
                std::fs::write(saved.join(format!("{}.txt", snapshot.name)), &snapshot.text)?;
                snapshot.text = checks.normaliser.apply(&snapshot.text, &literals);
            }
            self.emit(Event::FlowReplayed {
                phase: brief.phase.to_owned(),
                flow: flow.name.clone(),
                target: name.to_owned(),
                snapshots: replay.snapshots.iter().map(|snapshot| snapshot.name.clone()).collect(),
                dir: saved,
                failure: replay.failure.clone(),
            })?;
            let failed = replay.failure.is_some();
            replayed.push(Replayed { replay });
            if failed && name == CHANGE {
                break;
            }
        }
        Ok(replayed)
    }

    fn demo_phase(&self, brief: &Brief<'_>, environment: Option<&EnvConfig>) -> std::result::Result<Vec<Demo>, Stop> {
        let changed = git::changed_files(brief.workdir, brief.run_base, FLOWS_PATH)?;
        let is_changed = |flow: &Flow| {
            changed
                .iter()
                .any(|path| path.file_stem().is_some_and(|stem| stem.to_string_lossy() == flow.name))
        };
        let mut flows = flow::load_all(brief.workdir)?;
        flows.retain(|flow| flow.demo || is_changed(flow));
        if flows.is_empty() {
            self.note("skipped: the run added or changed no flows, and none is marked demo = true")?;
            return Ok(Vec::new());
        }
        let mut demos = Vec::new();
        for (demo, failure) in self.record(environment, &flows, brief.workdir, DEMO)? {
            demos.push(demo.clone());
            self.emit(Event::DemoRecorded {
                phase: brief.phase.to_owned(),
                demo,
                failure,
            })?;
        }
        Ok(demos)
    }

    fn record(
        &self,
        environment: Option<&EnvConfig>,
        flows: &[Flow],
        workdir: &Path,
        folder: &str,
    ) -> std::result::Result<Vec<(Demo, Option<flow::StepFailure>)>, Stop> {
        if flows.is_empty() {
            return Ok(Vec::new());
        }
        let running = match environment {
            Some(config) => Some(self.start_environment(config, CHANGE, workdir)?),
            None => None,
        };
        let target = flow::Target {
            url: running.as_ref().and_then(|running| running.url.as_deref()),
            dir: workdir,
            vars: running.as_ref().map(environment::Running::vars).unwrap_or_default(),
        };
        let mut recorded = Vec::new();
        for flow in flows {
            if self.cancelled() {
                return Err(Stop::Cancelled);
            }
            let dir = self.store.artifact_path(self.id, folder).join(&flow.name);
            let _ = std::fs::remove_dir_all(&dir);
            let recording = flow::record(flow, &target, &chrome::Installed, &dir);
            let video = match &recording.frames {
                Some(frames) => {
                    let made = video::assemble(frames, &dir.join(format!("{}.mp4", flow.name)), video::ENCODER);
                    match &made {
                        Ok(None) => self.note("no video file: ffmpeg is not installed; the recording still plays in the app")?,
                        Err(problem) => self.note(&format!("no video file: {problem}"))?,
                        Ok(Some(_)) => {}
                    }
                    made.ok().flatten()
                }
                None => None,
            };
            let demo = Demo {
                flow: flow.name.clone(),
                screenshots: recording.screenshots,
                transcript: recording.transcript,
                video,
                url: None,
            };
            recorded.push((demo, recording.replay.failure));
        }
        Ok(recorded)
    }

    fn start_environment(&self, config: &EnvConfig, name: &str, dir: &Path) -> std::result::Result<environment::Running, Stop> {
        self.note(&format!("starting the {name} environment: {}", config.up))?;
        let log = self.store.artifact_path(self.id, &format!("env-{name}.log"));
        let running = environment::start(config, name, dir, &log, &mut || self.cancelled());
        if self.cancelled() {
            return Err(Stop::Cancelled);
        }
        let running = running.map_err(Stop::Failed)?;
        let place = running.url.clone().unwrap_or_else(|| format!("port {}", running.port));
        self.note(&format!("started the {name} environment at {place}"))?;
        Ok(running)
    }

    fn run_checks(&self, brief: &Brief<'_>, gate: &Gate) -> std::result::Result<Option<Failure>, Stop> {
        let phase = brief.phase;
        for name in &gate.commands {
            let Some(command) = brief.profile.commands.get(name) else {
                continue;
            };
            self.emit(Event::CheckStarted {
                phase: phase.to_owned(),
                command: name.clone(),
                run: command.run.clone(),
            })?;
            let log = self.store.artifact_path(self.id, &format!("check-{phase}-{name}.log"));
            let output = File::create(&log)?;
            let mut shell = Command::new("sh");
            shell.arg("-c").arg(&command.run).current_dir(brief.workdir);
            shell.stdin(Stdio::null()).stdout(output.try_clone()?).stderr(output);
            process::in_own_group(&mut shell);
            let mut child = shell.spawn()?;
            let status = loop {
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                if self.cancelled() {
                    process::stop_group(&mut child);
                    return Err(Stop::Cancelled);
                }
                std::thread::sleep(CHECK_POLL);
            };
            let output = process::tail(&std::fs::read_to_string(&log).unwrap_or_default(), OUTPUT_TAIL_LINES);
            let passed = status.success();
            self.emit(Event::CheckFinished {
                phase: phase.to_owned(),
                command: name.clone(),
                passed,
                expect: gate.expect,
                output: output.clone(),
            })?;
            if passed != (gate.expect == Expect::Pass) {
                let message = match gate.expect {
                    Expect::Pass => format!("{phase}: {name} failed ({status})\n{output}"),
                    Expect::Fail => format!("{phase}: {name} passed but was expected to fail before the change is made\n{output}"),
                };
                return Ok(Some(Failure {
                    command: name.clone(),
                    run: command.run.clone(),
                    output,
                    message,
                }));
            }
        }
        Ok(None)
    }

    fn emit(&self, event: Event) -> Result<()> {
        self.store.append(self.id, event)
    }

    fn cancelled(&self) -> bool {
        if !self.cancel_seen.get()
            && self.store.controls(self.id).is_ok_and(|controls| {
                controls
                    .iter()
                    .rev()
                    .take_while(|control| **control != Control::FollowUp)
                    .any(|control| *control == Control::Cancel)
            })
        {
            self.cancel_seen.set(true);
            let _ = self.emit(Event::CancelRequested);
        }
        self.cancel_seen.get()
    }
}

fn demo_plan(demos: &[Demo], upload: Option<&[String]>) -> Option<String> {
    let lines: Vec<String> = demos
        .iter()
        .filter_map(|demo| {
            let program = upload.and_then(<[String]>::first);
            let uploading = demo.shareable().zip(program).map(|(file, program)| {
                let name = file.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
                format!("{name} will be uploaded with {program} and linked")
            });
            let printing = demo
                .transcript
                .as_ref()
                .map(|_| "what its commands printed will be added".to_owned());
            let parts: Vec<String> = uploading.into_iter().chain(printing).collect();
            (!parts.is_empty()).then(|| format!("Demo: {}: {}", demo.flow, parts.join("; ")))
        })
        .collect();
    (!lines.is_empty()).then(|| format!("In the last pull request's description:\n{}", lines.join("\n")))
}

fn is_image(extension: &str) -> bool {
    ["png", "jpg", "jpeg", "gif", "webp"].contains(&extension.to_lowercase().as_str())
}

fn with_demo(demos: &[Demo], tour: String) -> String {
    if demos.is_empty() {
        return tour;
    }
    let flows: Vec<String> = demos.iter().map(|demo| format!("- {}", demo.flow)).collect();
    format!(
        "## {DEMO_STOP}\n\nRecorded against the real code:\n\n{}\n\n{tour}",
        flows.join("\n")
    )
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

fn slug(name: &str) -> String {
    let dashed: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let words: Vec<&str> = dashed.split('-').filter(|word| !word.is_empty()).collect();
    let slug: String = words.join("-").chars().take(SLUG_CHARS).collect();
    slug.trim_end_matches('-').to_owned()
}

fn missing_parts<'a>(content: &str, requires: &'a [String]) -> Vec<&'a str> {
    let has = |part: &str| {
        content
            .lines()
            .any(|line| line.trim_start().to_lowercase().starts_with(&part.to_lowercase()))
    };
    requires.iter().map(String::as_str).filter(|part| !has(part)).collect()
}

fn list_items(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let numbered = line
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .strip_prefix(['.', ')'])
                .filter(|_| line.starts_with(|c: char| c.is_ascii_digit()));
            line.strip_prefix(['-', '*'])
                .or(numbered)
                .map(str::trim)
                .filter(|question| !question.is_empty())
        })
        .map(str::to_owned)
        .collect()
}

pub fn run_if_requested(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let mut args = args.into_iter().skip(1);
    if args.next()? != WORKER_ARG {
        return None;
    }
    let workspace = Workspace::from_env(PathBuf::from(args.next()?));
    let id: RunId = args.next()?.to_str()?.parse().ok()?;
    let runner = RepoConfig::load(&workspace.repo)
        .map_err(|error| error.to_string())
        .and_then(|config| runner::resolve(std::env::var(runner::RUNNER_ENV).ok().as_deref(), &config));
    let result = match runner {
        Ok(runner) => run(&workspace, &id, runner.as_ref()),
        Err(error) => RunStore::for_repo(&workspace.repo).append(&id, Event::RunFailed { error }),
    };
    Some(if result.is_ok() { 0 } else { 1 })
}

fn with_notes(prompt: &str, notes: &[String]) -> String {
    if notes.is_empty() {
        return prompt.to_owned();
    }
    let listed: Vec<String> = notes
        .iter()
        .enumerate()
        .map(|(index, note)| format!("{}. {note}", index + 1))
        .collect();
    format!(
        "{prompt}\n\n## Notes from the user\n\nThe user sent these while the run was underway. Follow them; a later note overrides an earlier one.\n\n{}\n",
        listed.join("\n")
    )
}

fn headline(feedback: &str) -> String {
    let line = feedback.lines().next().unwrap_or_default().trim().trim_end_matches('.');
    if line.chars().count() <= SLICE_NAME_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(SLICE_NAME_CHARS).collect();
    cut.rsplit_once(' ').map_or(cut.clone(), |(kept, _)| kept.to_owned())
}

fn with_environment(config: &str, environment: &str) -> String {
    let mut kept = Vec::new();
    let mut inside = false;
    for line in config.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == "[env]";
        }
        if !inside {
            kept.push(line);
        }
    }
    let kept = kept.join("\n");
    let kept = kept.trim_end();
    let gap = if kept.is_empty() { "" } else { "\n\n" };
    format!("{kept}{gap}[env]\n{}\n", environment.trim_end())
}
