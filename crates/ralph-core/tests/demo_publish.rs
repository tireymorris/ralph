#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ralph_core::chrome::Chrome;
use ralph_core::command::{Command, Outcome};
use ralph_core::engine::{Engine, ThreadSpawner};
use ralph_core::id::RunId;
use ralph_core::runner::MockRunner;
use ralph_core::state::{RunState, Status, Waiting};
use ralph_core::testkit::{git, git_repo};

const WAIT: Duration = Duration::from_secs(30);

fn config(out: &Path, extra: &str) -> String {
    format!(
        r#"
[publish]
command = ["sh", "-c", "cat {{body_file}} > {body}; echo https://example.test/pull/1"]
{extra}
"#,
        body = out.join("body.md").display()
    )
}

fn repo_with(config: &str, flow: &str) -> (tempfile::TempDir, tempfile::TempDir) {
    let repo = git_repo();
    fs::create_dir_all(repo.path().join(".ralph/flows")).unwrap();
    fs::write(repo.path().join(".ralph/config.toml"), config).unwrap();
    fs::write(repo.path().join(".ralph/flows/tour.toml"), flow).unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "configure ralph"]);
    let origin = tempfile::tempdir().unwrap();
    git(origin.path(), &["init", "-q", "--bare"]);
    git(repo.path(), &["remote", "add", "origin", origin.path().to_str().unwrap()]);
    (repo, origin)
}

fn start(repo: &Path) -> (Engine, RunId, RunState) {
    start_with(repo, MockRunner::with_lines(["x"]))
}

fn start_with(repo: &Path, runner: MockRunner) -> (Engine, RunId, RunState) {
    let runner = runner.committing().writing("pull-request-1", "Add a thing\n\nIt adds a thing.\n");
    let engine = Engine::with_spawner(repo, Box::new(ThreadSpawner::new(Arc::new(runner))));
    let command = Command::StartRun {
        prompt: "add a thing".into(),
        auto: true,
        pause: false,
    };
    let Outcome::RunStarted { run } = engine.dispatch(command).unwrap() else {
        panic!()
    };
    let state = engine.wait_until_settled(&run, WAIT).unwrap();
    (engine, run, state)
}

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 2048];
            let _ = stream.read(&mut request);
            let body = "<html><body><main>Welcome aboard</main></body></html>";
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    format!("http://{address}")
}

#[test]
fn what_the_demo_commands_printed_is_added_to_the_pull_request() {
    let out = tempfile::tempdir().unwrap();
    let (repo, _origin) = repo_with(
        &config(out.path(), ""),
        "demo = true\n\n[[step]]\nrun = \"echo hello from the tour\"\n",
    );

    let (engine, run, state) = start(repo.path());
    assert!(
        matches!(&state.waiting, Some(Waiting::Approval { content, .. }) if content.contains("Demo: tour")),
        "{state:?}"
    );
    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let body = fs::read_to_string(out.path().join("body.md")).unwrap();
    assert!(body.starts_with("It adds a thing."), "{body}");
    assert!(
        body.contains("## Demo") && body.contains("$ echo hello from the tour\nhello from the tour") && !body.contains("**Before**"),
        "{body}"
    );
}

#[test]
fn the_pull_request_shows_the_demo_before_and_after_when_they_differ() {
    let out = tempfile::tempdir().unwrap();
    let (repo, _origin) = repo_with(&config(out.path(), ""), "demo = true\n\n[[step]]\nrun = \"cat greeting.txt\"\n");
    fs::write(repo.path().join("greeting.txt"), "helo\n").unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "greet"]);

    let (engine, run, state) = start_with(repo.path(), MockRunner::with_lines(["x"]).writing_file("greeting.txt", "hello\n"));
    assert!(
        matches!(&state.waiting, Some(Waiting::Approval { content, .. }) if content.contains("Before the change: tour")),
        "{state:?}"
    );
    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let body = fs::read_to_string(out.path().join("body.md")).unwrap();
    let (before, after) = body.split_once("**After**").expect(&body);
    assert!(
        before.contains("**Before**") && before.contains("helo") && after.contains("hello"),
        "{body}"
    );
}

#[test]
fn a_recorded_page_is_uploaded_and_linked_only_after_publishing_is_approved() {
    if Chrome::find().is_none() {
        eprintln!("skipped: Chrome is not installed");
        return;
    }
    let out = tempfile::tempdir().unwrap();
    let uploads = out.path().join("uploads.log");
    let extra = format!(
        "demo_upload = [\"sh\", \"-c\", \"echo {{file}} >> {}; echo https://files.example.test/tour\"]\n\n[env]\nup = \"true\"\nurl = \"{}\"\n",
        uploads.display(),
        serve()
    );
    let flow = "demo = true\n\n[[step]]\nvisit = \"/\"\n\n[[step]]\nwait_for = \"Welcome aboard\"\n";
    let (repo, _origin) = repo_with(&config(out.path(), &extra), flow);

    let (engine, run, state) = start(repo.path());

    assert!(!uploads.exists(), "nothing leaves the machine before approval");
    assert!(
        matches!(&state.waiting, Some(Waiting::Approval { content, .. }) if content.contains("will be uploaded with sh")),
        "{state:?}"
    );

    engine.dispatch(Command::Approve { run: run.clone() }).unwrap();
    let state = engine.wait_until_finished(&run, WAIT).unwrap();

    assert_eq!(state.status, Status::Completed, "{:?}", state.error);
    let uploaded = fs::read_to_string(&uploads).unwrap();
    assert!(
        uploaded.trim().ends_with("tour.mp4") || uploaded.trim().ends_with(".png"),
        "{uploaded}"
    );
    let body = fs::read_to_string(out.path().join("body.md")).unwrap();
    assert!(
        body.contains("## Demo") && body.contains("https://files.example.test/tour"),
        "{body}"
    );
    assert_eq!(state.demos[0].url.as_deref(), Some("https://files.example.test/tour"));
}

#[test]
fn an_upload_command_must_say_where_the_file_goes() {
    let out = tempfile::tempdir().unwrap();
    let (repo, _origin) = repo_with(&config(out.path(), "demo_upload = [\"uploader\"]\n"), "[[step]]\nrun = \"true\"\n");

    let error = Engine::open(repo.path()).profile().unwrap_err().to_string();

    assert!(error.contains("`demo_upload` must include {file}"), "{error}");
}
