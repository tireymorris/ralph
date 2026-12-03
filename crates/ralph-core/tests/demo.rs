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
use ralph_core::testkit::{classic_repo, git};

const WAIT: Duration = Duration::from_secs(10);
const PIPELINE: &str = r#"
[[pipeline]]
name = "implement"
kind = "agent"
prompt = "implement"

[[pipeline]]
name = "demo"
kind = "demo"
"#;
const HELLO: &str = "[[step]]\nrun = \"echo hello\"\n";
const SHOWN: &str = "demo = true\n\n[[step]]\nrun = \"echo always shown\"\n";

fn repo_with(flows: &[(&str, &str)]) -> tempfile::TempDir {
    let repo = classic_repo();
    fs::create_dir_all(repo.path().join(".ralph/flows")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), PIPELINE).unwrap();
    for (name, text) in flows {
        fs::write(repo.path().join(".ralph/flows").join(format!("{name}.toml")), text).unwrap();
    }
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "configure ralph"]);
    repo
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
    let events = engine.events(&run, 0).unwrap().into_iter().map(|record| record.event).collect();
    (state, events)
}

fn noted(events: &[Event], needle: &str) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::Output { text } if text.contains(needle)))
}

#[test]
fn flows_the_run_added_or_changed_are_recorded_as_its_demo() {
    let repo = repo_with(&[("old", HELLO), ("edited", HELLO)]);
    let runner = MockRunner::with_lines(["x"])
        .writing_file(".ralph/flows/new.toml", "[[step]]\nrun = \"echo brand new\"\n")
        .writing_file(".ralph/flows/edited.toml", "[[step]]\nrun = \"echo edited\"\n");

    let (state, _) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let flows: Vec<&str> = state.demos.iter().map(|demo| demo.flow.as_str()).collect();
    assert_eq!(flows, ["edited", "new"]);
    let transcript = fs::read_to_string(state.demos[1].transcript.as_ref().unwrap()).unwrap();
    assert_eq!(transcript, "$ echo brand new\nbrand new\n");
}

#[test]
fn a_flow_marked_as_a_demo_is_always_recorded() {
    let repo = repo_with(&[("old", HELLO), ("tour", SHOWN)]);

    let (state, _) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    let flows: Vec<&str> = state.demos.iter().map(|demo| demo.flow.as_str()).collect();
    assert_eq!(flows, ["tour"]);
}

#[test]
fn recording_is_skipped_when_the_run_has_nothing_to_show() {
    let repo = repo_with(&[("old", HELLO)]);

    let (state, events) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(state.demos.is_empty());
    assert!(noted(&events, "skipped: the run added or changed no flows"));
}

#[test]
fn a_flow_that_fails_while_being_recorded_does_not_fail_the_run() {
    let repo = repo_with(&[("broken", "demo = true\n\n[[step]]\nrun = \"exit 5\"\n")]);

    let (state, events) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(
        events
            .iter()
            .any(|event| event.describe().contains("demo of broken stopped at step 1"))
    );
}

#[test]
fn the_default_pipeline_records_the_demo_after_verifying() {
    let repo = classic_repo();
    let pipeline = Engine::open(repo.path()).pipeline().unwrap();

    let names: Vec<&str> = pipeline.phases.iter().map(|phase| phase.name.as_str()).collect();
    let demo = names.iter().position(|name| *name == "demo").unwrap();

    assert_eq!((names[demo - 1], names[demo + 1]), ("verify", "publish"));
    assert!(pipeline.describe()[demo].contains("Records a demo of the flows this change added or changed"));
}
