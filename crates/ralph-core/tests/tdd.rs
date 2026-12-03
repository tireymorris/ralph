#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::event::Event;
use ralph_core::runner::MockRunner;
use ralph_core::state::{RunState, Status};
use ralph_core::testkit::git_repo;

const WAIT: Duration = Duration::from_secs(10);
const TESTS_PROMPT: &str = "writing the tests";
const IMPLEMENT_PROMPT: &str = "You are implementing";

fn configure(repo: &Path, config: &str) {
    fs::create_dir_all(repo.join(".ralph")).unwrap();
    fs::write(repo.join(".ralph/config.toml"), config).unwrap();
}

fn run_to_end(repo: &Path, runner: &MockRunner) -> (RunState, Vec<Event>) {
    let engine = Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))));
    let command = Command::StartRun {
        prompt: "add a thing".into(),
        auto: true,
        pause: false,
    };
    let Outcome::RunStarted { run } = engine.dispatch(command).unwrap() else {
        panic!()
    };
    let state = engine.wait_until_finished(&run, WAIT).unwrap();
    let events = engine.events(&run, 0).unwrap().into_iter().map(|r| r.event).collect();
    (state, events)
}

fn checks(events: &[Event]) -> Vec<(&str, bool)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::CheckFinished { phase, passed, .. } => Some((phase.as_str(), *passed)),
            _ => None,
        })
        .collect()
}

fn recoveries(events: &[Event]) -> usize {
    events.iter().filter(|event| matches!(event, Event::RecoveryStarted { .. })).count()
}

fn noted(events: &[Event], needle: &str) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::Output { text } if text.contains(needle)))
}

const ONE_CHECK: &str = "[commands]\ntest = \"cat fixed.txt\"\n";

#[test]
fn the_tests_must_fail_before_the_change_and_pass_after_it() {
    let repo = git_repo();
    configure(repo.path(), "[commands]\ntest = \"test -f done.txt\"\n");
    let runner = MockRunner::with_lines(["x"])
        .touching_when(TESTS_PROMPT, "thing_test.txt")
        .touching_when(IMPLEMENT_PROMPT, "done.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(checks(&events), [("red", false), ("checks", true)]);
    assert_eq!(recoveries(&events), 0);
}

#[test]
fn tests_that_already_pass_are_sent_back_and_then_fail_the_run() {
    let repo = git_repo();
    configure(repo.path(), "[commands]\ntest = \"true\"\n");
    let runner = MockRunner::with_lines(["x"]).touching_when(TESTS_PROMPT, "thing_test.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("expected to fail"));
    assert_eq!(recoveries(&events), 3);
    assert!(runner.prompts().iter().any(|prompt| prompt.contains("pass before the change")));
    assert!(!runner.prompts().iter().any(|prompt| prompt.contains(IMPLEMENT_PROMPT)));
}

#[test]
fn a_task_with_nothing_to_test_skips_the_failing_test_gate() {
    let repo = git_repo();
    configure(repo.path(), "[commands]\ntest = \"true\"\n");

    let (state, events) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(checks(&events), [("checks", true)]);
    assert!(noted(&events, "changed nothing"));
}

#[test]
fn a_failing_check_is_sent_back_to_the_agent_and_checked_again() {
    let repo = git_repo();
    configure(repo.path(), ONE_CHECK);
    let runner = MockRunner::with_lines(["x"]).touching_when("No such file", "fixed.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(checks(&events), [("checks", false), ("checks", true)]);
    assert_eq!(recoveries(&events), 1);
    let prompts = runner.prompts();
    assert!(
        prompts
            .iter()
            .any(|prompt| prompt.contains("cat fixed.txt") && prompt.contains("No such file"))
    );
}

#[test]
fn a_check_that_keeps_failing_fails_the_run_after_the_allowed_attempts() {
    let repo = git_repo();
    configure(repo.path(), ONE_CHECK);
    let runner = MockRunner::with_lines(["x"]);

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("No such file"));
    assert_eq!(recoveries(&events), 3);
}
