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
use ralph_core::state::{SliceStatus, Status, Waiting};
use ralph_core::testkit::{git, git_repo};

const WAIT: Duration = Duration::from_secs(15);
const TWO_SLICES: &str = r#"
[[slice]]
name = "Show the total"
outcome = "A shopper sees the cart total."
tests = ["the total is the sum of the prices"]

[[slice]]
name = "Apply a discount!"
outcome = "A shopper with a code pays less."
tests = ["a valid code reduces the total"]
"#;

fn runner() -> MockRunner {
    MockRunner::with_lines(["x"]).writing("slices", TWO_SLICES).committing()
}

fn engine(repo: &Path, runner: &MockRunner) -> Engine {
    Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))))
}

fn start(engine: &Engine, pause: bool) -> RunId {
    let command = Command::StartRun {
        prompt: "add a thing".into(),
        auto: true,
        pause,
    };
    let Outcome::RunStarted { run } = engine.dispatch(command).unwrap() else {
        panic!()
    };
    run
}

fn timeline(engine: &Engine, run: &RunId) -> Vec<String> {
    engine
        .events(run, 0)
        .unwrap()
        .into_iter()
        .filter_map(|record| match record.event {
            Event::SliceStarted { index, .. } => Some(format!("slice {index} started")),
            Event::SliceCompleted { index } => Some(format!("slice {index} completed")),
            Event::PhaseStarted { phase, .. } => Some(phase),
            _ => None,
        })
        .collect()
}

#[test]
fn each_slice_is_built_in_turn_on_its_own_branch_stacked_on_the_one_before() {
    let repo = git_repo();
    let engine = engine(repo.path(), &runner());
    let run = start(&engine, false);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let per_slice = ["tests", "red", "implement", "checks", "review", "recheck"];
    let mut expected = vec!["proposal", "plan", "slice 1 started"];
    expected.extend(per_slice);
    expected.extend(["slice 1 completed", "slice 2 started"]);
    expected.extend(per_slice);
    expected.extend(["slice 2 completed", "result", "publish"]);
    assert_eq!(timeline(&engine, &run), expected);

    let (first, second) = (format!("ralph/{run}-1-show-the-total"), format!("ralph/{run}-2-apply-a-discount"));
    let branches: Vec<Option<&str>> = state.slices.iter().map(|slice| slice.branch.as_deref()).collect();
    assert_eq!(branches, [Some(first.as_str()), Some(second.as_str())]);
    assert!(state.slices.iter().all(|slice| slice.status == SliceStatus::Built));
    assert_ne!(git(repo.path(), &["rev-parse", &first]), git(repo.path(), &["rev-parse", &second]));
    git(repo.path(), &["merge-base", "--is-ancestor", &first, &second]);
}

#[test]
fn agents_are_told_which_slice_they_are_on_and_review_only_that_slices_changes() {
    let repo = git_repo();
    let runner = runner();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);
    engine.wait_until_finished(&run, WAIT).unwrap();

    let prompts = runner.prompts();
    let implementing: Vec<&String> = prompts.iter().filter(|prompt| prompt.contains("You are implementing")).collect();
    let reviewing: Vec<&String> = prompts
        .iter()
        .filter(|prompt| prompt.contains("You are reviewing a change"))
        .collect();

    assert_eq!(implementing.len(), 2);
    assert!(implementing[0].contains("slice 1 of 2") && implementing[0].contains("A shopper sees the cart total."));
    assert!(implementing[1].contains("slice 2 of 2") && implementing[1].contains("A shopper with a code pays less."));
    let first_tip = git(repo.path(), &["rev-parse", &format!("ralph/{run}-1-show-the-total")]);
    assert!(reviewing[1].contains(&format!("git diff {first_tip}...HEAD")), "{}", reviewing[1]);
}

#[test]
fn a_paused_run_waits_between_slices_and_can_send_a_slice_back() {
    let repo = git_repo();
    let runner = runner();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, true);

    let state = engine.wait_until_settled(&run, WAIT).unwrap();
    let Some(Waiting::Approval { artifact, content, .. }) = &state.waiting else {
        panic!("{state:?}")
    };
    assert!(artifact.starts_with("slice 1"), "{artifact}");
    assert!(content.contains("mock change"), "the pause shows the slice's commits: {content}");
    assert_eq!(state.slices[1].status, SliceStatus::Pending);

    let feedback = "tighten the names".to_owned();
    engine
        .dispatch(Command::Revise {
            run: run.clone(),
            feedback,
        })
        .unwrap();
    let state = engine.wait_until_settled(&run, WAIT).unwrap();
    assert!(
        matches!(&state.waiting, Some(Waiting::Approval { artifact, .. }) if artifact.starts_with("slice 1")),
        "{state:?}"
    );
    assert!(
        runner
            .prompts()
            .iter()
            .any(|prompt| prompt.contains("tighten the names") && prompt.contains("slice 1 of 2"))
    );

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_settled(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "the last slice does not pause: {:?}", state.error);
    assert!(state.slices.iter().all(|slice| slice.status == SliceStatus::Built));
}

#[test]
fn a_run_that_fails_shows_which_slice_it_stopped_on() {
    let repo = git_repo();
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), "[commands]\ntest = \"false\"\n").unwrap();
    let engine = engine(repo.path(), &runner());
    let run = start(&engine, false);

    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Failed);
    let statuses: Vec<SliceStatus> = state.slices.iter().map(|slice| slice.status).collect();
    assert_eq!(statuses, [SliceStatus::Stopped, SliceStatus::Pending]);
}

const PUBLISHING: &str = r#"
[publish]
command = ["sh", "-c", "echo \"$1 into $2: $3\"; echo \"https://example.test/$1\"", "pr", "{branch}", "{base}", "{title}"]
"#;

fn with_origin(repo: &Path) -> tempfile::TempDir {
    let origin = tempfile::tempdir().unwrap();
    git(origin.path(), &["init", "-q", "--bare"]);
    git(repo, &["remote", "add", "origin", origin.path().to_str().unwrap()]);
    origin
}

#[test]
fn a_stack_is_published_as_one_draft_per_slice_each_based_on_the_one_before_after_one_approval() {
    let repo = git_repo();
    let origin = with_origin(repo.path());
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), PUBLISHING).unwrap();
    let runner = runner()
        .writing("pull-request-1", "Show the cart total\n\nShoppers see what they owe.\n")
        .writing("pull-request-2", "Apply discount codes\n\nA code lowers the total.\n");
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);
    let (first, second) = (format!("ralph/{run}-1-show-the-total"), format!("ralph/{run}-2-apply-a-discount"));

    let state = engine.wait_until_settled(&run, WAIT).unwrap();
    let Some(Waiting::Approval { content, .. }) = &state.waiting else {
        panic!("{state:?}")
    };
    assert!(
        content.contains(&format!("{first} into main")) && content.contains("Show the cart total"),
        "{content}"
    );
    assert!(
        content.contains(&format!("{second} into {first}")) && content.contains("A code lowers the total."),
        "{content}"
    );
    assert_eq!(git(origin.path(), &["branch", "--list"]), "", "nothing is pushed before approval");

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let links: Vec<Option<String>> = state.slices.iter().map(|slice| slice.pull_request.clone()).collect();
    assert_eq!(
        links,
        [
            Some(format!("https://example.test/{first}")),
            Some(format!("https://example.test/{second}"))
        ]
    );
    let pushed = git(origin.path(), &["branch", "--list"]);
    assert!(pushed.contains(&first) && pushed.contains(&second), "{pushed}");
    let log = fs::read_to_string(repo.path().join(format!(".ralph/state/runs/{run}/publish.log"))).unwrap();
    assert!(log.contains(&format!("{first} into main: Show the cart total")), "{log}");
    assert!(log.contains(&format!("{second} into {first}: Apply discount codes")), "{log}");
}

#[test]
fn sending_the_pull_requests_back_rewrites_every_description_with_the_feedback() {
    let repo = git_repo();
    let _origin = with_origin(repo.path());
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), PUBLISHING).unwrap();
    let runner = runner();
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);
    engine.wait_until_settled(&run, WAIT).unwrap();
    let before = runner.prompts().len();

    let feedback = "say how each was tested".to_owned();
    engine
        .dispatch(Command::Revise {
            run: run.clone(),
            feedback,
        })
        .unwrap();
    let state = engine.wait_until_settled(&run, WAIT).unwrap();

    assert!(matches!(state.waiting, Some(Waiting::Approval { .. })), "{state:?}");
    let rewrites = &runner.prompts()[before..];
    assert_eq!(rewrites.len(), 2);
    assert!(rewrites.iter().all(|prompt| prompt.contains("say how each was tested")));
    assert!(
        rewrites[1].contains("mock pull-request-2"),
        "each rewrite sees its own previous description"
    );
}

const WATCHING: &str = r#"
[publish]
command = ["echo", "https://example.test/{branch}"]
watch = "case {branch} in *-1-*) test -f fixed.txt || { echo the cart spec failed in CI; exit 1; } ;; esac"
"#;

#[test]
fn a_failure_in_ci_is_fixed_on_its_slice_and_carried_up_the_stack() {
    let repo = git_repo();
    let origin = with_origin(repo.path());
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), WATCHING).unwrap();
    let runner = runner().touching_when("the cart spec failed in CI", "fixed.txt");
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);
    let (first, second) = (format!("ralph/{run}-1-show-the-total"), format!("ralph/{run}-2-apply-a-discount"));

    engine.wait_until_settled(&run, WAIT).unwrap();
    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let fixes = runner
        .prompts()
        .iter()
        .filter(|prompt| prompt.contains("the cart spec failed in CI"))
        .count();
    assert_eq!(fixes, 1);
    for branch in [&first, &second] {
        let files = git(origin.path(), &["ls-tree", "--name-only", branch]);
        assert!(files.contains("fixed.txt"), "{branch}: {files}");
    }
}

#[test]
fn ci_that_keeps_failing_fails_the_change_with_what_it_said() {
    let repo = git_repo();
    let _origin = with_origin(repo.path());
    fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    fs::write(
        repo.path().join(".ralph/config.toml"),
        WATCHING.replace("test -f fixed.txt", "false"),
    )
    .unwrap();
    let runner = runner().touching_when("the cart spec failed in CI", "fixed.txt");
    let engine = engine(repo.path(), &runner);
    let run = start(&engine, false);

    engine.wait_until_settled(&run, WAIT).unwrap();
    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Failed);
    assert!(
        state.error.as_deref().unwrap_or_default().contains("the cart spec failed in CI"),
        "{:?}",
        state.error
    );
}
