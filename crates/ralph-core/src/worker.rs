use std::cell::Cell;
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::json;

use crate::error::Result;
use crate::event::{Control, Event};
use crate::git;
use crate::id::RunId;
use crate::pipeline::PhaseKind;
use crate::profile::Profile;
use crate::runner::{self, RunContext, Runner, RunnerError};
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

impl Worker<'_> {
    fn execute(&self) -> std::result::Result<(), Stop> {
        let prompt = self.store.state(self.id)?.prompt;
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

        for phase in &pipeline.phases {
            if self.cancelled() {
                return Err(Stop::Cancelled);
            }
            self.emit(Event::PhaseStarted {
                phase: phase.name.clone(),
                kind: phase.kind.label().to_owned(),
            })?;
            match &phase.kind {
                PhaseKind::Agent { prompt: fragment } => {
                    let context = json!({ "prompt": prompt, "profile": profile, "phase": phase.name });
                    self.run_agent(&fragments.render(fragment, &context)?, &workdir)?;
                }
                PhaseKind::Gate { commands, .. } => self.run_gate(&phase.name, commands, &profile, &workdir)?,
            }
            self.emit(Event::PhaseCompleted { phase: phase.name.clone() })?;
        }
        Ok(())
    }

    fn run_agent(&self, prompt: &str, workdir: &Path) -> std::result::Result<(), Stop> {
        let mut emit = |text: String| {
            let _ = self.store.append(self.id, Event::Output { text });
        };
        let mut cancelled = || self.cancelled();
        let mut context = RunContext {
            workdir,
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
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut shell, 0);
            let mut child = shell.spawn()?;
            let status = loop {
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                if self.cancelled() {
                    stop_process_group(&mut child);
                    return Err(Stop::Cancelled);
                }
                std::thread::sleep(CHECK_POLL);
            };
            let output = tail(&std::fs::read_to_string(&log).unwrap_or_default());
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

fn stop_process_group(child: &mut Child) {
    #[cfg(unix)]
    let _ = Command::new("kill").args(["-TERM", "--", &format!("-{}", child.id())]).status();
    let _ = child.kill();
    let _ = child.wait();
}

fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(OUTPUT_TAIL_LINES)..].join("\n")
}

pub fn run_if_requested(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let mut args = args.into_iter().skip(1);
    if args.next()? != WORKER_ARG {
        return None;
    }
    let workspace = Workspace::from_env(PathBuf::from(args.next()?));
    let id: RunId = args.next()?.to_str()?.parse().ok()?;
    let result = match runner::from_env() {
        Ok(runner) => run(&workspace, &id, runner.as_ref()),
        Err(error) => RunStore::for_repo(&workspace.repo).append(&id, Event::RunFailed { error: error.to_string() }),
    };
    Some(if result.is_ok() { 0 } else { 1 })
}
