use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::json;

use crate::config::RepoConfig;
use crate::error::Result;
use crate::event::{Control, Event};
use crate::fragments::Fragments;
use crate::git;
use crate::id::RunId;
use crate::pipeline::PhaseKind;
use crate::process;
use crate::profile::Profile;
use crate::runner::{self, RunContext, Runner, RunnerError};
use crate::state::RunState;
use crate::store::{self, RunStore};
use crate::workspace::{Setup, Workspace};

pub const WORKER_ARG: &str = "__worker";
const CHECK_POLL: Duration = Duration::from_millis(50);
const OUTPUT_TAIL_LINES: usize = 40;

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

struct Brief<'a> {
    prompt: &'a str,
    profile: &'a Profile,
    fragments: &'a Fragments,
    phase: &'a str,
    workdir: &'a Path,
}

type Artifacts = BTreeMap<String, String>;

impl Worker<'_> {
    fn execute(&self) -> std::result::Result<(), Stop> {
        let RunState { prompt, auto, .. } = self.store.state(self.id)?;
        self.emit(Event::RunStarted)?;
        let Setup {
            profile,
            fragments,
            pipeline,
        } = self.workspace.setup()?;

        let workdir = store::worktree_dir(&self.workspace.repo, self.id);
        let branch = format!("ralph/{}", self.id);
        git::add_worktree(&self.workspace.repo, &workdir, &branch)?;
        self.emit(Event::WorktreeCreated {
            path: workdir.clone(),
            branch,
        })?;

        let mut artifacts = Artifacts::new();
        for phase in &pipeline.phases {
            if self.cancelled() {
                return Err(Stop::Cancelled);
            }
            self.emit(Event::PhaseStarted {
                phase: phase.name.clone(),
                kind: phase.kind.label().to_owned(),
            })?;
            let brief = Brief {
                prompt: &prompt,
                profile: &profile,
                fragments: &fragments,
                phase: &phase.name,
                workdir: &workdir,
            };
            match &phase.kind {
                PhaseKind::Agent {
                    prompt: fragment,
                    produces,
                    approve,
                } => self.agent_phase(&brief, fragment, produces.as_deref(), *approve && !auto, &mut artifacts)?,
                PhaseKind::Ask { .. } if auto => self.note("skipped: this run does not stop for questions")?,
                PhaseKind::Ask { prompt: fragment } => self.ask_phase(&brief, fragment, &mut artifacts)?,
                PhaseKind::Gate { commands, .. } => self.run_gate(&phase.name, commands, &profile, &workdir)?,
            }
            self.emit(Event::PhaseCompleted { phase: phase.name.clone() })?;
        }
        Ok(())
    }

    fn agent_phase(
        &self,
        brief: &Brief<'_>,
        fragment: &str,
        produces: Option<&str>,
        approve: bool,
        artifacts: &mut Artifacts,
    ) -> std::result::Result<(), Stop> {
        let mut feedback: Option<String> = None;
        loop {
            let content = self.produce(brief, fragment, produces, feedback.as_deref(), artifacts)?;
            let (Some(artifact), Some(content)) = (produces, content) else {
                return Ok(());
            };
            artifacts.insert(artifact.to_owned(), content.clone());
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
        let questions = questions_in(&content);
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
        let context = json!({
            "prompt": brief.prompt,
            "profile": brief.profile,
            "phase": brief.phase,
            "artifact_path": path,
            "artifacts": artifacts,
            "feedback": feedback,
        });
        self.run_agent(&brief.fragments.render(fragment, &context)?, brief.workdir, path.as_deref())?;
        let (Some(name), Some(path)) = (artifact, path) else {
            return Ok(None);
        };
        std::fs::read_to_string(&path)
            .map(Some)
            .map_err(|_| Stop::Failed(format!("{}: the agent did not write the {name} to {}", brief.phase, path.display())))
    }

    fn artifact_file(&self, name: &str) -> PathBuf {
        self.store.artifact_path(self.id, &format!("{name}.md"))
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

    fn run_gate(&self, phase: &str, commands: &[String], profile: &Profile, workdir: &Path) -> std::result::Result<(), Stop> {
        for name in commands {
            let Some(command) = profile.commands.get(name) else { continue };
            self.emit(Event::CheckStarted {
                phase: phase.to_owned(),
                command: name.clone(),
                run: command.run.clone(),
            })?;
            let log = self.store.artifact_path(self.id, &format!("check-{phase}-{name}.log"));
            let output = File::create(&log)?;
            let mut shell = Command::new("sh");
            shell.arg("-c").arg(&command.run).current_dir(workdir);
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
                output: output.clone(),
            })?;
            if !passed {
                return Err(Stop::Failed(format!("{phase}: {name} failed ({status})\n{output}")));
            }
        }
        Ok(())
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

fn questions_in(text: &str) -> Vec<String> {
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
