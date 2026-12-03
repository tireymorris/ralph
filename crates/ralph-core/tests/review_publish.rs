#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::event::Event;
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::state::{Status, Waiting};
use ralph_core::testkit::{git, git_repo};

const WAIT: Duration = Duration::from_secs(10);
const FINDING: &str = "- cart.py:3: the total is computed twice; compute it once\n";

fn publish_config(command: &str) -> String {
    format!(
        "[publish]
command = {command}
"
    )
}

fn configure(repo: &Path, config: &str) {
    fs::create_dir_all(repo.join(".ralph")).unwrap();
    fs::write(repo.join(".ralph/config.toml"), config).unwrap();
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

fn events(engine: &Engine, run: &RunId) -> Vec<Event> {
    engine.events(run, 0).unwrap().into_iter().map(|r| r.event).collect()
}

fn findings_per_round(events: &[Event]) -> Vec<usize> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::ReviewFinished { findings, .. } => Some(findings.len()),
            _ => None,
        })
        .collect()
}

fn with_origin(repo: &Path) -> tempfile::TempDir {
    let origin = tempfile::tempdir().unwrap();
    git(origin.path(), &["init", "-q", "--bare"]);
    git(repo, &["remote", "add", "origin", origin.path().to_str().unwrap()]);
    origin
}

#[test]
fn review_findings_are_addressed_and_the_change_is_reviewed_again() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]).writing_in_turn("review-findings", [FINDING, ""]);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(findings_per_round(&events(&engine, &run)), [1, 0]);
    let prompts = runner.prompts();
    let asked = |opening: &str| prompts.iter().filter(|prompt| prompt.contains(opening)).count();
    assert_eq!((asked("You are reviewing a change"), asked("the total is computed twice")), (2, 1));
}

#[test]
fn review_stops_after_its_rounds_even_with_findings_left() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]).writing("review-findings", FINDING);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(findings_per_round(&events(&engine, &run)), [1, 1]);
    let addressed = runner
        .prompts()
        .iter()
        .filter(|prompt| prompt.contains("the total is computed twice"))
        .count();
    assert_eq!(
        addressed, 2,
        "each round's findings are addressed, and the last fixes are not reviewed again"
    );
}

#[test]
fn nothing_is_pushed_until_the_pull_request_is_approved() {
    let repo = git_repo();
    let origin = with_origin(repo.path());
    configure(
        repo.path(),
        &publish_config(
            r#"["sh", "-c", "echo \"$1 on $2\"; cat \"$3\"; echo https://example.test/pull/7", "pr", "{title}", "{branch}", "{body_file}"]"#,
        ),
    );
    let runner = MockRunner::with_lines(["x"])
        .touching("thing.txt")
        .committing()
        .writing("pull-request-1", "Add a thing\n\nAdds the thing callers asked for.\n");
    let engine = engine(repo.path(), &runner);
    let run = start(&engine);
    let branch = format!("ralph/{run}-1-mock-slice");

    let state = engine.wait_until_settled(&run, WAIT).unwrap();
    assert!(
        matches!(&state.waiting, Some(Waiting::Approval { content, .. }) if content.contains("into main\n\nAdd a thing")),
        "an auto run still waits before publishing: {state:?}"
    );
    assert_eq!(git(origin.path(), &["branch", "--list", &branch]), "");

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(state.pull_requests, ["https://example.test/pull/7"]);
    assert!(git(origin.path(), &["branch", "--list", &branch]).contains(&branch));
    let log = fs::read_to_string(repo.path().join(format!(".ralph/state/runs/{run}/publish.log"))).unwrap();
    assert!(log.contains(&format!("Add a thing on {branch}")), "{log}");
    assert!(log.contains("Adds the thing callers asked for."), "{log}");
}

#[test]
fn declining_to_publish_finishes_the_run_with_nothing_pushed() {
    let repo = git_repo();
    let origin = with_origin(repo.path());
    configure(repo.path(), &publish_config(r#"["false"]"#));
    let runner = MockRunner::with_lines(["x"]).touching("thing.txt").committing();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine);
    engine.wait_until_settled(&run, WAIT).unwrap();

    engine.dispatch(Command::Decline { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(state.pull_requests.is_empty());
    assert_eq!(git(origin.path(), &["branch", "--list"]), "");
}

#[test]
fn a_run_with_nowhere_to_publish_or_nothing_to_publish_just_finishes() {
    let cases: [(bool, &str); 2] = [(false, "no remote named origin"), (true, "no commits to publish")];
    for (has_origin, reason) in cases {
        let repo = git_repo();
        let _origin = has_origin.then(|| with_origin(repo.path()));
        configure(repo.path(), &publish_config(r#"["false"]"#));
        let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));
        let run = start(&engine);

        let state = engine.wait_until_finished(&run, WAIT).unwrap();

        assert_eq!(state.status, Status::Completed, "{:?}", state.error);
        let noted = events(&engine, &run)
            .iter()
            .any(|event| matches!(event, Event::Output { text } if text.contains(reason)));
        assert!(noted, "expected a note saying {reason:?}");
    }
}

#[test]
fn a_failing_pull_request_command_fails_the_run_with_its_output() {
    let repo = git_repo();
    let _origin = with_origin(repo.path());
    configure(repo.path(), &publish_config(r#"["sh", "-c", "echo 'not logged in' >&2; exit 4"]"#));
    let runner = MockRunner::with_lines(["x"]).touching("thing.txt").committing();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine);
    engine.wait_until_settled(&run, WAIT).unwrap();

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("not logged in"));
}

#[test]
fn a_publish_command_cannot_be_empty() {
    let repo = git_repo();
    configure(repo.path(), &publish_config("[]"));

    let error = Engine::open(repo.path()).profile().unwrap_err().to_string();

    assert!(error.contains("`command` is empty"), "{error}");
}
