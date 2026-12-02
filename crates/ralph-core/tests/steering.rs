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
use ralph_core::state::Status;
use ralph_core::testkit::git_repo;

const WAIT: Duration = Duration::from_secs(15);
const NOTE: &str = "use the blue one";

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

fn steer(engine: &Engine, run: &RunId, note: &str) -> Result<Outcome, Error> {
    engine.dispatch(Command::Steer {
        run: run.clone(),
        note: note.into(),
    })
}

fn slow_until_told() -> MockRunner {
    MockRunner::with_lines(std::iter::repeat_n("tick", 2000))
        .delay(Duration::from_millis(5))
        .finishing_when(NOTE)
}

#[test]
fn a_note_sent_to_a_running_run_restarts_the_agent_with_the_note() {
    let repo = git_repo();
    let runner = slow_until_told();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine);
    while runner.prompts().is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }

    let outcome = steer(&engine, &run, &format!("  {NOTE}  ")).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(outcome, Outcome::Steered { run: run.clone() });
    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(state.notes, [NOTE]);
    let events: Vec<Event> = engine.events(&run, 0).unwrap().into_iter().map(|record| record.event).collect();
    assert!(events.contains(&Event::Steered { note: NOTE.into() }));
    let prompts = runner.prompts();
    assert!(!prompts[0].contains(NOTE));
    assert!(prompts[1..].iter().all(|prompt| prompt.contains(NOTE)), "every later agent is told");
    let opening = |prompt: &str| prompt.lines().next().map(str::to_owned);
    assert_eq!(opening(&prompts[0]), opening(&prompts[1]), "the interrupted step starts again");
}

#[test]
fn a_finished_run_cannot_be_steered_and_a_note_needs_words() {
    let repo = git_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));
    let run = start(&engine);

    assert!(matches!(steer(&engine, &run, "   "), Err(Error::EmptyFeedback)));
    engine.wait_until_finished(&run, WAIT).unwrap();
    assert!(matches!(steer(&engine, &run, NOTE), Err(Error::RunFinished { .. })));
}
