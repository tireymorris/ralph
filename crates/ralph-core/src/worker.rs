use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::chrome;
use crate::compare::{self, Accepted, Difference, Normaliser, Sorted, Verdict};
use crate::config::{self, EnvConfig, PublishConfig, RepoConfig};
use crate::environment;
use crate::error::Result;
use crate::event::{Control, Event, Expect};
use crate::flow::{self, Flow, Replay};
use crate::fragments::Fragments;
use crate::git;
use crate::id::RunId;
use crate::pipeline::{ATTEMPTS, DESIGN, Gate, PHASES, PROTOTYPE, PULL_REQUEST, Phase, PhaseKind, REVIEW_ROUNDS, SLICES, Stage};
use crate::process;
use crate::profile::Profile;
use crate::runner::{self, RunContext, Runner, RunnerError};
use crate::slice::{self, Slice};
use crate::state::{Demo, Kind, SliceStatus};
use crate::store::{self, RunStore};
use crate::testing::{self, Scope, TestRunner};
use crate::timing::{self, Span, Usage, Work};
use crate::tour;
use crate::video;
use crate::workspace::{Setup, Workspace};

pub const WORKER_ARG: &str = "__worker";
pub const TRY_ARG: &str = "__try";
const TRY: &str = "try";
const TRY_SCRIPT: &str = "try-flow.sh";
const CHECK_POLL: Duration = Duration::from_millis(50);
const OUTPUT_TAIL_LINES: usize = 40;
const COMPLETION_ATTEMPTS: u32 = 2;
const SLICES_FILE: &str = "slices.toml";
const SLICE_PAUSE: &str = "slice";
const CHANGE: &str = "change";
const BASE: &str = "base";
const DEMO: &str = "demo";
const DEMO_BEFORE: &str = "demo-before";
const FLOWS_PATH: &str = ".ralph/flows";
const DIFFERENCES: &str = "differences";
const VERIFICATION: &str = "verification";
const TOUR: &str = "tour";
const PLAN_REVIEW: &str = "plan-review";
const FIX_FLOW: &str = "fix-flow";
const BASE_VAR: &str = "RALPH_BASE";
const TEST: &str = "test";
const TESTS: &str = "tests";
const MAP_TESTS: &str = "map-tests";
const TEST_MAP: &str = "test-map";
const TEST_MAP_FILE: &str = "test-map.json";
const MAPPED_TESTS: usize = 30;
const RUNNER_TRIES: usize = 3;
const SLOW_CHECK_SECS: u64 = 180;
const FIX_ENVIRONMENT: &str = "fix-environment";
const ENVIRONMENT_REPAIRS: usize = 2;
const SCRIPTS_PATH: &str = ".ralph/bin";
const TRIAGE: &str = "triage";
const REVIEW: &str = "review";
const ADDRESS_REVIEW: &str = "address-review";
const PR_DESCRIPTION: &str = "pr-description";
const MOCK_COMMIT: &str = "mock the proposal";
const NOTHING_TO_SHOW: &str = "nothing to show";
const DEMO_STOP: &str = "The demo";
const CHANGES: &str = "changes";
const ACCEPTED_FILE: &str = "accepted.json";
const SLUG_CHARS: usize = 40;
const SETUP: &str = "setup";
const ENVIRONMENT: &str = "environment";
const ENVIRONMENT_FILE: &str = "environment.toml";
const SETUP_ATTEMPTS: u32 = 3;
const SLICE_NAME_CHARS: usize = 60;
const KEPT_OUT: [&str; 3] = ["-body", "-questions", "-map"];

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
    phase: RefCell<String>,
    slice: Cell<Option<u32>>,
}

struct Clock {
    start_ms: u64,
    started: Instant,
}

impl Clock {
    fn start() -> Self {
        Self {
            start_ms: store::now_ms(),
            started: Instant::now(),
        }
    }
}

pub fn run(workspace: &Workspace, id: &RunId, runner: &dyn Runner) -> Result<()> {
    let worker = Worker {
        workspace,
        store: RunStore::for_repo(&workspace.repo),
        id,
        runner,
        cancel_seen: Cell::new(false),
        phase: RefCell::new(timing::START.to_owned()),
        slice: Cell::new(None),
    };
    let alive = worker.store.hold(id);
    let terminal = match worker.execute() {
        Ok(()) => Event::RunCompleted,
        Err(Stop::Cancelled) => Event::RunCancelled,
        Err(Stop::Failed(error)) => Event::RunFailed { error },
    };
    worker.clean_up();
    worker.sum_up();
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
    flows: bool,
    try_flow: Option<&'a str>,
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
            "flows": self.flows,
            "try_flow": self.try_flow,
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

struct Repair<'a> {
    fragments: &'a Fragments,
    profile: &'a Profile,
    workdir: &'a Path,
    allowed: bool,
}

impl<'a> Repair<'a> {
    fn of(brief: &Brief<'a>) -> Self {
        Self {
            fragments: brief.fragments,
            profile: brief.profile,
            workdir: brief.workdir,
            allowed: brief.phase != SETUP,
        }
    }
}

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
    environment: Option<EnvConfig>,
    publish: PublishConfig,
    normaliser: Normaliser,
    changed: bool,
    published: bool,
}

struct Checks<'a> {
    environment: Option<&'a EnvConfig>,
    normaliser: &'a Normaliser,
    wait: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct TestMap {
    state: String,
    step: String,
    tests: Vec<String>,
}

struct Written {
    environment: EnvConfig,
    commands: BTreeMap<String, String>,
    tests: Vec<TestRunner>,
}

struct Working {
    environment: EnvConfig,
    flows: Vec<Flow>,
    commands: BTreeMap<String, String>,
    checked: Vec<(String, String)>,
    tests: Vec<TestRunner>,
    tried: Vec<(TestRunner, String)>,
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

struct PullRequestDraft {
    title: String,
    body: String,
}

fn publish_targets<'a>(stack: &'a [Built], branch: &'a str, run_base: &'a str, start_branch: &'a str) -> Vec<Target<'a>> {
    if stack.is_empty() {
        return vec![Target {
            turn: None,
            artifact: PULL_REQUEST.to_owned(),
            branch,
            into: start_branch,
            base: run_base,
        }];
    }

    let total = stack.len();
    stack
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
        .collect()
}

impl Worker<'_> {
    fn execute(&self) -> std::result::Result<(), Stop> {
        let state = self.store.state(self.id)?;
        self.emit(Event::RunStarted)?;
        let Setup {
            profile,
            fragments,
            publish,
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
                self.timed(Work::Environment, "add the worktree", || {
                    git::add_worktree(&self.workspace.repo, &workdir, &branch)
                })?;
                copy_flows(&self.workspace.repo, &workdir).map_err(|error| Stop::Failed(format!("could not copy the flows: {error}")))?;
                copy_scripts(&self.workspace.repo, &workdir)
                    .map_err(|error| Stop::Failed(format!("could not copy the scripts: {error}")))?;
                self.emit(Event::WorktreeCreated {
                    path: workdir.clone(),
                    branch: branch.clone(),
                    base: base.clone(),
                })?;
                (workdir, branch, base)
            }
        };

        if let (Some(config), None) = (&environment, &state.setup) {
            let repair = Repair {
                fragments: &fragments,
                profile: &profile,
                workdir: &workdir,
                allowed: true,
            };
            self.prepare(&repair, config, CHANGE, &workdir)?;
        }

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
        if let (Some(feedback), None) = (&state.extension, &state.setup) {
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
            environment,
            publish,
            normaliser: Normaliser::new(&normalise).map_err(Stop::Failed)?,
            changed: false,
            published: !state.pull_requests.is_empty(),
        };
        if let Some(hint) = &state.setup {
            return self.setup_phase(&mut session, hint);
        }
        let build: Vec<Phase> = PHASES.into_iter().filter(|phase| phase.stage == Stage::Build).collect();
        let mut built = false;
        for phase in PHASES {
            if phase.stage == Stage::Build {
                if !built {
                    self.build_slices(&mut session, &build)?;
                    built = true;
                }
                continue;
            }
            let planned = state.extended && !built;
            if !planned && !state.done.iter().any(|done| done == phase.name) {
                self.run_phase(&mut session, &phase, None)?;
            }
        }
        let kept = differing_flows(&self.workspace.repo, &session.workdir);
        if !kept.is_empty() {
            copy_flows(&session.workdir, &self.workspace.repo)
                .map_err(|error| Stop::Failed(format!("could not keep the flows: {error}")))?;
            let names: Vec<String> = kept.iter().map(|path| path.to_string_lossy().into_owned()).collect();
            self.note(&format!("kept {} in your checkout for the next change", names.join(", ")))?;
        }
        self.keep_scripts(&session.workdir)?;
        Ok(())
    }

    fn keep_scripts(&self, workdir: &Path) -> std::result::Result<(), Stop> {
        let kept = differing_scripts(&self.workspace.repo, workdir);
        if kept.is_empty() {
            return Ok(());
        }
        copy_scripts(workdir, &self.workspace.repo).map_err(|error| Stop::Failed(format!("could not keep the scripts: {error}")))?;
        let names: Vec<String> = kept.iter().map(|path| path.to_string_lossy().into_owned()).collect();
        self.note(&format!("kept {} in your checkout for the next change", names.join(", ")))
    }

    fn changed_flows(&self, brief: &Brief<'_>) -> std::result::Result<Vec<PathBuf>, Stop> {
        let mut changed = git::changed_files(brief.workdir, brief.run_base, FLOWS_PATH)?;
        let unseen = differing_flows(&self.workspace.repo, brief.workdir);
        changed.extend(unseen.into_iter().filter(|path| !changed.contains(path)).collect::<Vec<_>>());
        Ok(changed)
    }

    fn setup_phase(&self, session: &mut Session, hint: &str) -> std::result::Result<(), Stop> {
        self.emit(Event::PhaseStarted {
            phase: SETUP.to_owned(),
            kind: SETUP.to_owned(),
        })?;
        self.enter(SETUP);
        let path = self.artifact_file(ENVIRONMENT_FILE);
        let current = session
            .environment
            .as_ref()
            .and_then(|environment| toml::to_string(environment).ok());
        let mut feedback: Option<String> = None;
        let mut tries = 0;
        let working = loop {
            let context = json!({
                "profile": session.profile,
                "hint": hint,
                "current": current,
                "artifact_path": path,
                "feedback": feedback,
            });
            self.run_agent(SETUP, &session.fragments.render(SETUP, &context)?, &session.workdir, Some(&path))?;
            let working = match self.try_environment(session, &path)? {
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
                break working;
            }
            let mut content = vec!["Ralph started your app like this, and it worked:".to_owned(), String::new()];
            content.extend(working.environment.describe().into_iter().map(|line| match line.split_once(": ") {
                Some((name, value)) => format!("- {name}: `{value}`"),
                None => format!("- {line}"),
            }));
            if !working.checked.is_empty() {
                content.extend([
                    String::new(),
                    "Checks every change has to pass, which pass now:".to_owned(),
                    String::new(),
                ]);
                content.extend(working.checked.iter().map(|(name, command)| format!("- {name}: `{command}`")));
            }
            if !working.tried.is_empty() {
                content.extend([
                    String::new(),
                    "Tests. Ralph runs the ones a change wrote and the existing ones found to exercise it, never the whole suite. Each ran one test file here:"
                        .to_owned(),
                    String::new(),
                ]);
                content.extend(
                    working
                        .tried
                        .iter()
                        .map(|(runner, file)| format!("- {}: `{}` (ran {file})", runner.name, runner.run)),
                );
            }
            if !working.flows.is_empty() {
                content.extend([String::new(), "Starter flows, which all passed:".to_owned(), String::new()]);
                content.extend(working.flows.iter().map(|flow| format!("- {}", flow.summary())));
            }
            content.extend([
                String::new(),
                "Approve and Ralph saves this in `.ralph/`, so every change can use it.".to_owned(),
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
                    break working;
                }
            }
        };
        let Working {
            environment,
            flows,
            commands: written,
            tests,
            ..
        } = working;

        let repo = &self.workspace.repo;
        let config_path = config::config_path(repo);
        let existing = std::fs::read_to_string(&config_path).unwrap_or_default();
        let merged = with_section(
            &existing,
            "env",
            &toml::to_string(&environment).map_err(|error| Stop::Failed(error.to_string()))?,
        );
        let mut commands = toml::from_str::<RepoConfig>(&existing)
            .map(|config| config.commands)
            .unwrap_or_default();
        let chosen = !tests.is_empty() || written.contains_key(TEST);
        commands.extend(written);
        if !tests.is_empty() {
            commands.remove(TEST);
        }
        let merged = if commands.is_empty() {
            without_tables(&merged, "commands")
        } else {
            let body = toml::to_string(&commands).map_err(|error| Stop::Failed(error.to_string()))?;
            with_section(&merged, "commands", &body)
        };
        let merged = if chosen { without_tables(&merged, TESTS) } else { merged };
        let merged = if tests.is_empty() {
            merged
        } else {
            let body = toml::to_string(&BTreeMap::from([(TESTS, &tests)])).map_err(|error| Stop::Failed(error.to_string()))?;
            format!("{}\n\n{}\n", merged.trim_end(), body.trim_end())
        };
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
        copy_scripts(&session.workdir, repo)?;
        self.emit(Event::EnvironmentSaved {
            flows: flows.into_iter().map(|flow| flow.name).collect(),
        })?;
        Ok(self.emit(Event::PhaseCompleted { phase: SETUP.to_owned() })?)
    }

    fn try_environment(&self, session: &Session, written: &Path) -> std::result::Result<std::result::Result<Working, String>, Stop> {
        let Ok(text) = std::fs::read_to_string(written) else {
            return Ok(Err(format!("Nothing was written to {}.", written.display())));
        };
        let Written {
            environment,
            commands,
            tests,
        } = match written_setup(&text) {
            Ok(written) => written,
            Err(problem) => return Ok(Err(format!("What you wrote is not a valid environment: {problem}"))),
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
            flows: true,
            try_flow: None,
            turn: None,
        };
        let checks = Checks {
            environment: Some(&environment),
            normaliser: &session.normaliser,
            wait: false,
        };
        if let Some(prepare) = &environment.prepare {
            self.note(&format!("preparing the worktree: {prepare}"))?;
            if let Err(problem) = self.shell_step(prepare, &session.workdir, "prepare-change.log")? {
                return Ok(Err(problem));
            }
        }
        let mut replayed = self.replay_flows(&brief, &flows, &checks, CHANGE, &session.workdir);
        let mut every: BTreeMap<&String, &String> = BTreeMap::new();
        every.extend(session.profile.commands.iter().map(|(name, command)| (name, &command.run)));
        every.extend(&commands);
        every.retain(|name, command| !command.trim().is_empty() && (*name != TEST || tests.is_empty()));
        let tracked = git::tracked_files(&session.workdir)?;
        let mut checked = Vec::new();
        for (name, command) in every {
            if replayed.is_err() {
                break;
            }
            let run = match testing::applies_to(command, &tracked) {
                None => command.clone(),
                Some(files) => {
                    let Some(file) = files.get(files.len() / 2) else {
                        continue;
                    };
                    match testing::scope(command, std::slice::from_ref(*file), &|_| true) {
                        Scope::Files(run) => run,
                        _ => continue,
                    }
                }
            };
            self.note(&format!("trying the {name} check: {run}"))?;
            let clock = Clock::start();
            let tried = try_command(&run, &session.workdir, &session.base)?;
            let took = clock.started.elapsed().as_secs();
            self.spent(Work::Check, &format!("try {name}"), &clock, tried.is_ok(), None);
            if let Err(said) = tried {
                replayed = Err(Stop::Failed(format!(
                    "The {name} check, `{run}`, fails on a fresh worktree with nothing changed {said}\n\nWrite a `{name}` command under `[commands]` that passes here, or `{name} = \"\"` if this repository has no such check."
                )));
            } else if took > SLOW_CHECK_SECS {
                replayed = Err(Stop::Failed(format!(
                    "The {name} check, `{run}`, took {took} seconds on a fresh worktree. It runs after every step of a change, so write a `{name}` command under `[commands]` that checks only the files a change touched, with `{{files}}`."
                )));
            } else {
                checked.push((name.clone(), command.clone()));
            }
        }
        let runners = if !tests.is_empty() || commands.contains_key(TEST) {
            &tests
        } else {
            &session.profile.tests
        };
        let mut tried = Vec::new();
        if replayed.is_ok() {
            match self.try_runners(runners, !tests.is_empty(), session)? {
                Ok(ran) => tried = ran,
                Err(problem) => replayed = Err(Stop::Failed(problem)),
            }
        }
        if let Some(cleanup) = &environment.cleanup {
            let _ = self.shell_step(cleanup, &session.workdir, "cleanup-change.log")?;
        }
        let failed = match replayed {
            Ok(replayed) => replayed
                .iter()
                .find_map(|replayed| replayed.failure(SETUP))
                .map(|failure| failure.message),
            Err(Stop::Failed(problem)) => Some(problem),
            Err(stop) => return Err(stop),
        };
        let working = Working {
            environment,
            flows,
            commands,
            checked,
            tests,
            tried,
        };
        Ok(failed.map_or(Ok(working), Err))
    }

    fn try_runners(
        &self,
        runners: &[TestRunner],
        written: bool,
        session: &Session,
    ) -> std::result::Result<std::result::Result<Vec<(TestRunner, String)>, String>, Stop> {
        let dir = &session.workdir;
        let size = |file: &PathBuf| std::fs::metadata(dir.join(file)).map_or(0, |found| found.len());
        let tracked = git::tracked_files(dir)?;
        let mut ran = Vec::new();
        for runner in runners {
            let mut tests: Vec<&PathBuf> = tracked.iter().filter(|file| runner.is_test(file) && size(file) > 0).collect();
            tests.sort_by_key(|file| size(file));
            if tests.is_empty() && written {
                return Ok(Err(format!(
                    "The test runner {}: no file in this repository matches its `files` ({}).",
                    runner.name,
                    runner.files.join(", ")
                )));
            }
            let named = runner.example.as_ref().map(PathBuf::from);
            if let Some(example) = named.as_ref().filter(|example| !tests.contains(example)) {
                return Ok(Err(format!(
                    "The test runner {}: its `example`, {}, is not one of its test files.",
                    runner.name,
                    example.display()
                )));
            }
            let middle = tests.len() / 2;
            let candidates: Vec<&PathBuf> = match &named {
                Some(example) => vec![example],
                None => tests.into_iter().skip(middle).take(RUNNER_TRIES).collect(),
            };
            let mut failed = None;
            for test in candidates {
                let test = test.to_string_lossy().into_owned();
                let command = runner.command(std::slice::from_ref(&test), &|file| dir.join(file).exists());
                self.note(&format!("trying {} on one test file: {command}", runner.name))?;
                let clock = Clock::start();
                let tried = try_command(&command, dir, &session.base)?;
                self.spent(Work::Check, &format!("try {}", runner.name), &clock, tried.is_ok(), None);
                match tried {
                    Ok(()) => {
                        failed = None;
                        ran.push((runner.clone(), test));
                        break;
                    }
                    Err(said) => failed = Some(format!("`{command}` fails on a fresh worktree with nothing changed {said}")),
                }
            }
            if let Some(failed) = failed {
                let advice = if written {
                    ""
                } else {
                    "\n\nRalph detected this runner itself. Write a `[[tests]]` entry for it that works here."
                };
                return Ok(Err(format!("The test runner {}: {failed}{advice}", runner.name)));
            }
        }
        Ok(Ok(ran))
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
            self.slice.set(Some(index));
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
            self.slice.set(None);
            self.emit(Event::SliceCompleted { index })?;
        }
        Ok(())
    }

    fn run_phase(&self, session: &mut Session, phase: &Phase, turn: Option<&SliceTurn<'_>>) -> std::result::Result<(), Stop> {
        if self.cancelled() {
            return Err(Stop::Cancelled);
        }
        self.emit(Event::PhaseStarted {
            phase: phase.name.to_owned(),
            kind: phase.kind.label().to_owned(),
        })?;
        self.enter(phase.name);
        let auto = session.auto;
        let brief = Brief {
            prompt: &session.prompt,
            profile: &session.profile,
            fragments: &session.fragments,
            phase: phase.name,
            workdir: &session.workdir,
            base: turn.map_or(&session.base, |turn| &turn.base),
            run_base: &session.base,
            branch: &session.branch,
            flows: session.environment.is_some() || flow::flows_dir(&session.workdir).is_dir(),
            try_flow: None,
            turn,
        };
        let artifacts = &mut session.artifacts;
        let before = git::snapshot(brief.workdir)?;
        match &phase.kind {
            PhaseKind::Agent { prompt } => self.produce(&brief, prompt, None, None, artifacts).map(drop)?,
            PhaseKind::Review => self.review_phase(&brief, artifacts)?,
            PhaseKind::Proposal => self.proposal_phase(&brief, !auto, session.environment.as_ref(), artifacts)?,
            PhaseKind::Plan => session.slices = self.plan_phase(&brief, !auto, artifacts)?,
            PhaseKind::Publish => self.publish_phase(
                &brief,
                &session.publish,
                &session.stack,
                session.start_branch.as_deref(),
                session.published,
                artifacts,
            )?,
            PhaseKind::Gate(gate) if gate.when_changed && !session.changed => self.note("skipped: the phase before changed nothing")?,
            PhaseKind::Gate(gate) => self.until_passing(&brief, gate.fix, artifacts, || self.run_checks(&brief, gate, artifacts))?,
            PhaseKind::Result => {
                let checks = Checks {
                    environment: session.environment.as_ref(),
                    normaliser: &session.normaliser,
                    wait: !auto,
                };
                self.verify_phase(&brief, &checks, artifacts)?
            }
        }
        if !matches!(phase.kind, PhaseKind::Gate(_)) {
            session.changed = git::snapshot(&session.workdir)? != before;
        }
        self.emit(Event::PhaseCompleted {
            phase: phase.name.to_owned(),
        })?;
        self.enter(timing::BETWEEN);
        Ok(())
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
        self.run_agent(
            fragment,
            &brief.fragments.render(fragment, &context)?,
            brief.workdir,
            path.as_deref(),
        )?;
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
        self.timed(Work::Wait, "your reply", || self.heard(mark, wanted))
    }

    fn heard(&self, mark: usize, wanted: fn(&Control) -> bool) -> std::result::Result<Control, Stop> {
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

    fn run_agent(&self, step: &str, prompt: &str, workdir: &Path, artifact: Option<&Path>) -> std::result::Result<(), Stop> {
        loop {
            let heard = self.steers();
            let prompt = with_notes(prompt, &self.store.state(self.id)?.notes);
            let mut emit = |text: String| {
                let _ = self.store.append(self.id, Event::Output { text });
            };
            let mut interrupted = || self.cancelled() || self.steers() > heard;
            let mut used = None;
            let mut usage = |spent: Usage| used = Some(spent);
            let mut context = RunContext {
                workdir,
                artifact,
                emit: &mut emit,
                cancelled: &mut interrupted,
                usage: &mut usage,
            };
            let clock = Clock::start();
            let ran = self.runner.run(&prompt, &mut context);
            self.spent(Work::Agent, step, &clock, ran.is_ok(), used);
            match ran {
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

    fn draft_slices(&self, brief: &Brief<'_>, artifacts: &mut Artifacts) -> std::result::Result<Vec<Slice>, Stop> {
        let mut feedback: Option<String> = None;
        let mut completions = 0;
        loop {
            let written = self
                .produce(brief, SLICES, Some(SLICES_FILE), feedback.as_deref(), artifacts)?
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

    fn plan_phase(&self, brief: &Brief<'_>, approve: bool, artifacts: &mut Artifacts) -> std::result::Result<Vec<Slice>, Stop> {
        let phase = brief.phase;
        let mut feedback: Option<String> = None;
        loop {
            let mut written = self
                .produce(brief, DESIGN, Some(DESIGN), feedback.as_deref(), artifacts)?
                .unwrap_or_default();
            artifacts.insert(DESIGN.to_owned(), written.clone());
            let findings = self
                .produce(brief, PLAN_REVIEW, Some(PLAN_REVIEW), None, artifacts)?
                .unwrap_or_default();
            if !findings.trim().is_empty() {
                self.note("a reviewer asked for changes to the plan; sending it back")?;
                let asked = format!(
                    "A reviewer read the plan for code quality and asked for these changes:\n\n{}",
                    findings.trim()
                );
                written = self
                    .produce(brief, DESIGN, Some(DESIGN), Some(&asked), artifacts)?
                    .unwrap_or_default();
                artifacts.insert(DESIGN.to_owned(), written.clone());
            }
            let slices = self.draft_slices(brief, artifacts)?;
            if approve {
                let content = format!("{}\n\n## The pull requests\n\n{}", written.trim(), slice::describe(&slices));
                if let Some(text) = self.ask(phase, DESIGN, content)? {
                    feedback = Some(text);
                    continue;
                }
                self.emit(Event::Approved {
                    phase: phase.to_owned(),
                    artifact: DESIGN.to_owned(),
                })?;
            }
            self.emit(Event::SlicesPlanned {
                phase: phase.to_owned(),
                slices: slices.clone(),
            })?;
            return Ok(slices);
        }
    }

    fn proposal_phase(
        &self,
        brief: &Brief<'_>,
        approve: bool,
        environment: Option<&EnvConfig>,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<(), Stop> {
        let branch = format!("{}-proposal", brief.branch);
        if git::has_branch(brief.workdir, &branch) {
            git::switch(brief.workdir, &branch)?;
        } else {
            git::switch_to_new_branch(brief.workdir, &branch)?;
        }
        let built = self.mock_proposal(brief, &branch, approve, environment, artifacts);
        git::switch_back(brief.workdir, brief.branch)?;
        let flows = built?;
        if flows.is_empty() {
            return Ok(());
        }
        for path in &flows {
            if let Ok(text) = git::show(brief.workdir, &branch, path) {
                let file = brief.workdir.join(path);
                std::fs::write(&file, format!("{text}\n")).map_err(|error| Stop::Failed(format!("{}: {error}", file.display())))?;
            }
        }
        self.note(&format!("kept {} for the real change to pass", flows.join(", ")))
    }

    fn mock_proposal(
        &self,
        brief: &Brief<'_>,
        branch: &str,
        approve: bool,
        environment: Option<&EnvConfig>,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<Vec<String>, Stop> {
        let running = match environment {
            Some(config) => Some(self.start_environment(brief, config, CHANGE, brief.workdir)?),
            None => None,
        };
        let script = self.try_script(running.as_ref(), environment)?;
        let brief = &Brief {
            try_flow: Some(script.as_str()),
            ..*brief
        };
        let mut feedback: Option<String> = None;
        let mut repairs = 0;
        loop {
            let written = self
                .produce(brief, PROTOTYPE, Some(PROTOTYPE), feedback.as_deref(), artifacts)?
                .unwrap_or_default();
            let (kind, notes) = Kind::read(&written);
            let notes = notes.to_owned();
            if kind == Kind::Fix {
                if !git::diff_since(brief.workdir, brief.run_base)?.trim().is_empty() {
                    self.note("undid the code the proposal changed: a fix is first shown on the code as it is")?;
                }
                git::restore(brief.workdir, brief.run_base)?;
            } else {
                git::commit_everything(brief.workdir, MOCK_COMMIT)?;
            }
            if notes.trim_start().to_lowercase().starts_with(NOTHING_TO_SHOW) {
                self.note(notes.trim())?;
                return Ok(Vec::new());
            }
            let written: Vec<String> = self
                .changed_flows(brief)?
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            let mut flows = flow::load_all(brief.workdir)?;
            flows.retain(|flow| {
                written
                    .iter()
                    .any(|path| Path::new(path).file_stem().is_some_and(|stem| stem.to_string_lossy() == flow.name))
            });
            if let (Some(running), Some(config)) = (&running, environment) {
                self.timed(Work::Environment, "seed", || running.seed(config))
                    .map_err(Stop::Failed)?;
            }
            let recorded = self.record_on(running.as_ref(), &flows, PROTOTYPE, brief.workdir)?;
            let broken = recorded
                .iter()
                .find_map(|(demo, failure)| failure.as_ref().map(|failure| (demo.flow.clone(), failure)));
            if let Some((flow, failure)) = broken.filter(|_| repairs < COMPLETION_ATTEMPTS) {
                repairs += 1;
                self.note(&format!(
                    "the flow {flow} stopped at step {}, {}: {}; sending it back",
                    failure.step, failure.description, failure.message
                ))?;
                let (on, fix) = match kind {
                    Kind::Feature => ("against the mock", "Fix the mock or the flow so the whole flow passes."),
                    Kind::Fix => (
                        "on the code as it is",
                        "Fix the flow so that all of it passes while the problem is still there: wait for what is on the page both before and after the fix, never for the wrong value itself.",
                    ),
                };
                feedback = Some(format!(
                    "Ralph replayed the flow {flow} {on} and it stopped at step {}, {}: {}. {fix}",
                    failure.step, failure.description, failure.message
                ));
                continue;
            }
            let demos: Vec<Demo> = recorded.into_iter().map(|(demo, _)| demo).collect();
            let (kept, unrecorded) = match kind {
                Kind::Feature => (
                    format!("The mock's code is on the branch {branch}."),
                    format!("Nothing was recorded. The mock is on the branch `{branch}`."),
                ),
                Kind::Fix => (
                    "No code was changed for this: the recording shows the problem on the code as it is.".to_owned(),
                    "Nothing was recorded.".to_owned(),
                ),
            };
            artifacts.insert(PROTOTYPE.to_owned(), format!("{}\n\n{kept}", notes.trim()));
            let content = if demos.is_empty() {
                format!("{}\n\n{unrecorded}", notes.trim())
            } else {
                notes.trim().to_owned()
            };
            self.emit(Event::ProposalMocked {
                phase: brief.phase.to_owned(),
                branch: branch.to_owned(),
                notes: notes.clone(),
                demos,
                kind,
            })?;
            if !approve {
                return Ok(written);
            }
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

    fn review_phase(&self, brief: &Brief<'_>, artifacts: &mut Artifacts) -> std::result::Result<(), Stop> {
        let report = format!("{}-findings", brief.phase);
        for round in 1..=REVIEW_ROUNDS {
            let _ = std::fs::remove_file(self.artifact_file(&report));
            let reviewed = self.reading(brief.workdir, "the reviewer", || {
                self.produce(brief, REVIEW, Some(&report), None, artifacts)
            })?;
            let content = reviewed.unwrap_or_default();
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
            self.run_agent(
                ADDRESS_REVIEW,
                &brief.fragments.render(ADDRESS_REVIEW, &context)?,
                brief.workdir,
                None,
            )?;
        }
        self.note("review rounds used up; the last fixes were not reviewed again")
    }

    fn approve_pull_requests(
        &self,
        brief: &Brief<'_>,
        targets: &[Target<'_>],
        demos: &[Demo],
        publish: &PublishConfig,
        program: &str,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<Option<Vec<PullRequestDraft>>, Stop> {
        let mut feedback: Option<String> = None;
        loop {
            let mut drafts = Vec::with_capacity(targets.len());
            for target in targets {
                let brief = Brief {
                    base: target.base,
                    branch: target.branch,
                    turn: target.turn.as_ref(),
                    ..*brief
                };
                let written = self.produce(&brief, PR_DESCRIPTION, Some(&target.artifact), feedback.as_deref(), artifacts)?;
                let written = written.unwrap_or_default();
                artifacts.insert(target.artifact.clone(), written.clone());
                let (title, body) = written.trim().split_once('\n').unwrap_or((written.trim(), ""));
                let title = title.trim_start_matches('#').trim().to_owned();
                if title.is_empty() {
                    return Err(Stop::Failed(format!(
                        "{}: the description for {} has no title",
                        brief.phase, target.branch
                    )));
                }
                drafts.push(PullRequestDraft {
                    title,
                    body: body.trim().to_owned(),
                });
            }
            let mut listed: Vec<String> = targets
                .iter()
                .zip(&drafts)
                .map(|(target, draft)| format!("{} into {}\n\n{}\n\n{}", target.branch, target.into, draft.title, draft.body))
                .collect();
            listed.extend(demo_plan(demos, publish.demo_upload.as_deref()));
            self.note(&format!(
                "approving will push {} to {} and run {program}",
                plural(targets.len(), "branch", "branches"),
                publish.remote
            ))?;
            let mark = self.store.controls(self.id)?.len();
            self.emit(Event::ApprovalRequested {
                phase: brief.phase.to_owned(),
                artifact: PULL_REQUEST.to_owned(),
                content: listed.join("\n\n---\n\n"),
            })?;
            match self.reply(mark, |control| {
                matches!(control, Control::Approve | Control::Skip | Control::Revise { .. })
            })? {
                Control::Revise { feedback: text } => {
                    self.emit(Event::RevisionRequested {
                        phase: brief.phase.to_owned(),
                        feedback: text.clone(),
                    })?;
                    feedback = Some(text);
                }
                Control::Skip => return Ok(None),
                _ => {
                    self.emit(Event::Approved {
                        phase: brief.phase.to_owned(),
                        artifact: PULL_REQUEST.to_owned(),
                    })?;
                    return Ok(Some(drafts));
                }
            }
        }
    }

    fn publish_phase(
        &self,
        brief: &Brief<'_>,
        publish: &PublishConfig,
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
            self.timed(Work::Publish, "push", || git::push(brief.workdir, remote, brief.branch))?;
            return self.note(&format!("pushed {} to {remote}; its pull request is already open", brief.branch));
        }
        if !stack.is_empty() && stack.iter().all(|built| built.published) {
            return self.note("skipped: every slice already has a pull request");
        }

        let demos = self.store.state(self.id)?.demos;
        let targets = publish_targets(stack, brief.branch, brief.run_base, start_branch);

        let Some(drafts) = self.approve_pull_requests(brief, &targets, &demos, publish, program, artifacts)? else {
            return self.note("not published: the branches are ready in this repository");
        };

        let mut log = String::new();
        let shown = self.demo_section(&demos, publish.demo_upload.as_deref(), brief.workdir)?;
        for (position, (target, draft)) in targets.iter().zip(&drafts).enumerate() {
            let body_file = self.artifact_file(&format!("{}-body", target.artifact));
            let demo = shown.as_deref().filter(|_| position + 1 == targets.len()).unwrap_or_default();
            std::fs::write(&body_file, format!("{}\n{demo}", draft.body))?;
            self.timed(Work::Publish, "push", || git::push(brief.workdir, remote, target.branch))?;
            self.note(&format!("pushed {} to {remote}", target.branch))?;
            let fill = |arg: &String| {
                arg.replace("{title}", &draft.title)
                    .replace("{body_file}", &body_file.to_string_lossy())
                    .replace("{branch}", target.branch)
                    .replace("{base}", target.into)
            };
            let opened = self.timed(Work::Publish, "open the pull request", || {
                Command::new(program)
                    .args(args.iter().map(fill))
                    .current_dir(brief.workdir)
                    .stdin(Stdio::null())
                    .output()
            });
            let ran = opened.map_err(|error| Stop::Failed(format!("{phase}: could not start {program}: {error}")))?;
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
            let after = self.shared(demo, false, upload, workdir)?;
            let before = match &demo.before {
                Some(before) => self.shared(before, true, upload, workdir)?,
                None => Vec::new(),
            };
            let labelled = |label: &str, parts: &[String]| (!parts.is_empty()).then(|| format!("**{label}**\n\n{}", parts.join("\n\n")));
            let shown = if before.is_empty() {
                after.join("\n\n")
            } else {
                let pair: Vec<String> = labelled("Before", &before).into_iter().chain(labelled("After", &after)).collect();
                pair.join("\n\n")
            };
            if !shown.is_empty() {
                sections.push(format!("### {}\n\n{shown}", demo.flow));
            }
        }
        Ok((!sections.is_empty()).then(|| format!("\n## Demo\n\n{}\n", sections.join("\n\n"))))
    }

    fn shared(&self, demo: &Demo, before: bool, upload: Option<&[String]>, workdir: &Path) -> std::result::Result<Vec<String>, Stop> {
        let mut parts = Vec::new();
        let named = if before {
            format!("{} before the change", demo.flow)
        } else {
            demo.flow.clone()
        };
        if let (Some(file), Some((program, args))) = (demo.shareable(), upload.and_then(<[String]>::split_first)) {
            let place = file.to_string_lossy();
            let ran = self.timed(Work::Publish, &format!("upload the demo of {named}"), || {
                Command::new(program)
                    .args(args.iter().map(|arg| arg.replace("{file}", &place)))
                    .current_dir(workdir)
                    .stdin(Stdio::null())
                    .output()
            });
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
                        before,
                    })?;
                    let picture = file.extension().is_some_and(|extension| extension == "png");
                    parts.push(if picture { format!("![{named}]({url})") } else { url.to_owned() });
                }
                _ => self.note(&format!(
                    "the demo of {named} was not uploaded: {program} failed or printed no link"
                ))?,
            }
        }
        if let Some(transcript) = demo.transcript.as_ref().and_then(|path| std::fs::read_to_string(path).ok()) {
            parts.push(format!("```text\n{}\n```", process::tail(&transcript, OUTPUT_TAIL_LINES)));
        }
        Ok(parts)
    }

    fn until_passing(
        &self,
        brief: &Brief<'_>,
        fix: &str,
        artifacts: &Artifacts,
        mut check: impl FnMut() -> std::result::Result<Option<Failure>, Stop>,
    ) -> std::result::Result<(), Stop> {
        let mut attempt = 0;
        loop {
            let Some(failure) = check()? else {
                return Ok(());
            };
            if attempt == ATTEMPTS {
                return Err(Stop::Failed(failure.message));
            }
            attempt += 1;
            self.emit(Event::RecoveryStarted {
                phase: brief.phase.to_owned(),
                command: failure.command.clone(),
                attempt,
                attempts: ATTEMPTS,
            })?;
            let context = brief.context(artifacts, None, None, Some(&failure));
            self.run_agent(fix, &brief.fragments.render(fix, &context)?, brief.workdir, None)?;
        }
    }

    fn verify_phase(&self, brief: &Brief<'_>, checks: &Checks<'_>, artifacts: &mut Artifacts) -> std::result::Result<(), Stop> {
        if flow::load_all(brief.workdir)?.is_empty() {
            self.note("skipped: there are no flows in .ralph/flows")?;
            return self.tour_alone(brief, checks, artifacts);
        }
        let base_dir = self.store.artifact_path(self.id, BASE);
        let verified = self.verify_change(brief, checks, &base_dir, artifacts);
        if base_dir.exists() {
            if let Some(cleanup) = checks.environment.and_then(|config| config.cleanup.as_ref()) {
                let _ = self.shell_step(cleanup, &base_dir, "cleanup-base.log");
            }
            git::remove_worktree(&self.workspace.repo, &base_dir);
        }
        verified
    }

    fn verify_change(
        &self,
        brief: &Brief<'_>,
        checks: &Checks<'_>,
        base_dir: &Path,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<(), Stop> {
        let phase = brief.phase;
        let accepted_path = store::state_dir(&self.workspace.repo).join(ACCEPTED_FILE);
        let mut before: Option<(Vec<Flow>, Vec<Replayed>)> = None;
        let mut shown_before: Option<(Vec<Flow>, Vec<Demo>)> = None;
        let mut attempt = 0;
        loop {
            let mut after = Vec::new();
            self.until_passing(brief, FIX_FLOW, artifacts, || {
                let flows = flow::load_all(brief.workdir)?;
                after = self.replay_flows(brief, &flows, checks, CHANGE, brief.workdir)?;
                Ok(after.iter().find_map(|replayed| replayed.failure(phase)))
            })?;
            let flows = flow::load_all(brief.workdir)?;
            if before.as_ref().is_none_or(|(known, _)| *known != flows) {
                if !base_dir.exists() {
                    git::add_detached_worktree(&self.workspace.repo, base_dir, brief.run_base)?;
                    if let Some(config) = checks.environment {
                        self.prepare(&Repair::of(brief), config, BASE, base_dir)?;
                    }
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
            let sorted = self.sort_differences(brief, &new, artifacts)?;
            found.extend(sorted.iter().cloned());
            self.emit(Event::DifferencesFound {
                phase: phase.to_owned(),
                differences: found,
            })?;
            let reviewing = checks.wait;
            let demos = self.demo_phase(brief, checks.environment, base_dir, &mut shown_before)?;
            let toured = if reviewing { self.tour(brief, artifacts)? } else { None };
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
                if attempt == ATTEMPTS {
                    return Err(Stop::Failed(format!(
                        "{phase}: possible regression in {}\n{report}",
                        doubtful.join(", ")
                    )));
                }
                attempt += 1;
                None
            };
            let context = brief.context(artifacts, None, feedback.as_deref(), None);
            self.run_agent(FIX_FLOW, &brief.fragments.render(FIX_FLOW, &context)?, brief.workdir, None)?;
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

    fn tour_alone(&self, brief: &Brief<'_>, checks: &Checks<'_>, artifacts: &mut Artifacts) -> std::result::Result<(), Stop> {
        let phase = brief.phase;
        if !checks.wait {
            return Ok(());
        }
        while let Some(toured) = self.tour(brief, artifacts)? {
            let Some(feedback) = self.ask(phase, TOUR, toured.render(tour::NO_FLOWS))? else {
                return Ok(self.emit(Event::Approved {
                    phase: phase.to_owned(),
                    artifact: TOUR.to_owned(),
                })?);
            };
            let context = brief.context(artifacts, None, Some(&feedback), None);
            self.run_agent(FIX_FLOW, &brief.fragments.render(FIX_FLOW, &context)?, brief.workdir, None)?;
        }
        Ok(())
    }

    fn tour(&self, brief: &Brief<'_>, artifacts: &mut Artifacts) -> std::result::Result<Option<tour::Tour>, Stop> {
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
                .produce(brief, TOUR, Some(TOUR), feedback.as_deref(), artifacts)?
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
        if differences.is_empty() {
            return Ok(unsorted());
        }
        let mut feedback: Option<String> = None;
        for completion in 0..=COMPLETION_ATTEMPTS {
            let written = self
                .produce(brief, TRIAGE, Some(VERIFICATION), feedback.as_deref(), artifacts)?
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
            Some(config) => Some(self.start_environment(brief, config, name, dir)?),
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
            let clock = Clock::start();
            let mut replay = if name == CHANGE {
                flow::replay(flow, &target, &chrome::Installed)
            } else {
                flow::replay_past_failures(flow, &target, &chrome::Installed)
            };
            let what = format!("replay {} on the {name}", flow.name);
            self.spent(Work::Flow, &what, &clock, replay.failure.is_none(), None);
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

    fn demo_phase(
        &self,
        brief: &Brief<'_>,
        environment: Option<&EnvConfig>,
        base_dir: &Path,
        shown_before: &mut Option<(Vec<Flow>, Vec<Demo>)>,
    ) -> std::result::Result<Vec<Demo>, Stop> {
        let changed = self.changed_flows(brief)?;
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
        if shown_before.as_ref().is_none_or(|(known, _)| *known != flows) {
            let recorded = self.record(brief, environment, &flows, DEMO_BEFORE, BASE, base_dir)?;
            *shown_before = Some((flows.clone(), recorded.into_iter().map(|(demo, _)| demo).collect()));
        }
        let before = shown_before.as_ref().map(|(_, demos)| demos.as_slice()).unwrap_or_default();
        let mut demos = Vec::new();
        for (mut demo, failure) in self.record(brief, environment, &flows, DEMO, CHANGE, brief.workdir)? {
            let earlier = before
                .iter()
                .find(|before| before.flow == demo.flow && before.shows_something() && !before.shows_the_same_as(&demo));
            demo.before = earlier.cloned().map(Box::new);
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
        brief: &Brief<'_>,
        environment: Option<&EnvConfig>,
        flows: &[Flow],
        folder: &str,
        target: &str,
        workdir: &Path,
    ) -> std::result::Result<Vec<(Demo, Option<flow::StepFailure>)>, Stop> {
        if flows.is_empty() {
            return Ok(Vec::new());
        }
        let running = match environment {
            Some(config) => Some(self.start_environment(brief, config, target, workdir)?),
            None => None,
        };
        self.record_on(running.as_ref(), flows, folder, workdir)
    }

    fn record_on(
        &self,
        running: Option<&environment::Running>,
        flows: &[Flow],
        folder: &str,
        workdir: &Path,
    ) -> std::result::Result<Vec<(Demo, Option<flow::StepFailure>)>, Stop> {
        let target = flow::Target {
            url: running.and_then(|running| running.url.as_deref()),
            dir: workdir,
            vars: running.map(environment::Running::vars).unwrap_or_default(),
        };
        let mut recorded = Vec::new();
        for flow in flows {
            if self.cancelled() {
                return Err(Stop::Cancelled);
            }
            let dir = self.store.artifact_path(self.id, folder).join(&flow.name);
            let _ = std::fs::remove_dir_all(&dir);
            let clock = Clock::start();
            let recording = flow::record(flow, &target, &chrome::Installed, &dir);
            let what = format!("record {} for the {folder}", flow.name);
            self.spent(Work::Flow, &what, &clock, recording.replay.failure.is_none(), None);
            let video = match &recording.frames {
                Some(frames) => {
                    let file = dir.join(format!("{}.mp4", flow.name));
                    let made = self.timed(Work::Video, &flow.name, || video::assemble(frames, &file, video::ENCODER));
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
                before: None,
            };
            recorded.push((demo, recording.replay.failure));
        }
        Ok(recorded)
    }

    fn try_script(&self, running: Option<&environment::Running>, config: Option<&EnvConfig>) -> std::result::Result<String, Stop> {
        let quoted = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
        let exe = std::env::current_exe()?;
        let folder = self.store.artifact_path(self.id, TRY);
        let mut vars = running.map(environment::Running::vars).unwrap_or_default();
        vars.push((flow::TRY_DIR_VAR.to_owned(), folder.to_string_lossy().into_owned()));
        if let Some(seed) = config.and_then(|config| config.seed.as_ref()) {
            vars.push((flow::SEED_VAR.to_owned(), seed.clone()));
        }
        let set: Vec<String> = vars.iter().map(|(name, value)| format!("{name}={}", quoted(value))).collect();
        let script = self.store.artifact_path(self.id, TRY_SCRIPT);
        let text = format!(
            "#!/bin/sh\n{} exec {} {TRY_ARG} \"$@\"\n",
            set.join(" "),
            quoted(&exe.to_string_lossy())
        );
        std::fs::write(&script, text)?;
        Ok(format!("sh {}", quoted(&script.to_string_lossy())))
    }

    fn start_environment(
        &self,
        brief: &Brief<'_>,
        config: &EnvConfig,
        name: &str,
        dir: &Path,
    ) -> std::result::Result<environment::Running, Stop> {
        let log = self.store.artifact_path(self.id, &format!("env-{name}.log"));
        let step = format!("start the {name} environment");
        self.repairing(&Repair::of(brief), config, &step, dir, || {
            self.note(&format!("starting the {name} environment: {}", config.up))?;
            let what = format!("start the {name} environment");
            let running = self.timed(Work::Environment, &what, || {
                environment::start(config, name, dir, &log, &mut || self.cancelled())
            });
            if self.cancelled() {
                return Err(Stop::Cancelled);
            }
            if let Ok(running) = &running {
                let place = running.url.clone().unwrap_or_else(|| format!("port {}", running.port));
                self.note(&format!("started the {name} environment at {place}"))?;
            }
            Ok(running)
        })
    }

    fn prepare(&self, repair: &Repair<'_>, config: &EnvConfig, name: &str, dir: &Path) -> std::result::Result<(), Stop> {
        let Some(prepare) = &config.prepare else {
            return Ok(());
        };
        let step = format!("prepare the {name} worktree");
        self.repairing(repair, config, &step, dir, || {
            self.note(&format!("preparing the {name} worktree: {prepare}"))?;
            self.shell_step(prepare, dir, &format!("prepare-{name}.log"))
        })
    }

    fn repairing<T>(
        &self,
        repair: &Repair<'_>,
        config: &EnvConfig,
        step: &str,
        dir: &Path,
        mut attempt: impl FnMut() -> std::result::Result<std::result::Result<T, String>, Stop>,
    ) -> std::result::Result<T, Stop> {
        let mut repairs = 0;
        loop {
            if dir != repair.workdir {
                copy_scripts(repair.workdir, dir).map_err(|error| Stop::Failed(format!("could not copy the scripts: {error}")))?;
            }
            let problem = match attempt()? {
                Ok(done) => {
                    if repairs > 0 {
                        self.keep_scripts(repair.workdir)?;
                    }
                    return Ok(done);
                }
                Err(problem) if !repair.allowed || repairs == ENVIRONMENT_REPAIRS => return Err(Stop::Failed(problem)),
                Err(problem) => problem,
            };
            repairs += 1;
            self.note(&format!("could not {step}; having it repaired"))?;
            let context = json!({
                "profile": repair.profile,
                "step": step,
                "problem": problem,
                "environment": toml::to_string(config).unwrap_or_default(),
            });
            self.run_agent(
                FIX_ENVIRONMENT,
                &repair.fragments.render(FIX_ENVIRONMENT, &context)?,
                repair.workdir,
                None,
            )?;
        }
    }

    fn shell_step(&self, command: &str, dir: &Path, log: &str) -> std::result::Result<std::result::Result<(), String>, Stop> {
        let clock = Clock::start();
        let ran = self.shell(command, dir, log);
        let ok = matches!(ran, Ok(Ok(())));
        self.spent(Work::Environment, log.trim_end_matches(".log"), &clock, ok, None);
        ran
    }

    fn shell(&self, command: &str, dir: &Path, log: &str) -> std::result::Result<std::result::Result<(), String>, Stop> {
        let log = self.store.artifact_path(self.id, log);
        let output = File::create(&log)?;
        let mut shell = Command::new("sh");
        shell.arg("-c").arg(command).current_dir(dir);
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
        if status.success() {
            return Ok(Ok(()));
        }
        let said = process::tail(&std::fs::read_to_string(&log).unwrap_or_default(), OUTPUT_TAIL_LINES);
        Ok(Err(format!("{command} failed ({status})\n{said}").trim_end().to_owned()))
    }

    fn clean_up(&self) {
        let Ok(state) = self.store.state(self.id) else {
            return;
        };
        let Some(workdir) = state.worktree.filter(|workdir| workdir.is_dir()) else {
            return;
        };
        let base = self.store.artifact_path(self.id, BASE);
        process::stop_strays(&[&workdir, &base]);
        let cleanup = self
            .workspace
            .setup()
            .ok()
            .and_then(|setup| setup.environment)
            .and_then(|config| config.cleanup);
        if let (Some(cleanup), None) = (cleanup, &state.setup) {
            let _ = self.shell_step_quietly(&cleanup, &workdir, "cleanup-change.log");
        }
        if state.setup.is_some() {
            git::remove_worktree(&self.workspace.repo, &workdir);
            git::delete_branches(&self.workspace.repo, &format!("ralph/{}", self.id));
        }
    }

    fn shell_step_quietly(&self, command: &str, dir: &Path, log: &str) -> std::io::Result<()> {
        let output = File::create(self.store.artifact_path(self.id, log))?;
        let mut shell = Command::new("sh");
        shell.arg("-c").arg(command).current_dir(dir);
        shell.stdin(Stdio::null()).stdout(output.try_clone()?).stderr(output);
        self.timed(Work::Environment, log.trim_end_matches(".log"), || shell.status().map(drop))
    }

    fn enter(&self, phase: &str) {
        self.phase.replace(phase.to_owned());
    }

    fn timed<T, E>(&self, work: Work, name: &str, run: impl FnOnce() -> std::result::Result<T, E>) -> std::result::Result<T, E> {
        let clock = Clock::start();
        let ran = run();
        self.spent(work, name, &clock, ran.is_ok(), None);
        ran
    }

    fn spent(&self, work: Work, name: &str, clock: &Clock, ok: bool, usage: Option<Usage>) {
        let phase = self.phase.borrow().clone();
        let outside = phase == timing::START || phase == timing::BETWEEN;
        let span = Span {
            work,
            name: name.to_owned(),
            slice: self.slice.get().filter(|_| !outside),
            phase,
            start_ms: clock.start_ms,
            took_ms: clock.started.elapsed().as_millis() as u64,
            ok,
            usage,
        };
        let _ = self.store.record_span(self.id, &span);
    }

    fn sum_up(&self) {
        if let Ok(report) = self.store.timings(self.id)
            && !report.is_empty()
        {
            let _ = self.note(&report.headline());
        }
    }

    fn run_checks(&self, brief: &Brief<'_>, gate: &Gate, artifacts: &Artifacts) -> std::result::Result<Option<Failure>, Stop> {
        for name in gate.commands {
            let failure = if *name == TEST && !brief.profile.tests.is_empty() {
                self.run_tests(brief, gate, artifacts)?
            } else if let Some(command) = brief.profile.commands.get(*name) {
                let changed = git::changed_files(brief.workdir, brief.run_base, ".")?;
                match testing::scope(&command.run, &changed, &|file| brief.workdir.join(file).is_file()) {
                    Scope::Everything => self.run_check(brief, gate, name, &command.run)?,
                    Scope::Files(run) => self.run_check(brief, gate, name, &run)?,
                    Scope::Nothing => {
                        self.note(&format!("skipped {name}: the change touched no file it applies to"))?;
                        None
                    }
                }
            } else {
                None
            };
            if failure.is_some() {
                return Ok(failure);
            }
        }
        Ok(None)
    }

    fn run_tests(&self, brief: &Brief<'_>, gate: &Gate, artifacts: &Artifacts) -> std::result::Result<Option<Failure>, Stop> {
        let exists = |file: &Path| brief.workdir.join(file).exists();
        let runners = &brief.profile.tests;
        let selected = match gate.expect {
            Expect::Fail => {
                let changed = git::changed_files(brief.workdir, brief.base, ".")?;
                let added = |file: &Path| git::added_lines(brief.workdir, brief.base, file).unwrap_or_default();
                testing::select_written(runners, &changed, &added, &exists)
            }
            Expect::Pass => {
                if let Some(failure) = self.untested(brief)? {
                    return Ok(Some(failure));
                }
                let changed = git::changed_files(brief.workdir, brief.run_base, ".")?;
                let mapped = self.map_tests(brief, &changed, artifacts)?;
                testing::select(runners, &changed, &mapped, &exists)
            }
        };
        if selected.is_empty() {
            return match gate.expect {
                Expect::Pass => {
                    self.note("no tests ran: the change wrote none and none was found that exercises it")?;
                    Ok(None)
                }
                Expect::Fail => {
                    let output = "No test file was added or changed, so nothing fails before the change is made.".to_owned();
                    Ok(Some(Failure {
                        command: TEST.to_owned(),
                        run: String::new(),
                        message: format!("{}: {output}", brief.phase),
                        output,
                    }))
                }
            };
        }
        for tests in &selected {
            self.note(&format!("testing with {}", tests.describe()))?;
            let failure = self.run_check(brief, gate, TEST, &tests.command)?;
            if failure.is_some() {
                return Ok(failure);
            }
        }
        Ok(None)
    }

    fn untested(&self, brief: &Brief<'_>) -> std::result::Result<Option<Failure>, Stop> {
        if brief.turn.is_none() {
            return Ok(None);
        }
        let runners = &brief.profile.tests;
        let mut changed = git::changed_files(brief.workdir, brief.base, ".")?;
        changed.retain(|file| brief.workdir.join(file).is_file());
        let code = changed
            .iter()
            .any(|file| !testing::is_test(runners, file) && !testing::is_prose(file));
        if !code || changed.iter().any(|file| testing::is_test(runners, file)) {
            return Ok(None);
        }
        let output =
            "This slice changed code, but no test file was added or changed for it. Write the tests that prove the slice's behaviours."
                .to_owned();
        Ok(Some(Failure {
            command: TEST.to_owned(),
            run: String::new(),
            message: format!("{}: {output}", brief.phase),
            output,
        }))
    }

    fn reading<T>(&self, dir: &Path, who: &str, read: impl FnOnce() -> std::result::Result<T, Stop>) -> std::result::Result<T, Stop> {
        let (head, before) = (git::head(dir)?, git::snapshot(dir)?);
        let clean = before.lines().count() == 1;
        let read = read()?;
        if git::snapshot(dir)? != before {
            if clean {
                git::restore(dir, &head)?;
                self.note(&format!("undid changes to the code made by {who}, which only reads it"))?;
            } else {
                self.note(&format!(
                    "{who} changed files although it only reads the code; look at what it left"
                ))?;
            }
        }
        Ok(read)
    }

    fn map_tests(&self, brief: &Brief<'_>, changed: &[PathBuf], artifacts: &Artifacts) -> std::result::Result<Vec<PathBuf>, Stop> {
        let runners = &brief.profile.tests;
        let present = |file: &&PathBuf| brief.workdir.join(file).is_file();
        let touched: Vec<String> = changed
            .iter()
            .filter(present)
            .map(|file| file.to_string_lossy().into_owned())
            .collect();
        let code = |file: &&String| !testing::is_test(runners, Path::new(file)) && !testing::is_prose(Path::new(file));
        let code: Vec<&String> = touched.iter().filter(code).collect();
        if code.is_empty() {
            return Ok(Vec::new());
        }
        let mut hasher = DefaultHasher::new();
        for file in &code {
            file.hash(&mut hasher);
            std::fs::read(brief.workdir.join(file)).unwrap_or_default().hash(&mut hasher);
        }
        let (state, step) = (format!("{:x}", hasher.finish()), format!("{} on {}", brief.phase, brief.branch));
        let kept = self.store.artifact_path(self.id, TEST_MAP_FILE);
        let saved: Option<TestMap> = std::fs::read_to_string(&kept)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        if let Some(saved) = saved.filter(|saved| saved.state == state || saved.step == step) {
            return Ok(saved.tests.into_iter().map(PathBuf::from).collect());
        }
        let path = self.artifact_file(TEST_MAP);
        let _ = std::fs::remove_file(&path);
        let mut context = brief.context(artifacts, Some(&path), None, None);
        context["changed"] = json!(touched);
        context["limit"] = json!(MAPPED_TESTS);
        self.note("finding the tests that exercise this change")?;
        let prompt = brief.fragments.render(MAP_TESTS, &context)?;
        self.reading(brief.workdir, "the agent finding tests", || {
            self.run_agent(MAP_TESTS, &prompt, brief.workdir, Some(&path))
        })?;
        let written = std::fs::read_to_string(&path).unwrap_or_default();
        let (mut tests, mut reasons, mut refused) = (Vec::new(), Vec::new(), Vec::new());
        for item in list_items(&written) {
            let item = item.replace('`', "");
            let (file, why) = item.split_once(": ").unwrap_or((&item, ""));
            let file = file.trim().to_owned();
            let runnable = brief.workdir.join(&file).is_file() && testing::is_test(runners, Path::new(&file));
            if !runnable {
                refused.push(file);
            } else if !tests.contains(&file) && tests.len() < MAPPED_TESTS {
                reasons.push(format!("- {file}: {}", why.trim()));
                tests.push(file);
            }
        }
        if tests.is_empty() {
            self.note("no other test was found that exercises this change")?;
        } else {
            self.note(&format!("tests that exercise this change, and why:\n{}", reasons.join("\n")))?;
        }
        if !refused.is_empty() {
            self.note(&format!(
                "left out, because they are not test files Ralph can run: {}",
                refused.join(", ")
            ))?;
        }
        let map = TestMap {
            state,
            step,
            tests: tests.clone(),
        };
        std::fs::write(&kept, serde_json::to_string(&map).map_err(|error| Stop::Failed(error.to_string()))?)?;
        Ok(tests.into_iter().map(PathBuf::from).collect())
    }

    fn run_check(&self, brief: &Brief<'_>, gate: &Gate, name: &str, run: &str) -> std::result::Result<Option<Failure>, Stop> {
        let phase = brief.phase;
        self.emit(Event::CheckStarted {
            phase: phase.to_owned(),
            command: name.to_owned(),
            run: run.to_owned(),
        })?;
        let log = self.store.artifact_path(self.id, &format!("check-{phase}-{name}.log"));
        let output = File::create(&log)?;
        let mut shell = Command::new("sh");
        shell.arg("-c").arg(run).current_dir(brief.workdir).env(BASE_VAR, brief.base);
        shell.stdin(Stdio::null()).stdout(output.try_clone()?).stderr(output);
        process::in_own_group(&mut shell);
        let mut child = shell.spawn()?;
        let limit = Duration::from_secs(brief.profile.check_timeout_secs);
        let clock = Clock::start();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Some(status);
            }
            if self.cancelled() {
                process::stop_group(&mut child);
                self.spent(Work::Check, name, &clock, false, None);
                return Err(Stop::Cancelled);
            }
            if clock.started.elapsed() >= limit {
                process::stop_group(&mut child);
                break None;
            }
            std::thread::sleep(CHECK_POLL);
        };
        let expected = status.is_some_and(|status| status.success() == (gate.expect == Expect::Pass));
        self.spent(Work::Check, name, &clock, expected, None);
        let output = process::tail(&std::fs::read_to_string(&log).unwrap_or_default(), OUTPUT_TAIL_LINES);
        let Some(status) = status else {
            let output = format!("{output}\nStopped: it was still running after {} seconds.", limit.as_secs());
            self.emit(Event::CheckFinished {
                phase: phase.to_owned(),
                command: name.to_owned(),
                passed: false,
                expect: Expect::Pass,
                output: output.clone(),
            })?;
            return Ok(Some(Failure {
                command: name.to_owned(),
                run: run.to_owned(),
                message: format!("{phase}: {name} did not finish in {} seconds\n{output}", limit.as_secs()),
                output,
            }));
        };
        let passed = status.success();
        self.emit(Event::CheckFinished {
            phase: phase.to_owned(),
            command: name.to_owned(),
            passed,
            expect: gate.expect,
            output: output.clone(),
        })?;
        if passed == (gate.expect == Expect::Pass) {
            return Ok(None);
        }
        let message = match gate.expect {
            Expect::Pass => format!("{phase}: {name} failed ({status})\n{output}"),
            Expect::Fail => format!("{phase}: {name} passed but was expected to fail before the change is made\n{output}"),
        };
        Ok(Some(Failure {
            command: name.to_owned(),
            run: run.to_owned(),
            output,
            message,
        }))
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
        .flat_map(|demo| {
            demo.before
                .as_deref()
                .map(|before| ("Before the change", before))
                .into_iter()
                .chain([("Demo", demo)])
        })
        .filter_map(|(label, demo)| {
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
            (!parts.is_empty()).then(|| format!("{label}: {}: {}", demo.flow, parts.join("; ")))
        })
        .collect();
    (!lines.is_empty()).then(|| format!("In the last pull request's description:\n{}", lines.join("\n")))
}

fn with_demo(demos: &[Demo], tour: String) -> String {
    if demos.is_empty() {
        return tour;
    }
    let flows: Vec<String> = demos.iter().map(|demo| format!("- {}", demo.flow)).collect();
    let recorded = if demos.iter().any(|demo| demo.before.is_some()) {
        "Recorded before the change and against the real code"
    } else {
        "Recorded against the real code"
    };
    format!("## {DEMO_STOP}\n\n{recorded}:\n\n{}\n\n{tour}", flows.join("\n"))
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
    let asked = args.next()?;
    if asked == TRY_ARG {
        let (report, passed) = flow::try_file(Path::new(&args.next()?), &chrome::Installed);
        println!("{report}");
        return Some(if passed { 0 } else { 1 });
    }
    if asked != WORKER_ARG {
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

fn without_tables(config: &str, name: &str) -> String {
    let mut kept = Vec::new();
    let mut inside = false;
    for line in config.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            let header = trimmed.trim_start_matches('[');
            let rest = header.strip_prefix(name).unwrap_or(header);
            inside = header.starts_with(name) && rest.starts_with([']', '.']);
        }
        if !inside {
            kept.push(line);
        }
    }
    format!("{}\n", kept.join("\n").trim_end())
}

fn with_section(config: &str, name: &str, body: &str) -> String {
    let kept = without_tables(config, name);
    let kept = kept.trim_end();
    let gap = if kept.is_empty() { "" } else { "\n\n" };
    format!("{kept}{gap}[{name}]\n{}\n", body.trim_end())
}

fn written_setup(text: &str) -> std::result::Result<Written, String> {
    let said = |error: toml::de::Error| error.message().to_owned();
    let body: Vec<&str> = text.lines().filter(|line| !line.trim_start().starts_with("```")).collect();
    let mut table: toml::Table = toml::from_str(&body.join("\n")).map_err(said)?;
    let commands = match table.remove("commands") {
        Some(commands) => commands.try_into().map_err(said)?,
        None => BTreeMap::new(),
    };
    let tests: Vec<TestRunner> = match table.remove(TESTS) {
        Some(tests) => tests.try_into().map_err(said)?,
        None => Vec::new(),
    };
    if let Some(problem) = tests.iter().find_map(TestRunner::problem) {
        return Err(problem);
    }
    let environment = table.try_into().map_err(said)?;
    Ok(Written {
        environment,
        commands,
        tests,
    })
}

fn try_command(command: &str, dir: &Path, base: &str) -> std::io::Result<std::result::Result<(), String>> {
    let tried = Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(dir)
        .env(BASE_VAR, base)
        .stdin(Stdio::null())
        .output()?;
    if tried.status.success() {
        return Ok(Ok(()));
    }
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&tried.stdout),
        String::from_utf8_lossy(&tried.stderr)
    );
    Ok(Err(format!("({}):\n{}", tried.status, process::tail(&said, OUTPUT_TAIL_LINES))))
}

fn flow_files(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(flow::flows_dir(dir)).into_iter().flatten();
    let mut files: Vec<PathBuf> = entries.filter_map(|entry| entry.ok().map(|entry| entry.path())).collect();
    files.retain(|path| path.extension().is_some_and(|extension| extension == "toml"));
    files.sort();
    files
}

fn copy_flows(from: &Path, to: &Path) -> std::io::Result<()> {
    let files = flow_files(from);
    if !files.is_empty() {
        std::fs::create_dir_all(flow::flows_dir(to))?;
    }
    for file in files {
        if let Some(name) = file.file_name() {
            std::fs::copy(&file, flow::flows_dir(to).join(name))?;
        }
    }
    Ok(())
}

fn differing_flows(repo: &Path, workdir: &Path) -> Vec<PathBuf> {
    let differs = |file: &PathBuf| {
        let kept = file.file_name().map(|name| flow::flows_dir(repo).join(name));
        let same = kept.is_some_and(|kept| std::fs::read(kept).ok() == std::fs::read(file).ok());
        !same
    };
    let named = |file: PathBuf| file.file_name().map(|name| Path::new(FLOWS_PATH).join(name));
    flow_files(workdir).into_iter().filter(differs).filter_map(named).collect()
}

fn script_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![dir.join(SCRIPTS_PATH)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(relative) = path.strip_prefix(dir) {
                found.push(relative.to_owned());
            }
        }
    }
    found.sort();
    found
}

fn copy_scripts(from: &Path, to: &Path) -> std::io::Result<()> {
    for file in script_files(from) {
        let target = to.join(&file);
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::copy(from.join(&file), target)?;
    }
    Ok(())
}

fn differing_scripts(repo: &Path, workdir: &Path) -> Vec<PathBuf> {
    let same = |file: &PathBuf| std::fs::read(repo.join(file)).ok() == std::fs::read(workdir.join(file)).ok();
    script_files(workdir).into_iter().filter(|file| !same(file)).collect()
}
