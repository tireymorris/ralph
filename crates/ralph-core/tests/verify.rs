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
use ralph_core::testkit::{git, git_repo};

const WAIT: Duration = Duration::from_secs(10);
const GREETING: &str = "[[step]]\nrun = \"cat greeting.txt\"\nsnapshot = \"greeting\"\n";
const FIXED: &str = "[[step]]\nrun = \"test -f fixed.txt || { echo 'not fixed yet'; exit 1; }\"\n";

fn repo_with(config: &str, flows: &[(&str, &str)]) -> tempfile::TempDir {
    let repo = git_repo();
    fs::create_dir_all(repo.path().join(".ralph/flows")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), config).unwrap();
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

fn replays(events: &[Event]) -> Vec<(&str, &str, bool)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::FlowReplayed { flow, target, failure, .. } if target == "change" => {
                Some((flow.as_str(), target.as_str(), failure.is_none()))
            }
            _ => None,
        })
        .collect()
}

fn noted(events: &[Event], needle: &str) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::Output { text } if text.contains(needle)))
}

#[test]
fn the_repositorys_flows_are_replayed_against_the_change() {
    let repo = repo_with("", &[("greeting", GREETING)]);
    fs::write(repo.path().join("greeting.txt"), "touched\n").unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "add a greeting"]);
    let runner = MockRunner::with_lines(["x"]).touching("greeting.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(replays(&events), [("greeting", "change", true)]);
    assert_eq!(state.flows[0].target, "change");
    assert_eq!(state.flows[0].snapshots, ["greeting"]);
}

#[test]
fn a_failing_flow_step_goes_back_to_the_agent_until_the_flow_passes() {
    let repo = repo_with("", &[("fixed", FIXED)]);
    let runner = MockRunner::with_lines(["x"]).touching_when("A user flow failed", "fixed.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(replays(&events), [("fixed", "change", false), ("fixed", "change", true)]);
    let prompts = runner.prompts();
    let fix = prompts.iter().find(|prompt| prompt.contains("A user flow failed")).unwrap();
    assert!(
        fix.contains("`fixed`") && fix.contains("run test -f fixed.txt") && fix.contains("not fixed yet"),
        "{fix}"
    );
}

#[test]
fn a_flow_that_keeps_failing_fails_the_run_and_names_the_step() {
    let repo = repo_with("", &[("greeting", GREETING)]);

    let (state, events) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Failed);
    let error = state.error.unwrap();
    assert!(
        error.contains("flow greeting failed at step 1") && error.contains("No such file"),
        "{error}"
    );
    assert_eq!(replays(&events).len(), 4);
}

#[test]
fn the_environment_is_started_for_the_flows_and_stopped_afterwards() {
    let flags = tempfile::tempdir().unwrap();
    let flag = |name: &str| flags.path().join(name).display().to_string();
    let config = format!(
        "[env]\nup = \"touch {}\"\ndown = \"touch {}\"\nurl = \"http://localhost:{{port}}\"\n",
        flag("up"),
        flag("down")
    );
    let flow = "[[step]]\nrun = \"echo at $RALPH_URL\"\nsnapshot = \"where\"\n";
    let repo = repo_with(&config, &[("where", flow)]);

    let (state, events) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(flags.path().join("up").exists() && flags.path().join("down").exists());
    assert!(noted(&events, "started the change environment at http://localhost:"));
    let saved = fs::read_to_string(state.flows[0].dir.join("where.txt")).unwrap();
    assert!(saved.starts_with("at http://localhost:"), "{saved}");
    assert!(noted(&events, "started the base environment at http://localhost:"));
    assert!(state.differences.is_empty(), "each copy's own address is not a difference");
}

#[test]
fn verifying_is_skipped_when_the_repository_has_no_flows() {
    let flags = tempfile::tempdir().unwrap();
    let config = format!("[env]\nup = \"echo started >> {}\"\n", flags.path().join("up").display());
    let repo = repo_with(&config, &[]);

    let (state, events) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(noted(&events, "skipped: there are no flows in .ralph/flows"));
    let starts = fs::read_to_string(flags.path().join("up")).unwrap_or_default();
    assert_eq!(starts.lines().count(), 1, "only the proposal starts the application");
    assert!(!noted(&events, "starting the base environment"));
}

#[test]
fn an_environment_that_does_not_start_fails_the_run() {
    let config = "[env]\nup = \"echo 'database is down'; exit 1\"\n";
    let repo = repo_with(config, &[("greeting", GREETING)]);

    let (state, _) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("database is down"));
}

#[test]
fn the_implementing_agent_is_taught_to_write_flows_only_where_the_repository_uses_them() {
    let with_flows = repo_with("", &[("greeting", GREETING)]);
    let without = git_repo();
    let (teaching, plain) = (
        MockRunner::with_lines(["x"]).touching("greeting.txt"),
        MockRunner::with_lines(["x"]),
    );

    run_to_end(with_flows.path(), &teaching);
    run_to_end(without.path(), &plain);

    let implementing = |runner: &MockRunner| {
        runner
            .prompts()
            .into_iter()
            .find(|prompt| prompt.contains("You are implementing"))
            .unwrap()
    };
    assert!(implementing(&teaching).contains(".ralph/flows/<name>.toml"));
    assert!(!implementing(&plain).contains(".ralph/flows/<name>.toml"));
}

fn script(repo: &Path, name: &str, text: &str) {
    fs::create_dir_all(repo.join(".ralph/bin")).unwrap();
    fs::write(repo.join(".ralph/bin").join(name), text).unwrap();
}

#[test]
fn the_scripts_that_start_the_application_travel_with_a_change_and_what_it_adds_is_kept() {
    let flow = "[[step]]\nrun = \"sh .ralph/bin/hello.sh\"\nsnapshot = \"hello\"\n";
    let repo = repo_with("[env]\nup = \"sh .ralph/bin/up.sh\"\n", &[("hello", flow)]);
    script(repo.path(), "up.sh", "true\n");
    script(repo.path(), "hello.sh", "echo hello\n");
    let runner = MockRunner::with_lines(["x"]).writing_file(".ralph/bin/more.sh", "echo more\n");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let before = events
        .iter()
        .any(|event| matches!(event, Event::FlowReplayed { target, failure: None, .. } if target == "base"));
    assert!(before, "the flow did not pass before the change");
    assert_eq!(fs::read_to_string(repo.path().join(".ralph/bin/more.sh")).unwrap(), "echo more\n");
}

#[test]
fn an_application_that_will_not_start_is_repaired_and_the_repair_is_kept() {
    let flow = "[[step]]\nrun = \"echo hello\"\nsnapshot = \"hello\"\n";
    let repo = repo_with("[env]\nup = \"sh .ralph/bin/up.sh\"\n", &[("hello", flow)]);
    script(repo.path(), "up.sh", "test -f .ralph/bin/repaired\n");
    let runner = MockRunner::with_lines(["x"]).touching_when("Ralph could not start the change environment", ".ralph/bin/repaired");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(noted(&events, "could not start the change environment; having it repaired"));
    assert!(repo.path().join(".ralph/bin/repaired").exists());
}

#[test]
fn a_worktree_is_prepared_before_the_work_and_cleaned_up_after_it() {
    let seen = tempfile::tempdir().unwrap();
    let log = seen.path().join("log").display().to_string();
    let config = format!(
        "[env]\nprepare = \"touch .ralph/prepared; echo prepare $(basename $PWD) >> {log}\"\nup = \"true\"\ncleanup = \"echo cleanup $(basename $PWD) >> {log}\"\n"
    );
    let flow = "[[step]]\nrun = \"test -f .ralph/prepared && echo ready\"\nsnapshot = \"ready\"\n";
    let repo = repo_with(&config, &[("ready", flow)]);

    let (state, _) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]).touching("made.txt").committing());

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let said = fs::read_to_string(seen.path().join("log")).unwrap();
    let steps: Vec<&str> = said.lines().map(|line| line.split(' ').next().unwrap()).collect();
    assert_eq!(steps, ["prepare", "prepare", "cleanup", "cleanup"], "{said}");
    assert!(said.contains("prepare base") && said.contains("cleanup base"), "{said}");
}

#[cfg(unix)]
#[test]
fn what_an_agent_left_running_in_the_worktree_is_stopped_with_the_run() {
    let repo = repo_with("", &[]);
    let runner = MockRunner::with_lines(["x"]).touching("made.txt");
    let engine = Engine::with_spawner(repo.path(), Box::new(ThreadSpawner::new(Arc::new(runner))));
    let command = Command::StartRun {
        prompt: "add a thing".into(),
        auto: false,
        pause: false,
    };
    let Outcome::RunStarted { run } = engine.dispatch(command).unwrap() else {
        panic!()
    };
    let state = engine.wait_until_settled(&run, WAIT).unwrap();
    let worktree = state.worktree.unwrap();
    let mut stray = std::process::Command::new("sleep")
        .arg("60")
        .current_dir(&worktree)
        .spawn()
        .unwrap();

    engine.dispatch(Command::CancelRun { run: run.clone() }).unwrap();
    engine.wait_until_finished(&run, WAIT).unwrap();

    let ended = (0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        stray.try_wait().unwrap().is_some()
    });
    let _ = stray.kill();
    assert!(ended, "the process was still running");
}
