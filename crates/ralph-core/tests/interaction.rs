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
use ralph_core::runner::{MOCK_DESIGN, MockRunner};
use ralph_core::state::{RunState, Status, Waiting};
use ralph_core::testkit::classic_repo;

const WAIT: Duration = Duration::from_secs(10);
const QUESTIONS: &str = "Some thoughts first.\n- Which database?\n- Should it be behind a flag?\n";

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

fn asking() -> MockRunner {
    MockRunner::with_lines(["x"]).writing("clarify-questions", QUESTIONS)
}

#[test]
fn a_run_asks_its_questions_and_uses_the_answers() {
    let repo = classic_repo();
    let runner = asking();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);

    let state = settle(&engine, &run);
    assert_eq!(state.status, Status::Waiting);
    assert_eq!(
        state.waiting,
        Some(Waiting::Answers {
            phase: "clarify".into(),
            questions: vec!["Which database?".into(), "Should it be behind a flag?".into()],
        })
    );

    let answers = vec!["postgres".into(), "no flag".into()];
    engine.dispatch(Command::AnswerQuestions { run: run.clone(), answers }).unwrap();
    let state = settle(&engine, &run);

    assert!(matches!(state.waiting, Some(Waiting::Approval { .. })), "{state:?}");
    let plan_prompt = runner.prompts().pop().unwrap();
    assert!(
        plan_prompt.contains("Which database?") && plan_prompt.contains("postgres"),
        "{plan_prompt}"
    );
}

#[test]
fn a_run_with_no_questions_goes_straight_to_the_design() {
    let repo = classic_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]).writing("clarify-questions", ""));
    let run = start(&engine, false);

    let state = settle(&engine, &run);

    assert!(matches!(state.waiting, Some(Waiting::Approval { .. })), "{state:?}");
}

#[test]
fn an_approved_design_is_handed_to_the_implementation() {
    let repo = classic_repo();
    let runner = MockRunner::with_lines(["x"]);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);

    let state = settle(&engine, &run);
    assert_eq!(
        state.waiting,
        Some(Waiting::Approval {
            phase: "design".into(),
            artifact: "design".into(),
            content: MOCK_DESIGN.into(),
        })
    );

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    settle(&engine, &run);
    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(state.waiting, None);
    assert!(runner.prompts().pop().unwrap().contains("mock architecture"));
}

#[test]
fn requested_changes_send_the_design_back_with_the_feedback() {
    let repo = classic_repo();
    let runner = MockRunner::with_lines(["x"]);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);
    settle(&engine, &run);
    let before = runner.prompts().len();

    let feedback = "split it into two steps".to_owned();
    engine
        .dispatch(Command::Revise {
            run: run.clone(),
            feedback,
        })
        .unwrap();
    let state = settle(&engine, &run);

    assert!(matches!(state.waiting, Some(Waiting::Approval { .. })), "{state:?}");
    let prompts = runner.prompts();
    assert_eq!(prompts.len(), before + 1);
    assert!(prompts[before].contains("split it into two steps"), "{}", prompts[before]);
}

#[test]
fn an_auto_run_asks_nothing_and_approves_its_own_design() {
    let repo = classic_repo();
    let runner = asking();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, true);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let events = engine.events(&run, 0).unwrap();
    assert!(
        !events
            .iter()
            .any(|r| matches!(r.event, Event::QuestionsAsked { .. } | Event::ApprovalRequested { .. }))
    );
    assert!(!runner.prompts().iter().any(|prompt| prompt.contains("there is nothing to ask")));
}

#[test]
fn replies_are_only_accepted_when_the_run_is_waiting_for_them() {
    let repo = classic_repo();
    let engine = engine(repo.path(), &asking());
    let run = start(&engine, false);
    settle(&engine, &run);

    let approve = engine.dispatch(Command::Approve { run: run.clone() }).unwrap_err();
    let short = engine
        .dispatch(Command::AnswerQuestions {
            run: run.clone(),
            answers: vec!["one".into()],
        })
        .unwrap_err();

    assert!(matches!(approve, Error::NotWaiting { .. }), "{approve}");
    assert_eq!(approve.to_string(), format!("run {run} is not waiting for approval"));
    assert!(matches!(short, Error::AnswerCount { expected: 2, given: 1 }), "{short}");

    engine
        .dispatch(Command::AnswerQuestions {
            run: run.clone(),
            answers: vec!["a".into(), "b".into()],
        })
        .unwrap();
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
    let repo = classic_repo();
    let engine = engine(repo.path(), &asking());
    let run = start(&engine, false);
    settle(&engine, &run);

    engine.dispatch(Command::CancelRun { run: run.clone() }).unwrap();

    assert_eq!(engine.wait_until_finished(&run, WAIT).unwrap().status, Status::Cancelled);
}

#[test]
fn an_agent_that_does_not_write_its_design_fails_the_run() {
    let repo = classic_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]).writing_nothing());
    let run = start(&engine, true);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("design"));
}

#[test]
fn approval_needs_something_to_approve() {
    let repo = classic_repo();
    let config = "[[pipeline]]\nname = \"plan\"\nkind = \"agent\"\nprompt = \"plan\"\napprove = true\n";
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), config).unwrap();
    let engine = engine(repo.path(), &MockRunner::default());

    let err = engine.pipeline().unwrap_err();

    assert!(err.to_string().contains("`approve` needs `produces`"), "{err}");
}
