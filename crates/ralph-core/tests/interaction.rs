#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::error::Error;
use ralph_core::event::Event;
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::state::{RunState, Status, Waiting};
use ralph_core::testkit::git_repo;

const WAIT: Duration = Duration::from_secs(10);

fn engine(repo: &Path, runner: &MockRunner) -> Engine {
    Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))))
}

fn start(engine: &Engine, auto: bool) -> RunId {
    let Outcome::RunStarted { run } = engine
        .dispatch(Command::StartRun {
            prompt: "add a thing".into(),
            auto,
            pause: false,
        })
        .unwrap()
    else {
        panic!()
    };
    run
}

fn settle(engine: &Engine, run: &RunId) -> RunState {
    engine.wait_until_settled(run, WAIT).unwrap()
}

fn waiting_for(state: &RunState) -> &str {
    match &state.waiting {
        Some(Waiting::Approval { artifact, .. }) => artifact,
        other => panic!("not waiting for approval: {other:?}, error {:?}", state.error),
    }
}

#[test]
fn the_approved_proposal_and_plan_are_handed_to_the_implementation() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);

    assert_eq!(waiting_for(&settle(&engine, &run)), "proposal");
    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    assert_eq!(waiting_for(&settle(&engine, &run)), "plan");
    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(state.waiting, None);
    let implement = runner
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("You are implementing"))
        .unwrap();
    assert!(
        implement.contains("mock approach") && implement.contains("mock proposal"),
        "{implement}"
    );
}

#[test]
fn requested_changes_send_the_proposal_back_with_the_feedback() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);
    settle(&engine, &run);
    let before = runner.prompts().len();

    let feedback = "make the button bigger".to_owned();
    engine
        .dispatch(Command::Revise {
            run: run.clone(),
            feedback,
        })
        .unwrap();
    let state = settle(&engine, &run);

    assert_eq!(waiting_for(&state), "proposal");
    let prompts = runner.prompts();
    assert_eq!(prompts.len(), before + 1);
    assert!(prompts[before].contains("make the button bigger"), "{}", prompts[before]);
}

#[test]
fn an_unattended_run_approves_the_proposal_the_plan_and_the_result_itself() {
    let repo = git_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));
    let run = start(&engine, true);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let events = engine.events(&run, 0).unwrap();
    assert!(!events.iter().any(|r| matches!(r.event, Event::ApprovalRequested { .. })));
}

#[test]
fn replies_are_only_accepted_when_the_run_is_waiting_for_them() {
    let repo = git_repo();
    let working = MockRunner::with_lines(std::iter::repeat_n("tick", 2000)).delay(Duration::from_millis(5));
    let engine = engine(repo.path(), &working);
    let run = start(&engine, false);

    let approve = engine.dispatch(Command::Approve { run: run.clone() }).unwrap_err();

    assert!(matches!(approve, Error::NotWaiting { .. }), "{approve}");
    assert_eq!(approve.to_string(), format!("run {run} is not waiting for approval"));
    engine.dispatch(Command::CancelRun { run: run.clone() }).unwrap();
    engine.wait_until_finished(&run, WAIT).unwrap();
}

#[test]
fn requesting_changes_needs_words() {
    let repo = git_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));
    let run = start(&engine, false);
    settle(&engine, &run);

    let blank = engine
        .dispatch(Command::Revise {
            run: run.clone(),
            feedback: "  ".into(),
        })
        .unwrap_err();

    assert!(matches!(blank, Error::EmptyFeedback), "{blank}");
}

#[test]
fn a_waiting_run_can_be_cancelled() {
    let repo = git_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));
    let run = start(&engine, false);
    settle(&engine, &run);

    engine.dispatch(Command::CancelRun { run: run.clone() }).unwrap();

    assert_eq!(engine.wait_until_finished(&run, WAIT).unwrap().status, Status::Cancelled);
}

#[test]
fn an_agent_that_does_not_write_what_it_was_asked_for_fails_the_run() {
    let repo = git_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]).writing_nothing());
    let run = start(&engine, true);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("did not write the proposal"));
}
