#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::compare::{Kind, Verdict};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::event::Event;
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::state::{RunState, Status, Waiting};
use ralph_core::testkit::{git, git_repo};

const WAIT: Duration = Duration::from_secs(10);
const FILES: &str = "[[step]]\nrun = \"ls\"\nsnapshot = \"listing\"\n";
const INTENDED: &str = "- `files/listing`: intended, the task adds this file\n";
const REGRESSION: &str = "- `files/listing`: regression, nothing asked for a new file\n";
const SENT_BACK: &str = "Replaying the user flows showed differences";

fn repo_with(flows: &[(&str, &str)]) -> tempfile::TempDir {
    let repo = git_repo();
    fs::create_dir_all(repo.path().join(".ralph/flows")).unwrap();
    for (name, text) in flows {
        fs::write(repo.path().join(".ralph/flows").join(format!("{name}.toml")), text).unwrap();
    }
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "configure ralph"]);
    repo
}

fn engine(repo: &Path, runner: &MockRunner) -> Engine {
    Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))))
}

fn start(engine: &Engine, auto: bool) -> (RunId, RunState) {
    let command = Command::StartRun {
        prompt: "add a thing".into(),
        auto,
        pause: false,
    };
    let Outcome::RunStarted { run } = engine.dispatch(command).unwrap() else {
        panic!()
    };
    let mut state = engine.wait_until_settled(&run, WAIT).unwrap();
    while matches!(&state.waiting, Some(Waiting::Approval { artifact, .. }) if artifact == "proposal" || artifact == "plan") {
        engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
        state = engine.wait_until_settled(&run, WAIT).unwrap();
    }
    (run, state)
}

fn approval(state: &RunState) -> (&str, &str) {
    match &state.waiting {
        Some(Waiting::Approval { artifact, content, .. }) => (artifact.as_str(), content.as_str()),
        other => panic!(
            "not waiting for approval: {other:?}, status {:?}, error {:?}",
            state.status, state.error
        ),
    }
}

fn noted(engine: &Engine, run: &RunId, needle: &str) -> bool {
    let events = engine.events(run, 0).unwrap();
    events
        .iter()
        .any(|record| matches!(&record.event, Event::Output { text } if text.contains(needle)))
}

fn adding_a_file() -> MockRunner {
    MockRunner::with_lines(["x"]).touching_when("You are implementing", "extra.txt")
}

#[test]
fn flows_that_show_the_same_before_and_after_the_change_need_no_approval() {
    let repo = repo_with(&[("files", FILES)]);
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));

    let (run, state) = start(&engine, false);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let targets: Vec<&str> = state.flows.iter().map(|flow| flow.target.as_str()).collect();
    assert_eq!(targets, ["change", "base"]);
    assert!(state.differences.is_empty());
    let events = engine.events(&run, 0).unwrap();
    assert!(
        events
            .iter()
            .any(|record| record.event.describe().contains("no differences between before and after"))
    );
}

#[test]
fn a_difference_is_sorted_by_an_agent_and_waits_for_a_person() {
    let repo = repo_with(&[("files", FILES)]);
    let runner = adding_a_file().writing("verification", INTENDED);
    let engine = engine(repo.path(), &runner);

    let (run, state) = start(&engine, false);

    let (artifact, content) = approval(&state);
    assert_eq!(artifact, "differences");
    assert!(content.contains("files/listing") && content.contains("+extra.txt"), "{content}");
    assert!(
        content.contains("**Intended**") && content.contains("the task adds this file"),
        "{content}"
    );
    assert_eq!(state.differences.len(), 1);
    assert_eq!(
        (state.differences[0].difference.kind, state.differences[0].verdict),
        (Kind::Changed, Some(Verdict::Intended))
    );
    assert!(!state.differences[0].accepted);
    let triage = runner
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("Sort each difference"))
        .unwrap();
    assert!(triage.contains("+extra.txt") && triage.contains("add a thing"), "{triage}");

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(state.differences[0].accepted);
}

#[test]
fn an_accepted_difference_is_not_asked_about_again() {
    let repo = repo_with(&[("files", FILES)]);
    let engine = engine(repo.path(), &adding_a_file().writing("verification", INTENDED));
    let (first, _) = start(&engine, false);
    engine.dispatch(Command::Approve { run: first.clone() }).unwrap();
    engine.wait_until_finished(&first, WAIT).unwrap();

    let (second, state) = start(&engine, false);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(state.differences[0].accepted);
    assert!(noted(&engine, &second, "1 difference accepted earlier"));
}

#[test]
fn differences_sent_back_go_to_the_agent_with_the_feedback_and_are_verified_again() {
    let repo = repo_with(&[("files", FILES)]);
    let runner = adding_a_file()
        .writing("verification", INTENDED)
        .removing_when(SENT_BACK, "extra.txt");
    let engine = engine(repo.path(), &runner);
    let (run, _) = start(&engine, false);

    let revise = Command::Revise {
        run: run.clone(),
        feedback: "the task does not need a new file".into(),
    };
    engine.dispatch(revise).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(state.differences.is_empty());
    let fix = runner.prompts().into_iter().find(|prompt| prompt.contains(SENT_BACK)).unwrap();
    assert!(
        fix.contains("the task does not need a new file") && fix.contains("+extra.txt"),
        "{fix}"
    );
}

#[test]
fn an_unattended_run_accepts_differences_the_agent_calls_intended() {
    let repo = repo_with(&[("files", FILES)]);
    let engine = engine(repo.path(), &adding_a_file().writing("verification", INTENDED));

    let (_, state) = start(&engine, true);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(state.differences[0].accepted);
}

#[test]
fn an_unattended_run_sends_possible_regressions_back_and_fails_when_they_remain() {
    let fixed = repo_with(&[("files", FILES)]);
    let stuck = repo_with(&[("files", FILES)]);
    let fixing = adding_a_file()
        .writing("verification", REGRESSION)
        .removing_when(SENT_BACK, "extra.txt");
    let ignoring = adding_a_file().writing("verification", REGRESSION);

    let (_, recovered) = start(&engine(fixed.path(), &fixing), true);
    let (_, failed) = start(&engine(stuck.path(), &ignoring), true);

    assert_eq!(recovered.status, Status::Completed, "{:?}", recovered.error);
    assert_eq!(failed.status, Status::Failed);
    let error = failed.error.unwrap();
    assert!(error.contains("possible regression") && error.contains("files/listing"), "{error}");
}

#[test]
fn a_report_without_a_verdict_for_every_difference_goes_back_to_the_agent() {
    let repo = repo_with(&[("files", FILES)]);
    let runner = adding_a_file().writing_in_turn("verification", ["It all looks fine.\n", INTENDED]);
    let engine = engine(repo.path(), &runner);

    let (run, state) = start(&engine, false);

    assert_eq!(approval(&state).0, "differences");
    assert!(noted(&engine, &run, "no verdict for files/listing"));
}

#[test]
fn a_flow_that_only_works_after_the_change_shows_its_snapshots_as_new() {
    let flow = "[[step]]\nrun = \"cat extra.txt\"\nsnapshot = \"contents\"\n";
    let repo = repo_with(&[("extra", flow)]);
    let runner = adding_a_file().writing("verification", "- `extra/contents`: intended, new file\n");
    let engine = engine(repo.path(), &runner);

    let (run, state) = start(&engine, false);

    assert_eq!(approval(&state).0, "differences");
    assert_eq!(state.differences[0].difference.kind, Kind::OnlyOnChange);
    assert!(noted(&engine, &run, "flow extra does not complete before the change"));
}
