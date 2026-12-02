use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::event::{Control, Event};
use crate::git;
use crate::id::RunId;
use crate::runner::{self, RunContext, Runner, RunnerError};
use crate::store::{self, RunStore};

pub const WORKER_ARG: &str = "__worker";

pub fn run(repo: &Path, id: &RunId, runner: &dyn Runner) -> Result<()> {
    let store = &RunStore::for_repo(repo);
    let prompt = store.state(id)?.prompt;
    store.append(id, Event::RunStarted)?;

    let workdir = store::worktree_dir(repo, id);
    let branch = format!("ralph/{id}");
    if let Err(error) = git::add_worktree(repo, &workdir, &branch) {
        return store.append(id, Event::RunFailed { error: error.to_string() });
    }
    store.append(
        id,
        Event::WorktreeCreated {
            path: workdir.clone(),
            branch,
        },
    )?;

    let mut cancel_seen = false;
    let mut emit = |text: String| {
        let _ = store.append(id, Event::Output { text });
    };
    let mut cancelled = || {
        if !cancel_seen && store.controls(id).is_ok_and(|controls| controls.contains(&Control::Cancel)) {
            cancel_seen = true;
            let _ = store.append(id, Event::CancelRequested);
        }
        cancel_seen
    };
    let outcome = runner.run(
        &prompt,
        &mut RunContext {
            workdir: &workdir,
            emit: &mut emit,
            cancelled: &mut cancelled,
        },
    );

    store.append(
        id,
        match outcome {
            Ok(()) => Event::RunCompleted,
            Err(RunnerError::Cancelled) => Event::RunCancelled,
            Err(RunnerError::Failed(error)) => Event::RunFailed { error },
        },
    )
}

pub fn run_if_requested(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let mut args = args.into_iter().skip(1);
    if args.next()? != WORKER_ARG {
        return None;
    }
    let repo = PathBuf::from(args.next()?);
    let id: RunId = args.next()?.to_str()?.parse().ok()?;
    let result = match runner::from_env() {
        Ok(runner) => run(&repo, &id, runner.as_ref()),
        Err(error) => RunStore::for_repo(&repo).append(&id, Event::RunFailed { error: error.to_string() }),
    };
    Some(if result.is_ok() { 0 } else { 1 })
}
