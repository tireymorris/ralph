#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::state::{RunState, Status, Waiting};
use ralph_core::testkit::{git, git_repo};
use ralph_core::tour;

const WAIT: Duration = Duration::from_secs(10);
const FILES: &str = "[[step]]\nrun = \"ls\"\nsnapshot = \"listing\"\n";
const INTENDED: &str = "- `files/listing`: intended, the task adds this file\n";
const DIFF: &str = "diff --git a/store.js b/store.js
index 1111111..2222222 100644
--- a/store.js
+++ b/store.js
@@ -1,2 +1,3 @@
 const todos = [];
+const done = new Set();
 let next = 1;
@@ -10,0 +12,2 @@ function add(title) {
+function setDone(id) {
+}
diff --git a/logo.png b/logo.png
new file mode 100644
Binary files /dev/null and b/logo.png differ
";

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

fn start(repo: &Path, runner: &MockRunner) -> (Engine, RunId, RunState) {
    let engine = Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner.clone()))));
    let command = Command::StartRun {
        prompt: "add notes".into(),
        auto: false,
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

fn adding_notes() -> MockRunner {
    MockRunner::with_lines(["x"])
        .writing_file("notes.txt", "remember the milk\n")
        .committing()
}

#[test]
fn a_diff_is_cut_into_hunks_with_their_file_and_lines() {
    let hunks = tour::hunks(DIFF);

    let places: Vec<(&str, &str, &str)> = hunks
        .iter()
        .map(|hunk| (hunk.id.as_str(), hunk.file.as_str(), hunk.place.as_str()))
        .collect();
    assert_eq!(
        places,
        [
            ("H1", "store.js", "lines 1–3"),
            ("H2", "store.js", "lines 12–13"),
            ("H3", "logo.png", "the whole file")
        ]
    );
    assert!(hunks[1].diff.starts_with("@@ -10,0 +12,2 @@") && hunks[1].diff.contains("+function setDone(id) {"));
    assert!(hunks[2].diff.contains("Binary files"));
}

#[test]
fn a_tour_shows_each_stops_hunks_once_and_adds_the_ones_it_left_out() {
    let hunks = tour::hunks(DIFF);
    let stops =
        tour::parse("## The store remembers what is done\nA set holds the ids.\nHunks: h2, `H1`\n\n## Again\nSame hunk.\nHunks: H1\n");

    let shown = tour::render(&stops, &hunks, "Nothing.");

    assert_eq!(tour::unplaced(&stops, &hunks), ["H3"]);
    assert!(
        shown.starts_with("## 1. The store remembers what is done\n\nA set holds the ids.\n\n`store.js`, lines 12–13"),
        "{shown}"
    );
    assert_eq!(shown.matches("+const done = new Set();").count(), 1, "{shown}");
    assert!(
        shown.contains("## 3. Everything else") && shown.contains("`logo.png`, the whole file"),
        "{shown}"
    );
    assert!(shown.ends_with("## What changed on screen\n\nNothing."), "{shown}");
}

#[test]
fn the_change_waits_for_approval_as_a_tour_of_its_code_and_what_changed_on_screen() {
    let repo = repo_with(&[("files", FILES)]);
    let runner = adding_notes()
        .writing("verification", INTENDED)
        .writing("tour", "## Notes are kept in a file\nThe task asks for notes.\nHunks: H1\n");

    let (engine, run, state) = start(repo.path(), &runner);

    let (artifact, content) = approval(&state);
    assert_eq!(artifact, "tour");
    assert!(
        content.starts_with("## 1. Notes are kept in a file\n\nThe task asks for notes.\n\n`notes.txt`"),
        "{content}"
    );
    assert!(content.contains("+remember the milk"), "{content}");
    assert!(
        content.contains("## What changed on screen\n\n### files/listing") && content.contains("**Intended**"),
        "{content}"
    );
    assert!(runner.prompts().iter().any(|prompt| prompt.contains("### H1 `notes.txt`")));

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_settled(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    assert!(state.differences.iter().all(|sorted| sorted.accepted));
}

#[test]
fn a_tour_that_leaves_code_out_is_sent_back_and_then_shown_with_the_rest_added() {
    let repo = git_repo();
    let runner = adding_notes().writing("tour", "## Nothing to see\nAll fine.\n");

    let (_engine, _run, state) = start(repo.path(), &runner);

    let (artifact, content) = approval(&state);
    assert_eq!(artifact, "tour");
    assert!(
        content.contains("## 2. Everything else") && content.contains("+remember the milk"),
        "{content}"
    );
    assert!(content.ends_with(tour::NO_FLOWS), "{content}");
    let sent_back = runner
        .prompts()
        .iter()
        .filter(|prompt| prompt.contains("The last tour could not be used"))
        .count();
    assert_eq!(sent_back, 2);
}
