#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::state::{Kind, RunState, Status, Waiting};
use ralph_core::testkit::{git, git_repo};

const WAIT: Duration = Duration::from_secs(20);
const FLOW: &str = "[[step]]\nrun = \"cat notes.txt\"\nsnapshot = \"notes\"\n";
const NOTES: &str = "## What you will see\nThe notes file.\n\n## What I assumed\n- Plain text.\n";
const TOUR: &str = "## Notes are kept in a file\nThe task asks for notes.\nHunks: H1, H2\n";

fn start(repo: &Path, runner: &MockRunner) -> (Engine, RunId, RunState) {
    let engine = Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))));
    let command = Command::StartRun {
        prompt: "keep notes".into(),
        auto: false,
        pause: false,
    };
    let Outcome::RunStarted { run } = engine.dispatch(command).unwrap() else {
        panic!()
    };
    let state = engine.wait_until_settled(&run, WAIT).unwrap();
    (engine, run, state)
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

fn approve(engine: &Engine, run: &RunId) -> RunState {
    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    engine.wait_until_settled(run, WAIT).unwrap()
}

fn mocking() -> MockRunner {
    MockRunner::with_lines(["x"])
        .writing_file("notes.txt", "remember the milk\n")
        .writing_file(".ralph/flows/notes.toml", FLOW)
        .committing()
        .writing("proposal", NOTES)
        .writing("tour", TOUR)
}

#[test]
fn a_change_stops_for_a_recorded_proposal_then_a_plan_then_the_result() {
    let repo = git_repo();
    let runner = mocking();

    let (engine, run, state) = start(repo.path(), &runner);

    let (artifact, content) = approval(&state);
    assert_eq!((artifact, content), ("proposal", NOTES.trim()));
    let proposal = state.proposal.as_ref().unwrap();
    assert_eq!(proposal.demos.len(), 1);
    assert!(
        fs::read_to_string(proposal.demos[0].transcript.as_ref().unwrap())
            .unwrap()
            .contains("remember the milk")
    );

    let state = approve(&engine, &run);

    let (artifact, content) = approval(&state);
    assert_eq!(artifact, "plan");
    assert!(content.contains("## The pull requests\n\n1. "), "{content}");
    let worktree = state.worktree.clone().unwrap();
    assert_eq!(git(&worktree, &["ls-files", ".ralph"]), "", "flows stay out of git");
    assert!(worktree.join(".ralph/flows/notes.toml").exists());

    let state = approve(&engine, &run);

    let (artifact, content) = approval(&state);
    assert_eq!(artifact, "tour");
    assert!(
        content.starts_with(
            "## The demo\n\nRecorded before the change and against the real code:\n\n- notes\n\n## 1. Notes are kept in a file"
        ),
        "{content}"
    );
    assert!(content.contains("## What changed on screen"), "{content}");
    assert_eq!(state.demos.len(), 1);

    let state = approve(&engine, &run);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
}

#[test]
fn a_reviewer_sends_the_plan_back_before_anyone_reads_it() {
    let repo = git_repo();
    let runner = mocking().writing("plan-review", "- put the logic in the store, not the route\n");

    let (engine, run, _state) = start(repo.path(), &runner);
    approve(&engine, &run);

    let sent_back = runner
        .prompts()
        .iter()
        .filter(|prompt| prompt.contains("put the logic in the store, not the route") && prompt.contains("You are planning the code"))
        .count();
    assert_eq!(sent_back, 1);
}

#[test]
fn a_change_with_nothing_to_show_goes_straight_to_the_plan() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"]).writing("proposal", "Nothing to show: it only renames a module.\n");

    let (_engine, _run, state) = start(repo.path(), &runner);

    assert_eq!(approval(&state).0, "plan");
    assert!(state.proposal.is_none());
}

#[test]
fn the_mock_is_built_on_its_own_branch_and_only_its_flow_reaches_the_real_change() {
    let repo = git_repo();
    let runner = MockRunner::with_lines(["x"])
        .touching_when("You are showing the person", "mock-page.html")
        .writing_file("notes.txt", "remember the milk\n")
        .writing_file(".ralph/flows/notes.toml", FLOW)
        .writing("proposal", NOTES);

    let (engine, run, state) = start(repo.path(), &runner);

    let mock = format!("ralph/{run}-proposal");
    assert_eq!(state.proposal.as_ref().unwrap().branch, mock);
    assert_eq!(git(state.worktree.as_ref().unwrap(), &["branch", "--show-current"]), mock);

    let state = approve(&engine, &run);

    let worktree = state.worktree.clone().unwrap();
    assert_eq!(git(&worktree, &["branch", "--show-current"]), format!("ralph/{run}"));
    assert!(!worktree.join("mock-page.html").exists(), "the mock's code stays on its own branch");
    assert!(git(repo.path(), &["ls-tree", "-r", "--name-only", &mock]).contains("mock-page.html"));
    let planning = runner
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("You are planning the code"))
        .unwrap();
    assert!(planning.contains("## What I assumed") && planning.contains(&mock), "{planning}");
}

#[test]
fn a_proposal_that_recorded_nothing_says_so_and_names_its_branch() {
    let repo = git_repo();

    let (_engine, run, state) = start(repo.path(), &MockRunner::with_lines(["x"]));

    let (artifact, content) = approval(&state);
    assert_eq!(artifact, "proposal");
    assert!(
        content.ends_with(&format!("Nothing was recorded. The mock is on the branch `ralph/{run}-proposal`.")),
        "{content}"
    );
}

#[test]
fn a_flow_is_recorded_and_kept_in_the_checkout_even_when_the_repository_ignores_ralph_itself() {
    let repo = git_repo();
    fs::write(repo.path().join(".gitignore"), ".ralph/\n").unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "ignore ralph"]);
    let runner = mocking();
    let (engine, run, state) = start(repo.path(), &runner);

    let proposal = state.proposal.as_ref().unwrap();
    assert_eq!(proposal.demos.len(), 1, "{:?}", state.error);
    let implement = runner
        .prompts()
        .into_iter()
        .find(|prompt| prompt.contains("You are showing the person"))
        .unwrap();
    assert!(implement.contains("never `git add -f` them"), "{implement}");

    approve(&engine, &run);
    let state = approve(&engine, &run);
    assert_eq!(approval(&state).0, "tour");
    assert_eq!(state.demos.len(), 1);
    let state = approve(&engine, &run);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(fs::read_to_string(repo.path().join(".ralph/flows/notes.toml")).unwrap(), FLOW);
    let worktree = state.worktree.unwrap();
    let tracked = String::from_utf8(
        std::process::Command::new("git")
            .arg("-C")
            .arg(&worktree)
            .args(["ls-files", ".ralph"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert_eq!(tracked, "", "nothing under .ralph is committed");
}

#[test]
fn a_change_that_failed_while_recording_its_proposal_is_picked_back_up() {
    let repo = git_repo();
    let marker = repo.path().join("app-can-start");
    let config = format!(
        "[env]\nup = \"sleep 30\"\nready = \"test -f {}\"\nready_timeout_secs = 1\n",
        marker.display()
    );
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), config).unwrap();
    let (engine, run, state) = start(repo.path(), &mocking());
    assert_eq!(state.status, Status::Failed);
    fs::write(&marker, "").unwrap();

    let feedback = "it can start now".into();
    engine
        .dispatch(Command::FollowUp {
            run: run.clone(),
            feedback,
        })
        .unwrap();
    let state = engine.wait_until_settled(&run, WAIT).unwrap();

    assert_eq!(approval(&state).0, "proposal");
}

#[test]
fn a_fix_is_proposed_by_showing_the_problem_on_code_nobody_changed() {
    let repo = git_repo();
    fs::write(repo.path().join("notes.txt"), "remember the mlik\n").unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "add notes"]);
    let runner = MockRunner::with_lines(["x"])
        .touching_when("You are showing the person", "fixed-early.txt")
        .writing_file(".ralph/flows/notes.toml", FLOW)
        .writing("proposal", format!("Kind: fix\n\n{NOTES}"));

    let (engine, run, state) = start(repo.path(), &runner);

    let (artifact, content) = approval(&state);
    assert_eq!(
        (artifact, content.starts_with("## What you will see")),
        ("proposal", true),
        "{content}"
    );
    let proposal = state.proposal.as_ref().unwrap();
    assert_eq!(proposal.kind, Kind::Fix);
    let shown = fs::read_to_string(proposal.demos[0].transcript.as_ref().unwrap()).unwrap();
    assert!(shown.contains("remember the mlik"), "{shown}");
    let worktree = state.worktree.clone().unwrap();
    assert!(!worktree.join("fixed-early.txt").exists(), "a fix is shown on the code as it is");
    let mock = format!("ralph/{run}-proposal");
    assert!(!git(repo.path(), &["ls-tree", "-r", "--name-only", &mock]).contains("fixed-early.txt"));

    let state = approve(&engine, &run);

    assert_eq!(approval(&state).0, "plan");
    assert!(state.worktree.unwrap().join(".ralph/flows/notes.toml").exists());
}

#[test]
fn the_result_pairs_each_demo_with_the_same_flow_recorded_before_the_change() {
    let repo = git_repo();
    let runner = mocking();

    let (engine, run, _state) = start(repo.path(), &runner);
    approve(&engine, &run);
    let state = approve(&engine, &run);

    assert_eq!(approval(&state).0, "tour");
    let demo = &state.demos[0];
    let printed = |path: &Option<std::path::PathBuf>| fs::read_to_string(path.as_ref().unwrap()).unwrap();
    assert!(printed(&demo.transcript).contains("remember the milk"));
    let before = demo.before.as_ref().expect("recorded before the change too");
    assert!(!printed(&before.transcript).contains("remember the milk"));
}

#[test]
fn the_proposal_is_told_how_to_try_its_flow_the_way_ralph_records_it() {
    let repo = git_repo();
    let runner = mocking();

    let (_engine, run, _state) = start(repo.path(), &runner);

    let prompts = runner.prompts();
    let script = repo.path().join(".ralph/state/runs").join(run.to_string()).join("try-flow.sh");
    assert!(
        prompts[0].contains(&format!("sh '{}' .ralph/flows/<short-name>.toml", script.display())),
        "{}",
        prompts[0]
    );
    assert!(fs::read_to_string(script).unwrap().contains("__try \"$@\""));
}
