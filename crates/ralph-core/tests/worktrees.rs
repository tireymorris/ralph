#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::error::Error;
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::state::{RunState, Status};
use ralph_core::testkit::{git, git_repo};

const WAIT: Duration = Duration::from_secs(10);

fn engine(repo: &std::path::Path, runner: MockRunner) -> Engine {
    Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner))))
}

fn run_to_end(engine: &Engine, prompt: &str) -> (RunId, RunState) {
    let Outcome::RunStarted { run } = engine
        .dispatch(Command::StartRun {
            prompt: prompt.into(),
            auto: true,
            pause: false,
        })
        .unwrap()
    else {
        panic!()
    };
    let state = engine.wait_until_finished(&run, WAIT).unwrap();
    (run, state)
}

#[test]
fn a_run_works_in_its_own_worktree_on_its_own_branch() {
    let repo = git_repo();
    let engine = engine(repo.path(), MockRunner::with_lines(["x"]).touching("made-by-runner.txt"));

    let (run, state) = run_to_end(&engine, "add a thing");

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let worktree = state.worktree.expect("worktree recorded");
    assert!(worktree.join("made-by-runner.txt").is_file());
    assert!(!repo.path().join("made-by-runner.txt").exists());
    assert_eq!(state.branch.as_deref(), Some(format!("ralph/{run}").as_str()));
    assert_eq!(git(&worktree, &["branch", "--show-current"]), format!("ralph/{run}-1-mock-slice"));
    assert_eq!(git(&worktree, &["rev-parse", "HEAD"]), git(repo.path(), &["rev-parse", "main"]));
}

#[test]
fn concurrent_runs_do_not_share_a_worktree() {
    let repo = git_repo();
    let engine = engine(repo.path(), MockRunner::with_lines(["x"]));

    let (_, first) = run_to_end(&engine, "first");
    let (_, second) = run_to_end(&engine, "second");

    assert_ne!(first.worktree.unwrap(), second.worktree.unwrap());
}

#[test]
fn ralph_state_never_shows_up_in_the_repos_git_status() {
    let repo = git_repo();
    let engine = engine(repo.path(), MockRunner::with_lines(["x"]).touching("file.txt"));

    run_to_end(&engine, "add a thing");

    assert_eq!(git(repo.path(), &["status", "--porcelain"]), "");
}

#[test]
fn starting_outside_a_git_repository_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), MockRunner::with_lines(["x"]));

    let err = engine
        .dispatch(Command::StartRun {
            prompt: "x".into(),
            auto: true,
            pause: false,
        })
        .unwrap_err();

    assert!(matches!(err, Error::NotAGitRepo { .. }), "{err}");
    assert!(engine.runs().unwrap().is_empty());
}

#[test]
fn starting_in_a_repository_without_commits_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let engine = engine(dir.path(), MockRunner::with_lines(["x"]));

    let err = engine
        .dispatch(Command::StartRun {
            prompt: "x".into(),
            auto: true,
            pause: false,
        })
        .unwrap_err();

    assert!(matches!(err, Error::NoCommits { .. }), "{err}");
}

#[cfg(unix)]
#[test]
fn a_repository_whose_checkout_hook_fails_still_gets_its_run() {
    use std::os::unix::fs::PermissionsExt;

    let repo = git_repo();
    let hook = repo.path().join(".git/hooks/post-checkout");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let engine = engine(repo.path(), MockRunner::with_lines(["x"]).touching("made-by-runner.txt"));

    let (_, state) = run_to_end(&engine, "add a thing");

    assert_eq!(state.status, Status::Completed);
}

const CLEANING: &str = "[env]\nup = \"true\"\ncleanup = \"test ! -f $(git rev-parse --git-common-dir)/../stuck && echo cleaned >> $(git rev-parse --git-common-dir)/../cleaned\"\n";

#[test]
fn discarding_a_change_cleans_up_after_it_before_its_worktree_and_branches_go() {
    let repo = git_repo();
    std::fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    std::fs::write(repo.path().join(".ralph/config.toml"), CLEANING).unwrap();
    let engine = engine(repo.path(), MockRunner::with_lines(["x"]).touching("made-by-runner.txt"));
    let (run, state) = run_to_end(&engine, "add a thing");
    let worktree = state.worktree.expect("worktree recorded");
    let cleaned = || {
        std::fs::read_to_string(repo.path().join("cleaned"))
            .unwrap_or_default()
            .lines()
            .count()
    };
    let before = cleaned();

    std::fs::write(repo.path().join("stuck"), "").unwrap();
    let refused = engine.dispatch(Command::DiscardRun { run: run.clone() });
    assert!(matches!(refused, Err(Error::Cleanup { .. })), "{refused:?}");
    assert!(worktree.is_dir(), "a change that could not be cleaned up is kept");

    std::fs::remove_file(repo.path().join("stuck")).unwrap();
    engine.dispatch(Command::DiscardRun { run: run.clone() }).unwrap();

    assert_eq!(cleaned(), before + 1);
    assert!(!worktree.exists());
    assert_eq!(git(repo.path(), &["branch", "--list", "ralph/*"]), "");
    assert!(engine.runs().unwrap().is_empty());
}
