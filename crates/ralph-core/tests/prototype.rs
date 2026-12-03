#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::event::Event;
use ralph_core::id::RunId;
use ralph_core::runner::{MOCK_DESIGN, MockRunner};
use ralph_core::state::{RunState, Status, Waiting};
use ralph_core::testkit::{classic_repo, git};

const WAIT: Duration = Duration::from_secs(15);
const BUILDING: &str = "You are building a throwaway prototype";

fn ui_design() -> String {
    MOCK_DESIGN.replace("User interface: no", "User interface: yes")
}

fn runner() -> MockRunner {
    MockRunner::with_lines(["x"])
        .writing("design", ui_design())
        .writing("prototype", "A settings page with one toggle. Run `make dev` and open /settings.\n")
        .drawing("settings.png")
        .touching_when(BUILDING, "prototype-page.html")
        .committing()
}

fn engine(repo: &Path, runner: &MockRunner) -> Engine {
    Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))))
}

fn start(engine: &Engine, auto: bool) -> RunId {
    let command = Command::StartRun {
        prompt: "add a settings page".into(),
        auto,
        pause: false,
    };
    let Outcome::RunStarted { run } = engine.dispatch(command).unwrap() else {
        panic!()
    };
    run
}

fn at_prototype_approval(engine: &Engine, run: &RunId) -> RunState {
    engine.wait_until_settled(run, WAIT).unwrap();
    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    engine.wait_until_settled(run, WAIT).unwrap()
}

#[test]
fn a_change_with_a_user_interface_is_prototyped_for_approval_on_a_throwaway_branch() {
    let repo = classic_repo();
    let engine = engine(repo.path(), &runner());
    let run = start(&engine, false);

    let state = at_prototype_approval(&engine, &run);

    let Some(Waiting::Approval { artifact, content, .. }) = &state.waiting else {
        panic!("{state:?}")
    };
    assert_eq!(artifact, "prototype");
    assert!(
        content.contains("A settings page with one toggle.") && content.contains("1 screenshot"),
        "{content}"
    );
    let prototype = state.prototype.clone().expect("the prototype is recorded on the run");
    assert_eq!(prototype.branch, format!("ralph/{run}-prototype"));
    assert_eq!(prototype.screenshots.len(), 1);
    assert!(prototype.screenshots[0].is_file() && prototype.screenshots[0].ends_with("settings.png"));
    assert_eq!(git(&state.worktree.unwrap(), &["branch", "--show-current"]), prototype.branch);
}

#[test]
fn the_approved_prototype_guides_the_build_but_its_code_is_left_behind() {
    let repo = classic_repo();
    let runner = runner();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, true);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let worktree = state.worktree.unwrap();
    assert!(
        !worktree.join("prototype-page.html").exists(),
        "the slice branches do not contain the prototype"
    );
    assert_eq!(
        git(repo.path(), &["ls-tree", "--name-only", &format!("ralph/{run}-prototype")]),
        ".ralph\nprototype-page.html"
    );
    let implement = runner
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("You are implementing"))
        .unwrap();
    assert!(
        implement.contains("A settings page with one toggle.") && implement.contains(&format!("ralph/{run}-prototype")),
        "{implement}"
    );
}

#[test]
fn a_prototype_can_be_sent_back_with_feedback() {
    let repo = classic_repo();
    let runner = runner();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);
    at_prototype_approval(&engine, &run);

    let feedback = "move the toggle to the top".to_owned();
    engine
        .dispatch(Command::Revise {
            run: run.clone(),
            feedback,
        })
        .unwrap();
    let state = engine.wait_until_settled(&run, WAIT).unwrap();

    assert!(
        matches!(&state.waiting, Some(Waiting::Approval { artifact, .. }) if artifact == "prototype"),
        "{state:?}"
    );
    let retry = runner.prompts().pop().unwrap();
    assert!(retry.contains(BUILDING) && retry.contains("move the toggle to the top"), "{retry}");
}

#[test]
fn a_change_without_a_user_interface_is_not_prototyped() {
    let repo = classic_repo();
    let runner = MockRunner::with_lines(["x"]);
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, true);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(state.prototype, None);
    assert!(!runner.prompts().iter().any(|prompt| prompt.contains(BUILDING)));
    let events = engine.events(&run, 0).unwrap();
    assert!(
        events
            .iter()
            .any(|record| matches!(&record.event, Event::Output { text } if text.contains("no user interface")))
    );
}

#[test]
fn a_prototype_phase_needs_a_prompt() {
    let repo = classic_repo();
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(
        repo.path().join(".ralph/config.toml"),
        "[[pipeline]]\nname = \"prototype\"\nkind = \"prototype\"\n",
    )
    .unwrap();

    let err = Engine::open(repo.path()).pipeline().unwrap_err();

    assert!(err.to_string().contains("a prototype phase needs `prompt`"), "{err}");
}
