#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use ralph_core::engine::Engine;
use ralph_core::flow::{self, Browser, Flow, Page, Step, Target};
use ralph_core::testkit::git_repo;

const TODOS: &str = r##"
[[step]]
visit = "/todos"

[[step]]
fill = "#title"
value = "Buy milk"

[[step]]
click = "Add"

[[step]]
wait_for = "Buy milk"
timeout_secs = 3

[[step]]
snapshot = "after-add"
selector = "main"
"##;

fn flow(text: &str) -> Flow {
    flow::parse("todos", text).unwrap()
}

#[derive(Default)]
struct FakeBrowser {
    opened: RefCell<usize>,
    calls: Rc<RefCell<Vec<String>>>,
    missing: Option<&'static str>,
}

struct FakePage {
    calls: Rc<RefCell<Vec<String>>>,
    missing: Option<&'static str>,
}

impl Browser for FakeBrowser {
    fn open(&self) -> Result<Box<dyn Page>, String> {
        *self.opened.borrow_mut() += 1;
        Ok(Box::new(FakePage {
            calls: Rc::clone(&self.calls),
            missing: self.missing,
        }))
    }
}

impl FakePage {
    fn record(&mut self, call: String, target: &str) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        match self.missing {
            Some(missing) if missing == target => Err(format!("nothing matches {target:?}")),
            _ => Ok(()),
        }
    }
}

impl Page for FakePage {
    fn visit(&mut self, url: &str) -> Result<(), String> {
        self.record(format!("visit {url}"), url)
    }

    fn click(&mut self, target: &str) -> Result<(), String> {
        self.record(format!("click {target}"), target)
    }

    fn fill(&mut self, target: &str, value: &str) -> Result<(), String> {
        self.record(format!("fill {target} with {value}"), target)
    }

    fn wait_for(&mut self, target: &str, timeout: Duration) -> Result<(), String> {
        self.record(format!("wait for {target} up to {}s", timeout.as_secs()), target)
    }

    fn text(&mut self, selector: Option<&str>) -> Result<String, String> {
        Ok(format!("text of {}", selector.unwrap_or("the page")))
    }

    fn film(&mut self, frames: &Path) -> Result<(), String> {
        fs::create_dir_all(frames).map_err(|error| error.to_string())?;
        fs::write(frames.join("00001.jpg"), "frame").map_err(|error| error.to_string())
    }

    fn cut(&mut self) {
        self.calls.borrow_mut().push("cut".into());
    }

    fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        Ok(format!("picture after {} calls", self.calls.borrow().len()).into_bytes())
    }
}

fn target(dir: &Path) -> Target<'_> {
    Target {
        url: Some("http://localhost:4000"),
        dir,
        vars: vec![("RALPH_ENV".to_owned(), "change".to_owned())],
    }
}

#[test]
fn a_flow_file_is_a_list_of_steps() {
    let flow = flow(TODOS);

    assert_eq!(flow.name, "todos");
    assert_eq!(flow.steps.len(), 5);
    assert_eq!(flow.steps[0], Step::Visit { path: "/todos".into() });
    assert_eq!(
        flow.steps[1],
        Step::Fill {
            target: "#title".into(),
            value: "Buy milk".into()
        }
    );
    assert_eq!(flow.describe()[3], "wait for \"Buy milk\" (3s)");
}

#[test]
fn a_step_that_is_not_understood_is_rejected_with_its_position() {
    let two_actions = flow::parse("bad", "[[step]]\nvisit = \"/\"\nclick = \"Add\"\n").unwrap_err();
    let no_value = flow::parse("bad", "[[step]]\nvisit = \"/\"\n[[step]]\nfill = \"#title\"\n").unwrap_err();
    let unknown = flow::parse("bad", "[[step]]\nhover = \"#title\"\n").unwrap_err();
    let empty = flow::parse("bad", "").unwrap_err();
    let path = flow::parse("bad", "[[step]]\nsnapshot = \"../etc\"\n").unwrap_err();

    assert!(two_actions.contains("step 1") && two_actions.contains("one of"), "{two_actions}");
    assert!(no_value.contains("step 2") && no_value.contains("value"), "{no_value}");
    assert!(unknown.contains("hover"), "{unknown}");
    assert!(empty.contains("no steps"), "{empty}");
    assert!(path.contains("letters, digits, dashes and underscores"), "{path}");
}

#[test]
fn replaying_a_flow_drives_the_page_step_by_step_and_keeps_each_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let browser = FakeBrowser::default();

    let replay = flow::replay(&flow(TODOS), &target(dir.path()), &browser);

    assert_eq!(replay.failure, None);
    assert_eq!(
        *browser.calls.borrow(),
        [
            "visit http://localhost:4000/todos",
            "fill #title with Buy milk",
            "click Add",
            "wait for Buy milk up to 3s"
        ]
    );
    assert_eq!(replay.snapshots.len(), 1);
    assert_eq!(
        (replay.snapshots[0].name.as_str(), replay.snapshots[0].text.as_str()),
        ("after-add", "text of main")
    );
}

#[test]
fn a_failing_step_stops_the_flow_and_says_which_step_failed() {
    let dir = tempfile::tempdir().unwrap();
    let browser = FakeBrowser {
        missing: Some("Add"),
        ..FakeBrowser::default()
    };

    let replay = flow::replay(&flow(TODOS), &target(dir.path()), &browser);

    let failure = replay.failure.unwrap();
    assert_eq!((failure.step, failure.description.as_str()), (3, "click \"Add\""));
    assert!(failure.message.contains("nothing matches"));
    assert!(replay.snapshots.is_empty());
    assert_eq!(browser.calls.borrow().len(), 3);
}

#[test]
fn a_tolerant_replay_keeps_going_after_a_failed_step_and_reports_the_first_failure() {
    let dir = tempfile::tempdir().unwrap();
    let browser = FakeBrowser {
        missing: Some("Add"),
        ..FakeBrowser::default()
    };

    let replay = flow::replay_past_failures(&flow(TODOS), &target(dir.path()), &browser);

    assert_eq!(replay.failure.unwrap().step, 3);
    assert_eq!(replay.snapshots.len(), 1);
    assert_eq!(browser.calls.borrow().len(), 4);
}

#[test]
fn recording_a_flow_saves_a_picture_after_every_step_that_changes_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let shots = dir.path().join("demo");

    let browser = FakeBrowser::default();
    let recording = flow::record(&flow(TODOS), &target(dir.path()), &browser, &shots);

    assert_eq!(recording.replay.failure, None);
    let names: Vec<String> = recording
        .screenshots
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["01-visit.png", "02-fill.png", "03-click.png", "04-wait-for.png"]);
    assert_eq!(fs::read_to_string(&recording.screenshots[2]).unwrap(), "picture after 3 calls");
    assert_eq!(recording.transcript, None);
    assert!(
        recording.frames.unwrap().join("00001.jpg").exists(),
        "the page is filmed from the first step"
    );
    assert_eq!(browser.calls.borrow().last().map(String::as_str), Some("cut"));
}

#[test]
fn recording_a_flow_of_commands_saves_what_each_one_printed() {
    let dir = tempfile::tempdir().unwrap();
    let flow = flow("[[step]]\nrun = \"echo hello\"\n\n[[step]]\nrun = \"echo 'not found' >&2; exit 2\"\n");

    let recording = flow::record(&flow, &target(dir.path()), &FakeBrowser::default(), &dir.path().join("demo"));

    let transcript = fs::read_to_string(recording.transcript.unwrap()).unwrap();
    assert!(transcript.starts_with("$ echo hello\nhello\n"), "{transcript}");
    assert!(transcript.contains("not found"), "{transcript}");
    assert!(recording.screenshots.is_empty());
    assert_eq!(recording.frames, None);
    assert_eq!(recording.replay.failure.unwrap().step, 2);
}

#[test]
fn run_steps_snapshot_a_commands_output_without_opening_a_browser() {
    let dir = tempfile::tempdir().unwrap();
    let browser = FakeBrowser::default();
    let flow = flow("[[step]]\nrun = \"echo $RALPH_ENV says hello\"\nsnapshot = \"greeting\"\n\n[[step]]\nrun = \"echo quiet\"\n");

    let replay = flow::replay(&flow, &target(dir.path()), &browser);

    assert_eq!(replay.failure, None);
    assert_eq!(*browser.opened.borrow(), 0);
    assert_eq!(replay.snapshots.len(), 1);
    assert_eq!(replay.snapshots[0].text.trim(), "change says hello");
}

#[test]
fn a_run_step_that_exits_with_an_error_fails_the_flow_with_its_output() {
    let dir = tempfile::tempdir().unwrap();
    let flow = flow("[[step]]\nrun = \"echo 'no such record' >&2; exit 4\"\n");

    let replay = flow::replay(&flow, &target(dir.path()), &FakeBrowser::default());

    assert!(replay.failure.unwrap().message.contains("no such record"));
}

#[test]
fn a_flow_that_visits_a_page_needs_an_environment_with_a_url() {
    let dir = tempfile::tempdir().unwrap();
    let nowhere = Target {
        url: None,
        dir: dir.path(),
        vars: Vec::new(),
    };

    let replay = flow::replay(&flow(TODOS), &nowhere, &FakeBrowser::default());

    assert!(replay.failure.unwrap().message.contains("[env]"));
}

#[test]
fn flows_are_read_from_the_repository_in_name_order() {
    let repo = git_repo();
    assert!(Engine::open(repo.path()).flows().unwrap().is_empty());
    let flows = repo.path().join(".ralph/flows");
    fs::create_dir_all(&flows).unwrap();
    fs::write(flows.join("todos.toml"), TODOS).unwrap();
    fs::write(flows.join("about.toml"), "[[step]]\nvisit = \"/about\"\n").unwrap();
    fs::write(flows.join("notes.md"), "not a flow").unwrap();

    let names: Vec<String> = Engine::open(repo.path())
        .flows()
        .unwrap()
        .into_iter()
        .map(|flow| flow.name)
        .collect();
    assert_eq!(names, ["about", "todos"]);

    fs::write(flows.join("broken.toml"), "[[step]]\nhover = \"x\"\n").unwrap();
    let error = Engine::open(repo.path()).flows().unwrap_err().to_string();
    assert!(error.contains("broken.toml") && error.contains("hover"), "{error}");
}

#[test]
fn trying_a_flow_reports_each_step_and_where_it_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let browser = FakeBrowser {
        missing: Some("Add"),
        ..FakeBrowser::default()
    };

    let (report, passed) = flow::try_out(&flow(TODOS), &target(dir.path()), &browser, &dir.path().join("try"));

    assert!(!passed);
    assert!(report.contains("passed   2. fill \"#title\" with \"Buy milk\""), "{report}");
    assert!(report.contains("FAILED   3. click \"Add\""), "{report}");
    assert!(report.contains("not run  4. wait for \"Buy milk\" (3s)"), "{report}");
    assert!(report.contains("Step 3 failed: nothing matches \"Add\""), "{report}");
    assert!(report.contains("03-click.png"), "{report}");
}

#[test]
fn trying_a_flow_that_passes_prints_its_snapshots() {
    let dir = tempfile::tempdir().unwrap();

    let (report, passed) = flow::try_out(&flow(TODOS), &target(dir.path()), &FakeBrowser::default(), &dir.path().join("try"));

    assert!(passed);
    assert!(report.contains("Snapshot after-add:\ntext of main"), "{report}");
}
