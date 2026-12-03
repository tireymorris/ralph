#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::slice::Slice;
use ralph_core::state::{RunState, Status, Waiting};
use ralph_core::testkit::git_repo;

const WAIT: Duration = Duration::from_secs(10);
const TWO_SLICES: &str = r#"
[[slice]]
name = "Show the total"
outcome = "A shopper sees the cart total."
tests = ["the total is the sum of the prices"]

[[slice]]
name = "Apply a discount"
outcome = "A shopper with a code pays less."
tests = ["a valid code reduces the total", "an unknown code is rejected"]
"#;
const NO_TESTS: &str = "[[slice]]\nname = \"Show the total\"\noutcome = \"A shopper sees the cart total.\"\ntests = []\n";

fn engine(repo: &Path, runner: &MockRunner) -> Engine {
    Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))))
}

fn start(engine: &Engine, auto: bool) -> RunId {
    let command = Command::StartRun {
        prompt: "add a thing".into(),
        auto,
        pause: false,
    };
    let Outcome::RunStarted { run } = engine.dispatch(command).unwrap() else {
        panic!()
    };
    run
}

fn at_plan_approval(engine: &Engine, run: &RunId) -> RunState {
    engine.wait_until_settled(run, WAIT).unwrap();
    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    engine.wait_until_settled(run, WAIT).unwrap()
}

fn slice_list(state: &RunState) -> &str {
    match &state.waiting {
        Some(Waiting::Approval { artifact, content, .. }) if artifact == "plan" => content,
        other => panic!("not waiting for the plan: {other:?}"),
    }
}

#[test]
fn the_plan_is_split_into_slices_and_both_wait_for_one_approval() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]).writing("slices", TWO_SLICES);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);

    let state = at_plan_approval(&engine, &run);

    let listed = slice_list(&state);
    let (first, second) = (
        listed.find("1. Show the total").unwrap(),
        listed.find("2. Apply a discount").unwrap(),
    );
    assert!(first < second, "{listed}");
    assert!(
        listed.contains("A shopper with a code pays less.") && listed.contains("an unknown code is rejected"),
        "{listed}"
    );
    assert!(state.slices.is_empty(), "slices are not recorded until they are approved");
    assert!(listed.starts_with("## Approach\nmock approach"), "{listed}");
    let slicing = runner
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("splitting a plan"))
        .unwrap();
    assert!(slicing.contains("mock approach"), "the slicing agent reads the plan");
}

#[test]
fn approved_slices_are_recorded_on_the_run_and_given_to_the_implementation() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]).writing("slices", TWO_SLICES);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);
    at_plan_approval(&engine, &run);

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let names: Vec<&str> = state.slices.iter().map(|state| state.slice.name.as_str()).collect();
    assert_eq!(names, ["Show the total", "Apply a discount"]);
    assert_eq!(
        state.slices[1].slice,
        Slice {
            name: "Apply a discount".into(),
            outcome: "A shopper with a code pays less.".into(),
            tests: vec!["a valid code reduces the total".into(), "an unknown code is rejected".into()],
        }
    );
    let implement = runner
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("You are implementing"))
        .unwrap();
    assert!(implement.contains("2. Apply a discount"), "{implement}");
}

#[test]
fn an_invalid_slice_list_goes_back_to_the_agent_with_the_problem() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]).writing_in_turn("slices", [NO_TESTS, TWO_SLICES]);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);

    let state = at_plan_approval(&engine, &run);

    assert!(slice_list(&state).contains("2. Apply a discount"));
    let prompts = runner.prompts();
    assert!(prompts.iter().any(|prompt| prompt.contains("\"Show the total\" has no tests")));
}

#[test]
fn a_slice_list_that_stays_invalid_fails_the_run() {
    let repo = git_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]).writing("slices", "this is not a list"));
    let run = start(&engine, true);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("slice list"));
}

#[test]
fn a_plan_sent_back_is_rewritten_with_the_feedback_and_split_again() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]).writing("slices", TWO_SLICES);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);
    at_plan_approval(&engine, &run);

    let feedback = "merge these into one slice".to_owned();
    engine
        .dispatch(Command::Revise {
            run: run.clone(),
            feedback,
        })
        .unwrap();
    let state = engine.wait_until_settled(&run, WAIT).unwrap();

    slice_list(&state);
    let prompts = runner.prompts();
    let rewrite = prompts.iter().find(|prompt| prompt.contains("merge these into one slice")).unwrap();
    assert!(
        rewrite.contains("You are planning the code") && rewrite.contains("mock approach"),
        "{rewrite}"
    );
    assert_eq!(prompts.iter().filter(|prompt| prompt.contains("splitting a plan")).count(), 2);
}

#[test]
fn an_auto_run_records_its_slices_without_waiting() {
    let repo = git_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]).writing("slices", TWO_SLICES));
    let run = start(&engine, true);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(state.slices.len(), 2);
}
