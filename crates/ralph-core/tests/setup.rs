#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::state::{Status, Waiting};
use ralph_core::testkit::git_repo;

const WAIT: Duration = Duration::from_secs(20);
const WORKING: &str = "up = \"true\"\nseed = \"touch seeded\"\n";
const FLOW: &str = "[[step]]\nrun = \"test -f seeded && echo ready\"\nsnapshot = \"seeded\"\n";

fn engine(repo: &Path, runner: &MockRunner) -> Engine {
    Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))))
}

fn set_up(engine: &Engine, auto: bool) -> RunId {
    let command = Command::SetUp {
        hint: "start it like bin/dev".into(),
        auto,
    };
    let Outcome::RunStarted { run } = engine.dispatch(command).unwrap() else {
        panic!()
    };
    run
}

fn config(repo: &Path) -> String {
    fs::read_to_string(repo.join(".ralph/config.toml")).unwrap_or_default()
}

#[test]
fn setting_up_tries_the_environment_and_saves_it_with_its_flows_once_approved() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"])
        .writing("environment", WORKING)
        .writing_file(".ralph/flows/seeded.toml", FLOW);
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, false);
    let state = engine.wait_until_settled(&run, WAIT).unwrap();

    let Some(Waiting::Approval { artifact, content, .. }) = &state.waiting else {
        panic!("{state:?}")
    };
    assert_eq!(artifact, "environment");
    assert!(content.contains("Start: `true`") && content.contains("seeded"), "{content}");
    assert!(
        state.flows.iter().any(|flow| flow.flow == "seeded" && flow.failure.is_none()),
        "{:?}",
        state.flows
    );
    assert!(runner.prompts()[0].contains("start it like bin/dev"));
    assert_eq!(config(repo.path()), "", "nothing is saved before approval");

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(engine.environment().unwrap().map(|env| env.up), Some("true".into()));
    assert_eq!(fs::read_to_string(repo.path().join(".ralph/flows/seeded.toml")).unwrap(), FLOW);
    let committed = ralph_core::testkit::git(repo.path(), &["show", "--name-only", "--format=%s", "HEAD"]);
    assert_eq!(committed, "set up ralph\n\n.ralph/config.toml\n.ralph/flows/seeded.toml");
}

#[test]
fn an_environment_that_does_not_start_is_sent_back_with_what_went_wrong() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]).writing_in_turn("environment", ["up = \"echo no database >&2; false\"\n", WORKING]);
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, true);
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let prompts = runner.prompts();
    assert!(
        prompts[1].contains("failed to start") && prompts[1].contains("no database"),
        "{}",
        prompts[1]
    );
    assert!(config(repo.path()).contains("up = \"true\""));
}

#[test]
fn setting_up_again_replaces_the_environment_and_keeps_the_rest_of_the_config() {
    let repo = git_repo();
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    let before = "[commands]\ntest = \"make test\"\n\n[env]\nup = \"old\"\nready = \"old-ready\"\n\n[context]\nfiles = []\n";
    fs::write(repo.path().join(".ralph/config.toml"), before).unwrap();
    let runner = MockRunner::with_lines(["x"]).writing("environment", WORKING);
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, true);
    engine.wait_until_finished(&run, WAIT).unwrap();

    let after = config(repo.path());
    assert!(after.contains("test = \"make test\"") && after.contains("[context]"), "{after}");
    assert!(!after.contains("old"), "{after}");
    assert_eq!(engine.environment().unwrap().map(|env| env.up), Some("true".into()));
    assert!(
        runner.prompts()[0].contains("up = \"old\""),
        "the agent sees what is configured now"
    );
}

#[test]
fn an_environment_that_is_not_valid_fails_the_run_after_a_few_tries() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]).writing("environment", "start = \"bin/dev\"\n");
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, true);
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("environment"));
    assert_eq!(config(repo.path()), "");
}
