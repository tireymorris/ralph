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
use ralph_core::testkit::{git, git_repo};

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
    let status = ralph_core::testkit::git(repo.path(), &["status", "--porcelain"]);
    assert_eq!(status, "", "what setup saves stays out of git");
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
    let before = "[commands]\ntest = \"true\"\n\n[env]\nup = \"old\"\nready = \"old-ready\"\n\n[context]\nfiles = []\n";
    fs::write(repo.path().join(".ralph/config.toml"), before).unwrap();
    let runner = MockRunner::with_lines(["x"]).writing("environment", WORKING);
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, true);
    engine.wait_until_finished(&run, WAIT).unwrap();

    let after = config(repo.path());
    assert!(after.contains("test = \"true\"") && after.contains("[context]"), "{after}");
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

#[test]
fn the_scripts_setting_up_writes_are_saved_with_the_environment() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"])
        .writing("environment", "up = \"sh .ralph/bin/up.sh\"\n")
        .writing_file(".ralph/bin/up.sh", "true\n");
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, true);
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(std::fs::read_to_string(repo.path().join(".ralph/bin/up.sh")).unwrap(), "true\n");
}

#[test]
fn setting_up_tries_the_checks_it_writes_and_saves_the_ones_that_pass() {
    let repo = git_repo();
    let written = "prepare = \"touch prepared\"\nup = \"true\"\n\n[commands]\ntest = \"test -f prepared\"\n";
    let runner = MockRunner::with_lines(["x"]).writing("environment", written);
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, true);
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let saved = config(repo.path());
    assert!(
        saved.contains("[commands]\ntest = \"test -f prepared\"") && saved.contains("prepare = \"touch prepared\""),
        "{saved}"
    );
}

#[test]
fn a_check_that_fails_on_a_fresh_worktree_is_sent_back() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]).writing_in_turn(
        "environment",
        [
            "up = \"true\"\n\n[commands]\ntest = \"echo no such suite; exit 1\"\n",
            "up = \"true\"\n",
        ],
    );
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, true);
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let again = &runner.prompts()[1];
    assert!(again.contains("The test check") && again.contains("no such suite"), "{again}");
}

const RUNNER: &str = "up = \"true\"\n\n[[tests]]\nname = \"shell\"\nfiles = [\"tests/*.sh\"]\nrun = \"sh {files}\"\n";

fn with_test(repo: &Path, body: &str) {
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::write(repo.join("tests/cart.sh"), body).unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-q", "-m", "add a test"]);
}

#[test]
fn setting_up_tries_each_test_runner_on_one_test_file_and_saves_it() {
    let repo = git_repo();
    with_test(repo.path(), "true\n");
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(
        repo.path().join(".ralph/config.toml"),
        "[commands]\ntest = \"false\"\nlint = \"true\"\n",
    )
    .unwrap();
    let runner = MockRunner::with_lines(["x"]).writing("environment", RUNNER);
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, false);
    let state = engine.wait_until_settled(&run, WAIT).unwrap();

    let Some(Waiting::Approval { content, .. }) = &state.waiting else {
        panic!("{state:?}")
    };
    assert!(content.contains("- shell: `sh {files}` (ran tests/cart.sh)"), "{content}");

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let saved = config(repo.path());
    assert!(
        saved.contains("[[tests]]\nname = \"shell\"") && saved.contains("run = \"sh {files}\""),
        "{saved}"
    );
    assert!(saved.contains("lint = \"true\"") && !saved.contains("test = \"false\""), "{saved}");
    assert_eq!(
        git(repo.path(), &["branch", "--list", "ralph/*"]),
        "",
        "setting up leaves no branch behind"
    );
    assert!(!repo.path().join(".ralph/state/worktrees").join(run.to_string()).exists());
}

#[test]
fn a_test_runner_that_cannot_run_one_test_file_is_sent_back() {
    let repo = git_repo();
    with_test(repo.path(), "echo cart is broken; exit 1\n");
    let runner = MockRunner::with_lines(["x"]).writing_in_turn("environment", [RUNNER, "up = \"true\"\n\n[commands]\ntest = \"true\"\n"]);
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, true);
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let again = &runner.prompts()[1];
    assert!(
        again.contains("The test runner shell") && again.contains("cart is broken"),
        "{again}"
    );
    let saved = config(repo.path());
    assert!(saved.contains("test = \"true\"") && !saved.contains("[[tests]]"), "{saved}");
}

#[test]
fn a_runner_is_tried_on_the_test_file_it_names_and_sent_back_when_that_is_not_one_of_its_tests() {
    let repo = git_repo();
    with_test(repo.path(), "true\n");
    let named = |file: &str| format!("{RUNNER}example = \"{file}\"\n");
    let runner = MockRunner::with_lines(["x"]).writing_in_turn("environment", [named("tests/missing.sh"), named("tests/cart.sh")]);
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, true);
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(runner.prompts()[1].contains("tests/missing.sh, is not one of its test files"));
    assert!(config(repo.path()).contains("example = \"tests/cart.sh\""));
}

#[test]
fn a_check_the_repository_already_has_is_tried_too_and_can_be_switched_off() {
    let repo = git_repo();
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(
        repo.path().join(".ralph/config.toml"),
        "[commands]\nlint = \"echo no linter here; exit 1\"\n",
    )
    .unwrap();
    let runner =
        MockRunner::with_lines(["x"]).writing_in_turn("environment", ["up = \"true\"\n", "up = \"true\"\n\n[commands]\nlint = \"\"\n"]);
    let engine = engine(repo.path(), &runner);

    let run = set_up(&engine, true);
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(runner.prompts()[1].contains("no linter here"));
    assert!(config(repo.path()).contains("lint = \"\""));
}
