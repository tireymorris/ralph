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
use ralph_core::runner::MockRunner;
use ralph_core::state::{RunState, Status};
use ralph_core::testkit::git_repo;

const WAIT: Duration = Duration::from_secs(10);

fn write(dir: &Path, file: &str, content: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn engine(repo: &Path, runner: &MockRunner) -> Engine {
    Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))))
}

fn run_to_end(engine: &Engine, prompt: &str) -> (RunId, RunState, Vec<Event>) {
    let Outcome::RunStarted { run } = engine
        .dispatch(Command::StartRun {
            prompt: prompt.into(),
            auto: true,
            pause: false,
        })
        .unwrap()
    else {
        panic!()
    };
    let state = engine.wait_until_finished(&run, WAIT).unwrap();
    let events = engine.events(&run, 0).unwrap().into_iter().map(|r| r.event).collect();
    (run, state, events)
}

fn phases_started(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| {
            if let Event::PhaseStarted { phase, .. } = e {
                Some(phase.as_str())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn without_config_a_run_goes_from_questions_to_checked_code() {
    let repo = git_repo();
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));

    let phases: Vec<String> = engine.pipeline().unwrap().phases.iter().map(|p| p.name.clone()).collect();
    let (_, state, events) = run_to_end(&engine, "add a thing");

    assert_eq!(
        phases,
        [
            "clarify",
            "design",
            "prototype",
            "slices",
            "tests",
            "red",
            "implement",
            "checks",
            "review",
            "recheck",
            "verify",
            "demo",
            "publish"
        ]
    );
    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(
        phases_started(&events),
        [
            "clarify",
            "design",
            "prototype",
            "slices",
            "tests",
            "red",
            "implement",
            "checks",
            "review",
            "recheck",
            "verify",
            "demo",
            "publish"
        ]
    );
}

#[test]
fn the_agent_is_prompted_with_the_phases_fragment_including_repo_overrides() {
    let repo = git_repo();
    write(
        repo.path(),
        ".ralph/fragments/implement.md",
        "HOUSE RULES. Task: {{ prompt }}. Phase: {{ phase }}.",
    );
    let runner = MockRunner::with_lines(["x"]);

    run_to_end(&engine(repo.path(), &runner), "add a logout button");

    assert!(
        runner
            .prompts()
            .contains(&"HOUSE RULES. Task: add a logout button. Phase: implement.".to_owned())
    );
}

#[test]
fn a_passing_gate_lets_the_run_complete_and_records_each_check() {
    let repo = git_repo();
    write(
        repo.path(),
        ".ralph/config.toml",
        "[commands]\ntest = \"test -f made-by-runner.txt\"\n",
    );
    let runner = MockRunner::with_lines(["x"]).touching("made-by-runner.txt");

    let (_, state, events) = run_to_end(&engine(repo.path(), &runner), "add a thing");

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::CheckFinished { command, passed: true, .. } if command == "test")),
        "{events:?}"
    );
}

#[test]
fn a_failing_gate_fails_the_run_with_the_commands_output_and_stops_the_pipeline() {
    let repo = git_repo();
    write(
        repo.path(),
        ".ralph/config.toml",
        r#"
[commands]
lint = "echo 'unused variable x' && exit 3"

[[pipeline]]
name = "implement"
kind = "agent"
prompt = "implement"

[[pipeline]]
name = "checks"
kind = "gate"
commands = ["lint"]

[[pipeline]]
name = "polish"
kind = "agent"
prompt = "implement"
"#,
    );
    let runner = MockRunner::with_lines(["x"]);

    let (_, state, events) = run_to_end(&engine(repo.path(), &runner), "add a thing");

    assert_eq!(state.status, Status::Failed);
    let error = state.error.unwrap();
    assert!(error.contains("lint"), "{error}");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::CheckFinished { passed: false, output, .. } if output.contains("unused variable x"))),
        "{events:?}"
    );
    assert_eq!(phases_started(&events), ["implement", "checks"]);
    assert_eq!(runner.prompts().len(), 1);
}

#[test]
fn a_custom_pipeline_runs_its_phases_in_order_with_their_own_fragments() {
    let repo = git_repo();
    write(repo.path(), ".ralph/fragments/plan.md", "PLAN {{ prompt }}");
    write(repo.path(), ".ralph/fragments/build.md", "BUILD {{ prompt }}");
    write(
        repo.path(),
        ".ralph/config.toml",
        "[[pipeline]]\nname = \"plan\"\nkind = \"agent\"\nprompt = \"plan\"\n\n[[pipeline]]\nname = \"build\"\nkind = \"agent\"\nprompt = \"build\"\n",
    );
    let runner = MockRunner::with_lines(["x"]);

    let (_, state, events) = run_to_end(&engine(repo.path(), &runner), "it");

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(phases_started(&events), ["plan", "build"]);
    assert_eq!(runner.prompts(), ["PLAN it", "BUILD it"]);
}

#[test]
fn a_broken_pipeline_is_rejected_before_any_run_is_created() {
    let cases = [
        (
            "[[pipeline]]\nname = \"a\"\nkind = \"agent\"\nprompt = \"no-such-fragment\"\n",
            "no-such-fragment",
        ),
        ("[[pipeline]]\nname = \"a\"\nkind = \"gate\"\ncommands = [\"deploy\"]\n", "deploy"),
        (
            "[[pipeline]]\nname = \"a\"\nkind = \"agent\"\nprompt = \"implement\"\n\n[[pipeline]]\nname = \"a\"\nkind = \"agent\"\nprompt = \"implement\"\n",
            "more than once",
        ),
        ("[[pipeline]]\nname = \"a\"\nkind = \"teleport\"\n", "teleport"),
        ("[[pipeline]]\nname = \"a\"\nkind = \"agent\"\n", "prompt"),
    ];
    for (config, expected) in cases {
        let repo = git_repo();
        write(repo.path(), ".ralph/config.toml", config);
        let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));

        let err = engine
            .dispatch(Command::StartRun {
                prompt: "x".into(),
                auto: true,
                pause: false,
            })
            .unwrap_err();

        assert!(matches!(err, Error::Config { .. }), "{err}");
        assert!(err.to_string().contains(expected), "expected {expected:?} in {err}");
        assert!(engine.runs().unwrap().is_empty());
    }
}

#[test]
fn a_gate_skips_commands_the_repo_does_not_have_only_when_told_to() {
    let repo = git_repo();
    write(
        repo.path(),
        ".ralph/config.toml",
        "[[pipeline]]\nname = \"checks\"\nkind = \"gate\"\ncommands = [\"lint\"]\nskip_missing = true\n",
    );

    let (_, state, events) = run_to_end(&engine(repo.path(), &MockRunner::with_lines(["x"])), "x");

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(!events.iter().any(|e| matches!(e, Event::CheckStarted { .. })));
}

#[test]
fn cancelling_during_a_gate_stops_the_running_check() {
    let repo = git_repo();
    write(
        repo.path(),
        ".ralph/config.toml",
        "[commands]\ntest = \"sleep 30\"\n\n[[pipeline]]\nname = \"checks\"\nkind = \"gate\"\ncommands = [\"test\"]\n",
    );
    let engine = engine(repo.path(), &MockRunner::with_lines(["x"]));
    let Outcome::RunStarted { run } = engine
        .dispatch(Command::StartRun {
            prompt: "x".into(),
            auto: true,
            pause: false,
        })
        .unwrap()
    else {
        panic!()
    };
    while !engine
        .events(&run, 0)
        .unwrap()
        .iter()
        .any(|r| matches!(r.event, Event::CheckStarted { .. }))
    {
        std::thread::sleep(Duration::from_millis(10));
    }

    engine.dispatch(Command::CancelRun { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, Duration::from_secs(5)).unwrap();

    assert_eq!(state.status, Status::Cancelled);
}
