#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::error::Error;
use ralph_core::event::Event;
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::state::{RunState, Status};
use ralph_core::testkit::git_repo;

const WAIT: Duration = Duration::from_secs(10);

fn write(dir: &Path, file: &str, content: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn engine(repo: &Path, runner: &MockRunner) -> Engine {
    Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))))
}

fn run_to_end(engine: &Engine, prompt: &str) -> (RunId, RunState, Vec<Event>) {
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
    let events = engine.events(&run, 0).unwrap().into_iter().map(|r| r.event).collect();
    (run, state, events)
}

fn phases_started(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| {
            if let Event::PhaseStarted { phase, .. } = e {
                Some(phase.as_str())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn without_config_a_run_goes_from_a_proposal_to_a_checked_result() {
    let repo = git_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));

    let phases = ralph_core::pipeline::names();
    let (_, state, events) = run_to_end(&engine, "add a thing");

    assert_eq!(
        phases,
        [
            "proposal",
            "plan",
            "tests",
            "red",
            "implement",
            "checks",
            "review",
            "recheck",
            "result",
            "publish"
        ]
    );
    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(
        phases_started(&events),
        [
            "proposal",
            "plan",
            "tests",
            "red",
            "implement",
            "checks",
            "review",
            "recheck",
            "result",
            "publish"
        ]
    );
}

#[test]
fn the_agent_is_prompted_with_the_phases_fragment_including_repo_overrides() {
    let repo = git_repo();
    write(
        repo.path(),
        ".ralph/fragments/implement.md",
        "HOUSE RULES. Task: {{ prompt }}. Phase: {{ phase }}.",
    );
    let runner = MockRunner::with_lines(["x"]);

    run_to_end(&engine(repo.path(), &runner), "add a logout button");

    assert!(
        runner
            .prompts()
            .contains(&"HOUSE RULES. Task: add a logout button. Phase: implement.".to_owned())
    );
}

#[test]
fn a_passing_gate_lets_the_run_complete_and_records_each_check() {
    let repo = git_repo();
    write(
        repo.path(),
        ".ralph/config.toml",
        "[commands]\ntest = \"test -f made-by-runner.txt\"\n",
    );
    let runner = MockRunner::with_lines(["x"]).touching("made-by-runner.txt");

    let (_, state, events) = run_to_end(&engine(repo.path(), &runner), "add a thing");

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::CheckFinished { command, passed: true, .. } if command == "test")),
        "{events:?}"
    );
}

#[test]
fn a_check_that_keeps_failing_stops_the_run_there_with_the_commands_output() {
    let repo = git_repo();
    write(
        repo.path(),
        ".ralph/config.toml",
        "[commands]\nlint = \"echo 'unused variable x' && exit 3\"\n",
    );
    let runner = MockRunner::with_lines(["x"]);

    let (_, state, events) = run_to_end(&engine(repo.path(), &runner), "add a thing");

    assert_eq!(state.status, Status::Failed);
    let error = state.error.unwrap();
    assert!(error.contains("lint"), "{error}");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::CheckFinished { passed: false, output, .. } if output.contains("unused variable x"))),
        "{events:?}"
    );
    assert_eq!(phases_started(&events).last(), Some(&"checks"));
}

#[test]
fn steps_written_in_the_config_are_rejected_before_any_run_is_created() {
    let repo = git_repo();
    write(
        repo.path(),
        ".ralph/config.toml",
        "[[pipeline]]\nname = \"a\"\nkind = \"agent\"\nprompt = \"implement\"\n",
    );
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));

    let err = engine
        .dispatch(Command::StartRun {
            prompt: "x".into(),
            auto: true,
            pause: false,
        })
        .unwrap_err();

    assert!(matches!(err, Error::Config { .. }), "{err}");
    assert!(err.to_string().contains("pipeline"), "{err}");
    assert!(engine.runs().unwrap().is_empty());
}

#[test]
fn checks_the_repository_does_not_have_are_skipped() {
    let repo = git_repo();

    let (_, state, events) = run_to_end(&engine(repo.path(), &MockRunner::with_lines(["x"])), "x");

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(!events.iter().any(|e| matches!(e, Event::CheckStarted { .. })));
}

#[test]
fn cancelling_during_a_gate_stops_the_running_check() {
    let repo = git_repo();
    write(repo.path(), ".ralph/config.toml", "[commands]\ntest = \"sleep 30\"\n");
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));
    let Outcome::RunStarted { run } = engine
        .dispatch(Command::StartRun {
            prompt: "x".into(),
            auto: true,
            pause: false,
        })
        .unwrap()
    else {
        panic!()
    };
    while !engine
        .events(&run, 0)
        .unwrap()
        .iter()
        .any(|r| matches!(r.event, Event::CheckStarted { .. }))
    {
        std::thread::sleep(Duration::from_millis(10));
    }

    engine.dispatch(Command::CancelRun { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, Duration::from_secs(5)).unwrap();

    assert_eq!(state.status, Status::Cancelled);
}
