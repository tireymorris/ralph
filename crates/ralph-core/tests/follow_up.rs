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
use ralph_core::state::{SliceStatus, Status};
use ralph_core::testkit::{classic_repo, git};

const WAIT: Duration = Duration::from_secs(20);
const FEEDBACK: &str = "Round the total to two decimals";
const PER_SLICE: [&str; 6] = ["tests", "red", "implement", "checks", "review", "recheck"];
const TWO_SLICES: &str = r#"
[[slice]]
name = "Show the total"
outcome = "A shopper sees the cart total."
tests = ["the total is the sum of the prices"]

[[slice]]
name = "Apply a discount"
outcome = "A shopper with a code pays less."
tests = ["a valid code reduces the total"]
"#;

const STACK_PIPELINE: &str = r#"
[[pipeline]]
name = "slices"
kind = "slices"
prompt = "slices"

[[pipeline]]
name = "implement"
kind = "agent"
prompt = "implement"
per_slice = true

[[pipeline]]
name = "publish"
kind = "publish"
prompt = "pr-description"
approve = false
command = ["echo", "https://example.test/{branch}"]
"#;

fn runner() -> MockRunner {
    MockRunner::with_lines(["x"]).writing("slices", TWO_SLICES).committing()
}

fn engine(repo: &Path, runner: &MockRunner) -> Engine {
    Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))))
}

fn start(engine: &Engine) -> RunId {
    let command = Command::StartRun {
        prompt: "add a thing".into(),
        auto: true,
        pause: false,
    };
    let Outcome::RunStarted { run } = engine.dispatch(command).unwrap() else {
        panic!()
    };
    run
}

fn follow_up(engine: &Engine, run: &RunId, feedback: &str) -> Result<Outcome, Error> {
    engine.dispatch(Command::FollowUp {
        run: run.clone(),
        feedback: feedback.into(),
    })
}

fn timeline(engine: &Engine, run: &RunId) -> Vec<String> {
    let events = engine.events(run, 0).unwrap();
    let from = events
        .iter()
        .rposition(|record| matches!(record.event, Event::FollowUpRequested { .. }))
        .unwrap_or(0);
    events[from..]
        .iter()
        .filter_map(|record| match &record.event {
            Event::SliceStarted { index, .. } => Some(format!("slice {index} started")),
            Event::SliceCompleted { index } => Some(format!("slice {index} completed")),
            Event::PhaseStarted { phase, .. } => Some(phase.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn feedback_on_a_completed_run_is_built_as_one_more_slice_on_top_of_the_stack() {
    let repo = classic_repo();
    let runner = runner();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine);
    engine.wait_until_finished(&run, WAIT).unwrap();

    let outcome = follow_up(&engine, &run, FEEDBACK).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(outcome, Outcome::FollowUpStarted { run: run.clone() });
    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let mut expected = vec!["slice 3 started"];
    expected.extend(PER_SLICE);
    expected.extend(["slice 3 completed", "verify", "demo", "publish"]);
    assert_eq!(timeline(&engine, &run), expected);

    assert_eq!(state.slices.len(), 3);
    let added = &state.slices[2];
    assert_eq!((added.slice.outcome.as_str(), added.status), (FEEDBACK, SliceStatus::Built));
    let (second, third) = (
        format!("ralph/{run}-2-apply-a-discount"),
        format!("ralph/{run}-3-round-the-total-to-two-decimals"),
    );
    assert_eq!(added.branch.as_deref(), Some(third.as_str()));
    assert_ne!(git(repo.path(), &["rev-parse", &second]), git(repo.path(), &["rev-parse", &third]));
    git(repo.path(), &["merge-base", "--is-ancestor", &second, &third]);
    assert!(
        runner
            .prompts()
            .iter()
            .any(|prompt| prompt.contains("slice 3 of 3") && prompt.contains(FEEDBACK))
    );
}

#[test]
fn a_follow_up_opens_a_pull_request_only_for_the_new_slice() {
    let repo = classic_repo();
    let origin = tempfile::tempdir().unwrap();
    git(origin.path(), &["init", "-q", "--bare"]);
    git(repo.path(), &["remote", "add", "origin", origin.path().to_str().unwrap()]);
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), STACK_PIPELINE).unwrap();
    let engine = engine(repo.path(), &runner());
    let run = start(&engine);
    let first = engine.wait_until_finished(&run, WAIT).unwrap();
    assert_eq!(first.pull_requests.len(), 2, "{:?}", first.error);

    follow_up(&engine, &run, FEEDBACK).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let third = format!("https://example.test/ralph/{run}-3-round-the-total-to-two-decimals");
    assert_eq!(state.pull_requests.len(), 3);
    assert_eq!(state.slices[2].pull_request.as_deref(), Some(third.as_str()));
}

#[test]
fn feedback_on_a_failed_run_continues_from_where_it_stopped() {
    let repo = classic_repo();
    let runner = runner().failing_when("slice 2 of 2", "keep it small");
    let engine = engine(repo.path(), &runner);
    let run = start(&engine);
    let failed = engine.wait_until_finished(&run, WAIT).unwrap();
    assert_eq!(failed.status, Status::Failed);

    follow_up(&engine, &run, "keep it small").unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(state.error, None);
    let mut expected = vec!["slice 2 started"];
    expected.extend(PER_SLICE);
    expected.extend(["slice 2 completed", "verify", "demo", "publish"]);
    assert_eq!(timeline(&engine, &run), expected);
    assert_eq!(state.slices.len(), 2);
    assert!(state.slices.iter().all(|slice| slice.status == SliceStatus::Built));
}

#[test]
fn a_cancelled_run_can_be_continued_with_feedback() {
    let repo = classic_repo();
    let runner = MockRunner::with_lines(std::iter::repeat_n("tick", 2000))
        .delay(Duration::from_millis(5))
        .finishing_when("go faster");
    let engine = engine(repo.path(), &runner);
    let run = start(&engine);
    engine.dispatch(Command::CancelRun { run: run.clone() }).unwrap();
    assert_eq!(engine.wait_until_finished(&run, WAIT).unwrap().status, Status::Cancelled);

    follow_up(&engine, &run, "go faster").unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
}

#[test]
fn only_a_finished_run_takes_a_follow_up_and_it_needs_words() {
    let repo = classic_repo();
    let runner = MockRunner::with_lines(std::iter::repeat_n("tick", 2000)).delay(Duration::from_millis(5));
    let engine = engine(repo.path(), &runner);
    let run = start(&engine);

    assert!(matches!(follow_up(&engine, &run, FEEDBACK), Err(Error::RunNotFinished { .. })));
    engine.dispatch(Command::CancelRun { run: run.clone() }).unwrap();
    engine.wait_until_finished(&run, WAIT).unwrap();
    assert!(matches!(follow_up(&engine, &run, "  "), Err(Error::EmptyFeedback)));
}
