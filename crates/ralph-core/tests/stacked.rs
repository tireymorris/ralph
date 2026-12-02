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
    let mut expected = vec!["clarify", "design", "slices", "slice 1 started"];
    expected.extend(per_slice);
    expected.extend(["slice 1 completed", "slice 2 started"]);
    expected.extend(per_slice);
    expected.extend(["slice 2 completed", "publish"]);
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
    let reviewing: Vec<&String> = prompts.iter().filter(|prompt| prompt.contains("You are reviewing")).collect();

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

#[test]
fn per_slice_phases_are_validated() {
    let repo = git_repo();
    let phase =
        |name: &str, kind: &str, extra: &str| format!("[[pipeline]]\nname = \"{name}\"\nkind = \"{kind}\"\nprompt = \"{kind}\"\n{extra}\n");
    let slices = phase("slices", "slices", "");
    let build = |name: &str, extra: &str| format!("[[pipeline]]\nname = \"{name}\"\nkind = \"agent\"\nprompt = \"implement\"\n{extra}\n");
    let error = |config: String| {
        fs::create_dir_all(repo.path().join(".ralph")).unwrap();
        fs::write(repo.path().join(".ralph/config.toml"), config).unwrap();
        Engine::open(repo.path()).pipeline().unwrap_err().to_string()
    };

    let no_slices = error(build("a", "per_slice = true"));
    let split = error(format!(
        "{slices}{}{}{}",
        build("a", "per_slice = true"),
        build("b", ""),
        build("c", "per_slice = true")
    ));
    let wrong_kind = error(format!(
        "{slices}[[pipeline]]\nname = \"more\"\nkind = \"ask\"\nprompt = \"clarify\"\nper_slice = true\n"
    ));

    assert!(no_slices.contains("needs a `slices` phase before it"), "{no_slices}");
    assert!(split.contains("must come one after another"), "{split}");
    assert!(wrong_kind.contains("cannot run once per slice"), "{wrong_kind}");
}
