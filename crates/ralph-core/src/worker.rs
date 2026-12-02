use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

use crate::config::RepoConfig;
use crate::error::Result;
use crate::event::{Control, Event, Expect};
use crate::fragments::Fragments;
use crate::git;
use crate::id::RunId;
use crate::pipeline::{Gate, PULL_REQUEST, Phase, PhaseKind, Publish, SLICES};
use crate::process;
use crate::profile::Profile;
use crate::runner::{self, RunContext, Runner, RunnerError};
use crate::slice::{self, Slice};
use crate::state::RunState;
use crate::store::{self, RunStore};
use crate::workspace::{Setup, Workspace};

pub const WORKER_ARG: &str = "__worker";
const CHECK_POLL: Duration = Duration::from_millis(50);
const OUTPUT_TAIL_LINES: usize = 40;
const COMPLETION_ATTEMPTS: u32 = 2;
const SLICES_FILE: &str = "slices.toml";
const SLICE_PAUSE: &str = "slice";
const SLUG_CHARS: usize = 40;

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
    let terminal = match worker.execute() {
        Ok(()) => Event::RunCompleted,
        Err(Stop::Cancelled) => Event::RunCancelled,
        Err(Stop::Failed(error)) => Event::RunFailed { error },
    };
    worker.store.append(id, terminal)
}

struct Failure {
    command: String,
    run: String,
    output: String,
    message: String,
}

struct Brief<'a> {
    prompt: &'a str,
    profile: &'a Profile,
    fragments: &'a Fragments,
    phase: &'a str,
    workdir: &'a Path,
    base: &'a str,
    run_base: &'a str,
    branch: &'a str,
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
    changed: bool,
}

impl Worker<'_> {
    fn execute(&self) -> std::result::Result<(), Stop> {
        let RunState { prompt, auto, pause, .. } = self.store.state(self.id)?;
        self.emit(Event::RunStarted)?;
        let Setup {
            profile,
            fragments,
            pipeline,
        } = self.workspace.setup()?;

        let workdir = store::worktree_dir(&self.workspace.repo, self.id);
        let branch = format!("ralph/{}", self.id);
        let base = git::head(&self.workspace.repo)?;
        git::add_worktree(&self.workspace.repo, &workdir, &branch)?;
        self.emit(Event::WorktreeCreated {
            path: workdir.clone(),
            branch: branch.clone(),
            base: base.clone(),
        })?;

        let mut session = Session {
            prompt,
            auto,
            pause,
            profile,
            fragments,
            workdir,
            base,
            branch,
            artifacts: Artifacts::new(),
            slices: Vec::new(),
            changed: false,
        };
        let mut rest = pipeline.phases.as_slice();
        while let Some(phase) = rest.first() {
            let group = if phase.per_slice {
                rest.iter().take_while(|phase| phase.per_slice).count()
            } else {
                1
            };
            let (now, later) = rest.split_at(group);
            if phase.per_slice {
                self.build_slices(&mut session, now)?;
            } else {
                self.run_phase(&mut session, phase, None)?;
            }
            rest = later;
        }
        Ok(())
    }

    fn build_slices(&self, session: &mut Session, phases: &[Phase]) -> std::result::Result<(), Stop> {
        let slices = session.slices.clone();
        let total = slices.len();
        for (position, slice) in slices.iter().enumerate() {
            let index = position as u32 + 1;
            let branch = format!("ralph/{}-{index}-{}", self.id, slug(&slice.name));
            git::switch_to_new_branch(&session.workdir, &branch)?;
            session.branch.clone_from(&branch);
            let mut turn = SliceTurn {
                index,
                total,
                slice,
                base: git::head(&session.workdir)?,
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
            PhaseKind::Publish(publish) => self.publish_phase(&brief, publish, artifacts)?,
            PhaseKind::Ask { .. } if auto => self.note("skipped: this run does not stop for questions")?,
            PhaseKind::Ask { prompt: fragment } => self.ask_phase(&brief, fragment, artifacts)?,
            PhaseKind::Gate(gate) if gate.when_changed && !session.changed => self.note("skipped: the phase before changed nothing")?,
            PhaseKind::Gate(gate) => self.gate_phase(&brief, gate, artifacts)?,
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
            if self.cancelled() {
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
        let mut emit = |text: String| {
            let _ = self.store.append(self.id, Event::Output { text });
        };
        let mut cancelled = || self.cancelled();
        let mut context = RunContext {
            workdir,
            artifact,
            emit: &mut emit,
            cancelled: &mut cancelled,
        };
        self.runner.run(prompt, &mut context).map_err(|error| match error {
            RunnerError::Cancelled => Stop::Cancelled,
            RunnerError::Failed(error) => Stop::Failed(error),
        })
    }

    fn slices_phase(
        &self,
        brief: &Brief<'_>,
        fragment: &str,
        approve: bool,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<Vec<Slice>, Stop> {
        let mut feedback: Option<String> = None;
        let mut completions = 0;
        loop {
            let written = self
                .produce(brief, fragment, Some(SLICES_FILE), feedback.as_deref(), artifacts)?
                .unwrap_or_default();
            let slices = match slice::parse(&written) {
                Ok(slices) => slices,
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
                    continue;
                }
            };
            let listed = slice::describe(&slices);
            artifacts.insert(SLICES.to_owned(), listed.clone());
            if approve {
                let mark = self.store.controls(self.id)?.len();
                self.emit(Event::ApprovalRequested {
                    phase: brief.phase.to_owned(),
                    artifact: SLICES.to_owned(),
                    content: listed,
                })?;
                if let Control::Revise { feedback: text } =
                    self.reply(mark, |control| matches!(control, Control::Approve | Control::Revise { .. }))?
                {
                    self.emit(Event::RevisionRequested {
                        phase: brief.phase.to_owned(),
                        feedback: text.clone(),
                    })?;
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

    fn publish_phase(&self, brief: &Brief<'_>, publish: &Publish, artifacts: &mut Artifacts) -> std::result::Result<(), Stop> {
        let remote = &publish.remote;
        if !git::has_remote(brief.workdir, remote) {
            return self.note(&format!("skipped: this repository has no remote named {remote}"));
        }
        if !git::has_commits_since(brief.workdir, brief.run_base)? {
            return self.note("skipped: there are no commits to publish");
        }
        let Some((program, args)) = publish.command.split_first() else {
            return Err(Stop::Failed(format!("{}: `command` is empty", brief.phase)));
        };
        if publish.approve {
            self.note(&format!("approving will push {} to {remote} and run {program}", brief.branch))?;
        }
        self.agent_phase(brief, &publish.prompt, Some(PULL_REQUEST), &[], publish.approve, artifacts)?;

        let description = artifacts.get(PULL_REQUEST).map(String::as_str).unwrap_or_default().trim();
        let (title, body) = description.split_once('\n').unwrap_or((description, ""));
        let title = title.trim_start_matches('#').trim();
        if title.is_empty() {
            return Err(Stop::Failed(format!("{}: the pull request description has no title", brief.phase)));
        }
        let body_file = self.artifact_file("pull-request-body");
        std::fs::write(&body_file, format!("{}\n", body.trim()))?;

        git::push(brief.workdir, remote, brief.branch)?;
        self.note(&format!("pushed {} to {remote}", brief.branch))?;
        let fill = |arg: &String| {
            arg.replace("{title}", title)
                .replace("{body_file}", &body_file.to_string_lossy())
                .replace("{branch}", brief.branch)
        };
        let ran = Command::new(program)
            .args(args.iter().map(fill))
            .current_dir(brief.workdir)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| Stop::Failed(format!("{}: could not start {program}: {error}", brief.phase)))?;
        let output = format!("{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
        std::fs::write(self.store.artifact_path(self.id, "publish.log"), &output)?;
        if !ran.status.success() {
            let output = process::tail(&output, OUTPUT_TAIL_LINES);
            return Err(Stop::Failed(format!(
                "{}: {program} failed ({})\n{output}",
                brief.phase, ran.status
            )));
        }
        match output.lines().rev().map(str::trim).find(|line| line.contains("://")) {
            Some(url) => Ok(self.emit(Event::PullRequestOpened { url: url.to_owned() })?),
            None => self.note("the pull request command printed no link"),
        }
    }

    fn gate_phase(&self, brief: &Brief<'_>, gate: &Gate, artifacts: &Artifacts) -> std::result::Result<(), Stop> {
        let mut attempt = 0;
        loop {
            let Some(failure) = self.run_checks(brief, gate)? else {
                return Ok(());
            };
            let Some(fragment) = gate.fix.as_ref().filter(|_| attempt < gate.attempts) else {
                return Err(Stop::Failed(failure.message));
            };
            attempt += 1;
            self.emit(Event::RecoveryStarted {
                phase: brief.phase.to_owned(),
                command: failure.command.clone(),
                attempt,
                attempts: gate.attempts,
            })?;
            let context = brief.context(artifacts, None, None, Some(&failure));
            self.run_agent(&brief.fragments.render(fragment, &context)?, brief.workdir, None)?;
        }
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
            && self
                .store
                .controls(self.id)
                .is_ok_and(|controls| controls.contains(&Control::Cancel))
        {
            self.cancel_seen.set(true);
            let _ = self.emit(Event::CancelRequested);
        }
        self.cancel_seen.get()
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
