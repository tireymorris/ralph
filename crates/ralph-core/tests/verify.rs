#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::event::Event;
use ralph_core::pipeline::PhaseKind;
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
name = "verify"
kind = "verify"
fix = "fix-flow"
attempts = 2
"#;
const GREETING: &str = "[[step]]\nrun = \"cat greeting.txt\"\nsnapshot = \"greeting\"\n";
const FIXED: &str = "[[step]]\nrun = \"test -f fixed.txt || { echo 'not fixed yet'; exit 1; }\"\n";

fn repo_with(config: &str, flows: &[(&str, &str)]) -> tempfile::TempDir {
    let repo = classic_repo();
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
    let repo = repo_with(PIPELINE, &[("greeting", GREETING)]);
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
    let repo = repo_with(PIPELINE, &[("fixed", FIXED)]);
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
    let repo = repo_with(PIPELINE, &[("greeting", GREETING)]);

    let (state, events) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Failed);
    let error = state.error.unwrap();
    assert!(
        error.contains("flow greeting failed at step 1") && error.contains("No such file"),
        "{error}"
    );
    assert_eq!(replays(&events).len(), 3);
}

#[test]
fn the_environment_is_started_for_the_flows_and_stopped_afterwards() {
    let flags = tempfile::tempdir().unwrap();
    let flag = |name: &str| flags.path().join(name).display().to_string();
    let config = format!(
        "{PIPELINE}\n[env]\nup = \"touch {}\"\ndown = \"touch {}\"\nurl = \"http://localhost:{{port}}\"\n",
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
    let config = format!("{PIPELINE}\n[env]\nup = \"touch {}\"\n", flags.path().join("up").display());
    let repo = repo_with(&config, &[]);

    let (state, events) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(noted(&events, "skipped: there are no flows in .ralph/flows"));
    assert!(!flags.path().join("up").exists());
}

#[test]
fn an_environment_that_does_not_start_fails_the_run() {
    let config = format!("{PIPELINE}\n[env]\nup = \"echo 'database is down'; exit 1\"\n");
    let repo = repo_with(&config, &[("greeting", GREETING)]);

    let (state, _) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("database is down"));
}

#[test]
fn the_implementing_agent_is_taught_to_write_flows_only_where_the_repository_uses_them() {
    let with_flows = repo_with(PIPELINE, &[("greeting", GREETING)]);
    let without = classic_repo();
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
    assert!(!implementing(&plain).contains(".ralph/flows"));
}

#[test]
fn the_default_pipeline_verifies_before_publishing() {
    let repo = classic_repo();
    let engine = Engine::open(repo.path());
    let pipeline = engine.pipeline().unwrap();

    let names: Vec<&str> = pipeline.phases.iter().map(|phase| phase.name.as_str()).collect();
    let verify = names.iter().position(|name| *name == "verify").unwrap();

    assert_eq!(names[verify + 1], "demo");
    assert!(matches!(&pipeline.phases[verify].kind, PhaseKind::Verify(verify) if verify.fix.as_deref() == Some("fix-flow")));
    assert!(pipeline.describe()[verify].contains("replays every flow, with the change and without it"));
}

#[test]
fn a_verify_phase_must_name_a_fix_fragment_that_exists() {
    let repo = classic_repo();
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(
        repo.path().join(".ralph/config.toml"),
        "[[pipeline]]\nname = \"verify\"\nkind = \"verify\"\nfix = \"nope\"\n",
    )
    .unwrap();

    let error = Engine::open(repo.path()).pipeline().unwrap_err().to_string();

    assert!(error.contains("there is no fragment named \"nope\""), "{error}");
}
