#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::id::RunId;
use ralph_core::runner::{MOCK_DESIGN, MockRunner};
use ralph_core::state::{Status, Waiting};
use ralph_core::testkit::classic_repo;

const WAIT: Duration = Duration::from_secs(10);
const NO_RISKS: &str =
    "## Outcome\nx\n## Architecture\nx\n## Program design\nx\n## Alternatives\nx\n## Test strategy\nx\nUser interface: no\n";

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

#[test]
fn a_run_designs_the_change_for_approval_before_any_code_is_written() {
    let repo = classic_repo();
    let runner = MockRunner::with_lines(["x"]);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);

    let state = engine.wait_until_settled(&run, WAIT).unwrap();

    assert_eq!(
        state.waiting,
        Some(Waiting::Approval {
            phase: "design".into(),
            artifact: "design".into(),
            content: MOCK_DESIGN.into(),
        })
    );
    let design_prompt = runner.prompts().pop().unwrap();
    for part in ["## Architecture", "## Program design", "## Test strategy", "User interface:"] {
        assert!(design_prompt.contains(part), "the design prompt asks for {part}");
    }
}

#[test]
fn a_design_missing_a_required_part_goes_back_to_the_agent_before_anyone_reviews_it() {
    let repo = classic_repo();
    let runner = MockRunner::with_lines(["x"]).writing_in_turn("design", [NO_RISKS, MOCK_DESIGN]);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);

    let state = engine.wait_until_settled(&run, WAIT).unwrap();

    assert!(
        matches!(&state.waiting, Some(Waiting::Approval { content, .. }) if content == MOCK_DESIGN),
        "{state:?}"
    );
    let retry = runner.prompts().pop().unwrap();
    assert!(retry.contains("missing") && retry.contains("## Risks"), "{retry}");
}

#[test]
fn a_design_that_stays_incomplete_fails_the_run_and_says_what_is_missing() {
    let repo = classic_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]).writing("design", NO_RISKS));
    let run = start(&engine, true);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("## Risks"));
}

#[test]
fn required_parts_need_something_to_be_written() {
    let repo = classic_repo();
    let config = "[[pipeline]]\nname = \"design\"\nkind = \"agent\"\nprompt = \"design\"\nrequires = [\"## Risks\"]\n";
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), config).unwrap();

    let err = Engine::open(repo.path()).pipeline().unwrap_err();

    assert!(err.to_string().contains("`requires` needs `produces`"), "{err}");
}
