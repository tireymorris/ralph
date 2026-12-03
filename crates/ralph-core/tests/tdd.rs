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
use ralph_core::testkit::git_repo;

const WAIT: Duration = Duration::from_secs(10);
const TESTS_PROMPT: &str = "writing the tests";
const IMPLEMENT_PROMPT: &str = "You are implementing";

fn configure(repo: &Path, config: &str) {
    fs::create_dir_all(repo.join(".ralph")).unwrap();
    fs::write(repo.join(".ralph/config.toml"), config).unwrap();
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
    let events = engine.events(&run, 0).unwrap().into_iter().map(|r| r.event).collect();
    (state, events)
}

fn checks(events: &[Event]) -> Vec<(&str, bool)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::CheckFinished { phase, passed, .. } => Some((phase.as_str(), *passed)),
            _ => None,
        })
        .collect()
}

fn recoveries(events: &[Event]) -> usize {
    events.iter().filter(|event| matches!(event, Event::RecoveryStarted { .. })).count()
}

fn noted(events: &[Event], needle: &str) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::Output { text } if text.contains(needle)))
}

const ONE_CHECK: &str = "[commands]\ntest = \"cat fixed.txt\"\n";

#[test]
fn the_tests_must_fail_before_the_change_and_pass_after_it() {
    let repo = git_repo();
    configure(repo.path(), "[commands]\ntest = \"test -f done.txt\"\n");
    let runner = MockRunner::with_lines(["x"])
        .touching_when(TESTS_PROMPT, "thing_test.txt")
        .touching_when(IMPLEMENT_PROMPT, "done.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(checks(&events), [("red", false), ("checks", true)]);
    assert_eq!(recoveries(&events), 0);
}

#[test]
fn tests_that_already_pass_are_sent_back_and_then_fail_the_run() {
    let repo = git_repo();
    configure(repo.path(), "[commands]\ntest = \"true\"\n");
    let runner = MockRunner::with_lines(["x"]).touching_when(TESTS_PROMPT, "thing_test.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("expected to fail"));
    assert_eq!(recoveries(&events), 3);
    assert!(runner.prompts().iter().any(|prompt| prompt.contains("pass before the change")));
    assert!(!runner.prompts().iter().any(|prompt| prompt.contains(IMPLEMENT_PROMPT)));
}

#[test]
fn a_task_with_nothing_to_test_skips_the_failing_test_gate() {
    let repo = git_repo();
    configure(repo.path(), "[commands]\ntest = \"true\"\n");

    let (state, events) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(checks(&events), [("checks", true)]);
    assert!(noted(&events, "changed nothing"));
}

#[test]
fn a_failing_check_is_sent_back_to_the_agent_and_checked_again() {
    let repo = git_repo();
    configure(repo.path(), ONE_CHECK);
    let runner = MockRunner::with_lines(["x"]).touching_when("No such file", "fixed.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(checks(&events), [("checks", false), ("checks", true)]);
    assert_eq!(recoveries(&events), 1);
    let prompts = runner.prompts();
    assert!(
        prompts
            .iter()
            .any(|prompt| prompt.contains("cat fixed.txt") && prompt.contains("No such file"))
    );
}

#[test]
fn a_check_that_keeps_failing_fails_the_run_after_the_allowed_attempts() {
    let repo = git_repo();
    configure(repo.path(), ONE_CHECK);
    let runner = MockRunner::with_lines(["x"]);

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("No such file"));
    assert_eq!(recoveries(&events), 3);
}

const RUNNER: &str = "[[tests]]\nname = \"shell\"\nfiles = [\"tests/*.sh\"]\nrun = \"test -f done.txt && ls {files}\"\n";

fn test_file(repo: &Path, name: &str, text: &str) {
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::write(repo.join("tests").join(name), text).unwrap();
}

fn commit_tests(repo: &Path) {
    ralph_core::testkit::git(repo, &["add", "-A"]);
    ralph_core::testkit::git(repo, &["commit", "-q", "-m", "tests"]);
}

#[test]
fn only_the_tests_a_change_wrote_and_the_ones_an_agent_found_to_exercise_it_are_run() {
    let repo = git_repo();
    configure(repo.path(), RUNNER);
    test_file(repo.path(), "unrelated.sh", "exit 1\n");
    test_file(repo.path(), "old.sh", "true\n");
    commit_tests(repo.path());
    let runner = MockRunner::with_lines(["x"])
        .touching_when(TESTS_PROMPT, "tests/new.sh")
        .touching_when(IMPLEMENT_PROMPT, "done.txt")
        .writing_file("src/old.rb", "changed\n")
        .writing(
            "test-map",
            "- `tests/old.sh`: goes through the old path\n- tests/missing.sh: gone\n- src/old.rb: not a test\n",
        );

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(checks(&events), [("red", false), ("checks", true)]);
    assert!(noted(
        &events,
        "testing with shell: 1 test file the change wrote or edited (tests/new.sh)"
    ));
    assert!(noted(&events, "1 test file found to exercise the code it touched (tests/old.sh)"));
    assert!(noted(&events, "- tests/old.sh: goes through the old path"));
    assert!(noted(&events, "not test files Ralph can run: tests/missing.sh, src/old.rb"));
    let maps = runner
        .prompts()
        .iter()
        .filter(|prompt| prompt.contains("Find the existing tests"))
        .count();
    assert_eq!(maps, 1, "the map is made once and kept while the change touches nothing new");
}

const PLACED: &str = "[[tests]]\nname = \"shell\"\nfiles = [\"tests/*.sh\"]\nrun = \"test -f done.txt && ls {files}\"\nat = \"test -f done.txt && echo {lines}\"\n";

fn started(events: &[Event], phase: &str) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::CheckStarted { phase: started, run, .. } if started == phase => Some(run.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn red_runs_only_the_lines_a_change_wrote_in_an_existing_test_file_and_a_new_test_file_whole() {
    let repo = git_repo();
    configure(repo.path(), PLACED);
    test_file(repo.path(), "old.sh", "true\n\ntrue\n");
    commit_tests(repo.path());
    let runner = MockRunner::with_lines(["x"])
        .touching_when(TESTS_PROMPT, "tests/old.sh")
        .touching_when(TESTS_PROMPT, "tests/new.sh")
        .touching_when(IMPLEMENT_PROMPT, "done.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(
        started(&events, "red"),
        ["test -f done.txt && echo 'tests/old.sh:1'", "test -f done.txt && ls 'tests/new.sh'"]
    );
    assert!(noted(
        &events,
        "testing with shell: 1 place the change wrote or edited in 1 test file (tests/old.sh:1)"
    ));
    assert_eq!(
        started(&events, "checks"),
        ["test -f done.txt && ls 'tests/old.sh' 'tests/new.sh'"],
        "the checks run whole files"
    );
}

#[test]
fn a_change_whose_checks_ran_no_test_says_so() {
    let repo = git_repo();
    configure(repo.path(), RUNNER);
    let runner = MockRunner::with_lines(["x"]).touching_when(IMPLEMENT_PROMPT, "done.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(noted(
        &events,
        "no tests ran: the change wrote none and none was found that exercises it"
    ));
}

#[test]
fn a_tests_step_that_wrote_no_test_file_is_sent_back() {
    let repo = git_repo();
    configure(repo.path(), RUNNER);
    let runner = MockRunner::with_lines(["x"]).touching_when(TESTS_PROMPT, "notes.txt");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("No test file was added or changed"));
    assert!(recoveries(&events) > 0);
}

#[test]
fn a_slice_that_changed_code_without_writing_a_test_is_sent_back_for_one() {
    let repo = git_repo();
    configure(repo.path(), RUNNER);
    test_file(repo.path(), "unrelated.sh", "exit 1\n");
    commit_tests(repo.path());
    let runner = MockRunner::with_lines(["x"])
        .touching_when(IMPLEMENT_PROMPT, "done.txt")
        .touching_when(IMPLEMENT_PROMPT, "cart.rb")
        .touching_when("no test file was added or changed for it", "tests/late.sh");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert_eq!(recoveries(&events), 1);
    assert!(noted(&events, "1 test file the change wrote or edited (tests/late.sh)"));
}

#[test]
fn what_the_agent_finding_tests_changes_in_the_code_is_undone() {
    let repo = git_repo();
    configure(repo.path(), RUNNER);
    test_file(repo.path(), "unrelated.sh", "exit 1\n");
    commit_tests(repo.path());
    let runner = MockRunner::with_lines(["x"])
        .committing()
        .touching_when(TESTS_PROMPT, "tests/new.sh")
        .touching_when(IMPLEMENT_PROMPT, "done.txt")
        .touching_when(IMPLEMENT_PROMPT, "cart.rb")
        .touching_when("Find the existing tests", "sneaked.rb");

    let (state, events) = run_to_end(repo.path(), &runner);

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(noted(&events, "undid changes to the code made by the agent finding tests"));
    let worktrees = repo.path().join(".ralph/state/worktrees");
    let worktree = fs::read_dir(worktrees).unwrap().next().unwrap().unwrap().path();
    assert!(worktree.join("cart.rb").is_file() && !worktree.join("sneaked.rb").exists());
}

#[test]
fn a_check_that_never_finishes_is_stopped_and_counts_as_failing() {
    let repo = git_repo();
    configure(repo.path(), "[checks]\ntimeout_secs = 1\n\n[commands]\ntest = \"sleep 30\"\n");

    let (state, _) = run_to_end(repo.path(), &MockRunner::with_lines(["x"]));

    assert_eq!(state.status, Status::Failed);
    assert!(state.error.unwrap().contains("did not finish in 1 seconds"));
}
