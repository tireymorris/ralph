#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::error::Error;
use ralph_core::event::Event;
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::state::Status;

const WAIT: Duration = Duration::from_secs(5);

fn engine(dir: &tempfile::TempDir, runner: MockRunner) -> Engine {
    Engine::with_spawner(dir.path(), Box::new(ThreadSpawner::new(Arc::new(runner))))
}

fn start(engine: &Engine, prompt: &str) -> RunId {
    match engine
        .dispatch(Command::StartRun {
            prompt: prompt.into(),
            auto: true,
        })
        .unwrap()
    {
        Outcome::RunStarted { run } => run,
        other => panic!("unexpected outcome {other:?}"),
    }
}

fn events(engine: &Engine, run: &RunId) -> Vec<Event> {
    engine.events(run, 0).unwrap().into_iter().map(|r| r.event).collect()
}

#[test]
fn a_started_run_streams_runner_output_and_completes() {
    let dir = ralph_core::testkit::git_repo();
    let engine = engine(&dir, MockRunner::with_lines(["one", "two"]));

    let run = start(&engine, "add a thing");
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed);
    assert_eq!(state.prompt, "add a thing");
    let events = events(&engine, &run);
    let created = Event::RunCreated {
        prompt: "add a thing".into(),
        auto: true,
    };
    assert_eq!(events[..2], [created, Event::RunStarted]);
    assert_eq!(events.last(), Some(&Event::RunCompleted));
    let output: Vec<&Event> = events
        .iter()
        .filter(|e| matches!(e, Event::Output { text } if text == "one" || text == "two"))
        .collect();
    assert_eq!(
        output.len(),
        6,
        "the plan, the tests and the implementation each print their output"
    );
}

#[test]
fn cancelling_a_running_run_stops_it() {
    let dir = ralph_core::testkit::git_repo();
    let runner = MockRunner::with_lines(std::iter::repeat_n("tick", 1000)).delay(Duration::from_millis(5));
    let engine = engine(&dir, runner);

    let run = start(&engine, "long job");
    engine.dispatch(Command::CancelRun { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Cancelled);
    let events = events(&engine, &run);
    assert!(events.contains(&Event::CancelRequested));
    assert_eq!(events.last(), Some(&Event::RunCancelled));
    assert!(events.len() < 1000);
}

#[test]
fn a_runner_failure_fails_the_run_with_its_error() {
    let dir = ralph_core::testkit::git_repo();
    let engine = engine(&dir, MockRunner::with_lines(["partial"]).failing("boom"));

    let run = start(&engine, "doomed");
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Failed);
    assert_eq!(state.error.as_deref(), Some("boom"));
}

#[test]
fn a_blank_prompt_is_rejected_and_creates_no_run() {
    let dir = ralph_core::testkit::git_repo();
    let engine = engine(&dir, MockRunner::with_lines(["x"]));

    let err = engine
        .dispatch(Command::StartRun {
            prompt: "  ".into(),
            auto: true,
        })
        .unwrap_err();

    assert!(matches!(err, Error::EmptyPrompt));
    assert!(engine.runs().unwrap().is_empty());
}

#[test]
fn a_finished_run_cannot_be_cancelled() {
    let dir = ralph_core::testkit::git_repo();
    let engine = engine(&dir, MockRunner::with_lines(["x"]));
    let run = start(&engine, "quick");
    engine.wait_until_finished(&run, WAIT).unwrap();

    let err = engine.dispatch(Command::CancelRun { run }).unwrap_err();

    assert!(matches!(err, Error::RunFinished { .. }));
}

#[test]
fn runs_are_listed_newest_first() {
    let dir = ralph_core::testkit::git_repo();
    let engine = engine(&dir, MockRunner::with_lines(["x"]));
    let first = start(&engine, "first");
    std::thread::sleep(Duration::from_millis(3));
    let second = start(&engine, "second");

    let ids: Vec<RunId> = engine.runs().unwrap().into_iter().map(|r| r.id).collect();

    assert_eq!(ids, vec![second, first]);
}

#[test]
fn an_unknown_run_is_reported_as_not_found() {
    let dir = ralph_core::testkit::git_repo();
    let engine = engine(&dir, MockRunner::with_lines(["x"]));
    let missing: RunId = "0000-missing".parse().unwrap();

    assert!(matches!(engine.run(&missing).unwrap_err(), Error::RunNotFound { .. }));
}

#[test]
fn run_ids_that_could_escape_the_run_directory_are_rejected() {
    assert!("../outside".parse::<RunId>().is_err());
    assert!("a/b".parse::<RunId>().is_err());
    assert!("".parse::<RunId>().is_err());
}

#[test]
fn event_records_have_a_stable_json_shape_for_agents() {
    let dir = ralph_core::testkit::git_repo();
    let engine = engine(&dir, MockRunner::with_lines(["hi"]));
    let run = start(&engine, "p");
    engine.wait_until_finished(&run, WAIT).unwrap();

    let records = engine.events(&run, 0).unwrap();
    let (index, record) = records
        .iter()
        .enumerate()
        .find(|(_, r)| matches!(&r.event, Event::Output { text } if text == "hi"))
        .unwrap();
    let json = serde_json::to_value(record).unwrap();

    assert_eq!(json["seq"], index as u64);
    assert_eq!(json["type"], "output");
    assert_eq!(json["text"], "hi");
    assert!(json["at_ms"].is_u64());
}
