#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn ralph(repo: &Path, env: &[(&str, &str)], args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ralph"));
    command.arg("--repo").arg(repo).args(args).env("RALPH_RUNNER", "mock");
    command.env("RALPH_CONFIG_DIR", repo.join(".no-user-config"));
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().unwrap()
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|err| panic!("{err}: {output:?}"))
}

fn json_lines(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn start(repo: &Path, env: &[(&str, &str)], prompt: &str) -> String {
    start_with(repo, env, &["--json", "start", "--auto", prompt])
}

fn start_with(repo: &Path, env: &[(&str, &str)], args: &[&str]) -> String {
    let output = ralph(repo, env, args);
    assert!(output.status.success(), "{output:?}");
    let started = json(&output);
    assert_eq!(started["outcome"], "run_started");
    started["run"].as_str().unwrap().to_owned()
}

#[test]
fn an_agent_can_start_a_run_and_watch_it_complete() {
    let repo = ralph_core::testkit::git_repo();
    let run = start(repo.path(), &[("RALPH_MOCK_LINES", "2")], "add a thing");

    let watched = ralph(repo.path(), &[], &["--json", "watch", &run]);

    assert!(watched.status.success(), "{watched:?}");
    let types: Vec<String> = json_lines(&watched)
        .iter()
        .map(|e| e["type"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(types.first().map(String::as_str), Some("run_created"));
    assert!(types.iter().filter(|t| *t == "output").count() >= 2);
    assert!(types.contains(&"phase_started".to_owned()));
    assert_eq!(types.last().map(String::as_str), Some("run_completed"));

    let shown = json(&ralph(repo.path(), &[], &["--json", "show", &run]));
    assert_eq!(shown["status"], "completed");
    assert_eq!(shown["prompt"], "add a thing");

    let listed = json(&ralph(repo.path(), &[], &["--json", "list"]));
    assert_eq!(listed[0]["id"], run.as_str());
}

#[test]
fn cancelling_a_run_stops_it_and_watch_reports_failure() {
    let repo = ralph_core::testkit::git_repo();
    let slow = [("RALPH_MOCK_LINES", "2000"), ("RALPH_MOCK_DELAY_MS", "10")];
    let run = start(repo.path(), &slow, "long job");

    let cancelled = ralph(repo.path(), &[], &["--json", "cancel", &run]);
    assert!(cancelled.status.success(), "{cancelled:?}");
    assert_eq!(json(&cancelled)["outcome"], "cancel_requested");

    let watched = ralph(repo.path(), &[], &["watch", &run]);
    assert!(!watched.status.success());
    let shown = json(&ralph(repo.path(), &[], &["--json", "show", &run]));
    assert_eq!(shown["status"], "cancelled");
}

#[test]
fn a_person_gets_readable_output_without_json() {
    let repo = ralph_core::testkit::git_repo();
    let run = start(repo.path(), &[("RALPH_MOCK_LINES", "1")], "say hi");

    let watched = ralph(repo.path(), &[], &["watch", &run]);
    let text = String::from_utf8_lossy(&watched.stdout);

    assert!(text.contains("mock output 1"), "{text}");
    assert!(text.contains("completed"), "{text}");
}

#[test]
fn an_unknown_run_fails_with_a_clear_error() {
    let repo = ralph_core::testkit::git_repo();

    let output = ralph(repo.path(), &[], &["cancel", "0000-missing"]);

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("run 0000-missing not found"));
}

#[test]
fn an_unknown_runner_fails_the_run_with_a_reason() {
    let repo = ralph_core::testkit::git_repo();
    let run = start(repo.path(), &[("RALPH_RUNNER", "nope")], "x");

    ralph(repo.path(), &[], &["watch", &run]);
    let shown = json(&ralph(repo.path(), &[], &["--json", "show", &run]));

    assert_eq!(shown["status"], "failed");
    assert!(shown["error"].as_str().unwrap().contains("unknown runner"));
}

#[test]
fn the_repo_profile_is_shown_as_json_and_as_text() {
    let repo = ralph_core::testkit::git_repo();
    std::fs::write(repo.path().join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();

    let shown = json(&ralph(repo.path(), &[], &["--json", "profile", "show"]));
    assert_eq!(shown["commands"]["test"]["run"], "cargo test --workspace");
    assert_eq!(shown["commands"]["test"]["source"], "detected");

    let text = ralph(repo.path(), &[], &["profile", "show"]);
    assert!(String::from_utf8_lossy(&text.stdout).contains("test: cargo test --workspace (detected)"));
}

#[test]
fn fragments_can_be_listed_and_read_with_their_source() {
    let repo = ralph_core::testkit::git_repo();
    let user = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(user.path().join("fragments")).unwrap();
    std::fs::write(user.path().join("fragments/tdd.md"), "my tdd rules").unwrap();
    let env = [("RALPH_CONFIG_DIR", user.path().to_str().unwrap())];

    let listed = json(&ralph(repo.path(), &env, &["--json", "fragment", "list"]));
    let source_of = |name: &str| listed.as_array().unwrap().iter().find(|f| f["name"] == name).unwrap()["source"].clone();
    assert_eq!(source_of("tdd"), "user");
    assert_eq!(source_of("implement"), "builtin");

    let shown = ralph(repo.path(), &env, &["fragment", "show", "tdd"]);
    assert_eq!(String::from_utf8_lossy(&shown.stdout).trim(), "my tdd rules");

    let missing = ralph(repo.path(), &env, &["fragment", "show", "nope"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("nope"));
}

#[test]
fn the_pipeline_is_shown_as_json_and_as_text() {
    let repo = ralph_core::testkit::git_repo();

    let shown = json(&ralph(repo.path(), &[], &["--json", "pipeline", "show"]));
    let phases = shown["phases"].as_array().unwrap();
    let phase = |name: &str| phases.iter().find(|phase| phase["name"] == name).unwrap();
    assert_eq!(phase("clarify")["kind"], "ask");
    assert_eq!(phase("design")["produces"], "design");
    assert_eq!(phase("design")["approve"], true);
    assert_eq!(phase("red")["expect"], "fail");
    assert_eq!(phase("implement")["kind"], "agent");
    assert_eq!(phase("checks")["fix"], "fix");

    let text = ralph(repo.path(), &[], &["pipeline", "show"]);
    assert!(String::from_utf8_lossy(&text.stdout).contains("implement: agent, prompt fragment implement"));
}

#[test]
fn the_environment_is_shown_as_json_and_as_text() {
    let repo = ralph_core::testkit::git_repo();
    let none = ralph(repo.path(), &[], &["env", "show"]);
    assert!(String::from_utf8_lossy(&none.stdout).contains("no environment configured"));
    assert!(json(&ralph(repo.path(), &[], &["--json", "env", "show"])).is_null());
    std::fs::create_dir_all(repo.path().join(".ralph")).unwrap();
    std::fs::write(
        repo.path().join(".ralph/config.toml"),
        "[env]\nup = \"make dev\"\nurl = \"http://localhost:{port}\"\n",
    )
    .unwrap();

    let shown = json(&ralph(repo.path(), &[], &["--json", "env", "show"]));
    assert_eq!(shown["up"], "make dev");
    assert_eq!(shown["ready_timeout_secs"], 120);

    let text = ralph(repo.path(), &[], &["env", "show"]);
    assert!(String::from_utf8_lossy(&text.stdout).contains("url: http://localhost:{port}"));
}

#[test]
fn flows_are_listed_with_their_steps() {
    let repo = ralph_core::testkit::git_repo();
    let none = ralph(repo.path(), &[], &["flow", "list"]);
    assert!(String::from_utf8_lossy(&none.stdout).contains("no flows"));
    std::fs::create_dir_all(repo.path().join(".ralph/flows")).unwrap();
    std::fs::write(
        repo.path().join(".ralph/flows/about.toml"),
        "[[step]]\nvisit = \"/about\"\n\n[[step]]\nsnapshot = \"page\"\n",
    )
    .unwrap();

    let listed = json(&ralph(repo.path(), &[], &["--json", "flow", "list"]));
    assert_eq!(listed[0]["name"], "about");
    assert_eq!(listed[0]["steps"][0]["action"], "visit");

    let text = ralph(repo.path(), &[], &["flow", "list"]);
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(
        text.contains("about") && text.contains("  1. visit /about") && text.contains("  2. snapshot page"),
        "{text}"
    );
}

#[test]
fn a_runs_flow_results_are_shown_as_json_and_as_text() {
    let repo = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(repo.path().join(".ralph/flows")).unwrap();
    std::fs::write(
        repo.path().join(".ralph/config.toml"),
        "[[pipeline]]\nname = \"verify\"\nkind = \"verify\"\n",
    )
    .unwrap();
    std::fs::write(
        repo.path().join(".ralph/flows/hello.toml"),
        "[[step]]\nrun = \"echo hello\"\nsnapshot = \"said\"\n",
    )
    .unwrap();
    ralph_core::testkit::git(repo.path(), &["add", "-A"]);
    ralph_core::testkit::git(repo.path(), &["commit", "-q", "-m", "add a flow"]);
    let run = start(repo.path(), &[], "add a thing");
    watch(repo.path(), &run);

    let shown = json(&ralph(repo.path(), &[], &["--json", "flows", &run]));
    let text = ralph(repo.path(), &[], &["flows", &run]);

    assert_eq!(
        (shown[0]["flow"].as_str(), shown[0]["target"].as_str()),
        (Some("hello"), Some("change"))
    );
    assert_eq!(shown[0]["snapshots"][0], "said");
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(text.contains("hello (on the change)\n   passed, 1 snapshot\n   /"), "{text}");
}

#[test]
fn differences_from_before_the_change_are_shown_and_accepted_by_approving() {
    let repo = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(repo.path().join(".ralph/flows")).unwrap();
    std::fs::write(repo.path().join(".ralph/config.toml"), "[[pipeline]]\nname = \"implement\"\nkind = \"agent\"\nprompt = \"implement\"\n\n[[pipeline]]\nname = \"verify\"\nkind = \"verify\"\n").unwrap();
    std::fs::write(
        repo.path().join(".ralph/flows/history.toml"),
        "[[step]]\nrun = \"git log --oneline | wc -l\"\nsnapshot = \"commits\"\n",
    )
    .unwrap();
    ralph_core::testkit::git(repo.path(), &["add", "-A"]);
    ralph_core::testkit::git(repo.path(), &["commit", "-q", "-m", "add a flow"]);
    let run = start_with(repo.path(), &[], &["--json", "start", "add a thing"]);

    let (code, last) = watch(repo.path(), &run);
    let shown = json(&ralph(repo.path(), &[], &["--json", "differences", &run]));
    let text = ralph(repo.path(), &[], &["differences", &run]);

    assert_eq!((code, last["artifact"].as_str()), (Some(2), Some("differences")));
    assert_eq!(
        (shown[0]["flow"].as_str(), shown[0]["kind"].as_str(), shown[0]["accepted"].as_bool()),
        (Some("history"), Some("changed"), Some(false))
    );
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(
        text.contains("history/commits (changed) [not sorted]\n--- before\n+++ after"),
        "{text}"
    );

    ralph(repo.path(), &[], &["approve", &run]);
    let (code, _) = watch(repo.path(), &run);
    let shown = json(&ralph(repo.path(), &[], &["--json", "differences", &run]));

    assert_eq!((code, shown[0]["accepted"].as_bool()), (Some(0), Some(true)));
}

#[test]
fn a_runs_demo_is_shown_as_json_and_as_text() {
    let repo = ralph_core::testkit::git_repo();
    std::fs::create_dir_all(repo.path().join(".ralph/flows")).unwrap();
    std::fs::write(
        repo.path().join(".ralph/config.toml"),
        "[[pipeline]]\nname = \"demo\"\nkind = \"demo\"\n",
    )
    .unwrap();
    std::fs::write(
        repo.path().join(".ralph/flows/tour.toml"),
        "demo = true\n\n[[step]]\nrun = \"echo hello\"\n",
    )
    .unwrap();
    ralph_core::testkit::git(repo.path(), &["add", "-A"]);
    ralph_core::testkit::git(repo.path(), &["commit", "-q", "-m", "add a flow"]);
    let run = start(repo.path(), &[], "add a thing");
    watch(repo.path(), &run);

    let shown = json(&ralph(repo.path(), &[], &["--json", "demo", &run]));
    let text = ralph(repo.path(), &[], &["demo", &run]);

    assert_eq!(shown[0]["flow"], "tour");
    assert!(shown[0]["transcript"].as_str().unwrap().ends_with("demo/tour/transcript.txt"));
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(text.starts_with("tour\n   /") && text.contains("transcript.txt"), "{text}");
}

fn watch(repo: &Path, run: &str) -> (Option<i32>, Value) {
    let watched = ralph(repo, &[], &["--json", "watch", run]);
    (watched.status.code(), json_lines(&watched).pop().unwrap())
}

#[test]
fn an_agent_can_answer_questions_request_changes_and_approve_the_design() {
    let repo = ralph_core::testkit::git_repo();
    let questions = [("RALPH_MOCK_QUESTIONS", "- Which database?\n")];
    let run = start_with(repo.path(), &questions, &["--json", "start", "add a thing"]);

    let (code, last) = watch(repo.path(), &run);
    assert_eq!((code, last["type"].as_str()), (Some(2), Some("questions_asked")));
    let shown = json(&ralph(repo.path(), &[], &["--json", "show", &run]));
    assert_eq!(shown["status"], "waiting");
    assert_eq!(shown["waiting"]["for"], "answers");
    assert_eq!(shown["waiting"]["questions"][0], "Which database?");

    let answered = json(&ralph(repo.path(), &[], &["--json", "answer", &run, "postgres"]));
    assert_eq!(answered["outcome"], "answered");
    let (code, last) = watch(repo.path(), &run);
    assert_eq!((code, last["type"].as_str()), (Some(2), Some("approval_requested")));

    let revised = json(&ralph(repo.path(), &[], &["--json", "revise", &run, "make it smaller"]));
    assert_eq!(revised["outcome"], "revision_requested");
    let (code, last) = watch(repo.path(), &run);
    assert_eq!((code, last["type"].as_str()), (Some(2), Some("approval_requested")));

    let approved = json(&ralph(repo.path(), &[], &["--json", "approve", &run]));
    assert_eq!(approved["outcome"], "approved");
    let (code, last) = watch(repo.path(), &run);
    assert_eq!((code, last["artifact"].as_str()), (Some(2), Some("slices")));

    ralph(repo.path(), &[], &["approve", &run]);
    let (code, last) = watch(repo.path(), &run);
    assert_eq!((code, last["type"].as_str()), (Some(0), Some("run_completed")));
}

#[test]
fn a_person_watching_a_waiting_run_is_told_how_to_reply() {
    let repo = ralph_core::testkit::git_repo();
    let questions = [("RALPH_MOCK_QUESTIONS", "- Which database?\n")];
    let run = start_with(repo.path(), &questions, &["--json", "start", "add a thing"]);

    let watched = ralph(repo.path(), &[], &["watch", &run]);
    let rejected = ralph(repo.path(), &[], &["approve", &run]);

    let text = String::from_utf8_lossy(&watched.stdout);
    assert!(text.contains("1. Which database?"), "{text}");
    assert!(text.contains(&format!("ralph answer {run}")), "{text}");
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("is not waiting for approval"));
}

#[test]
fn answers_and_feedback_may_start_with_a_dash() {
    let repo = ralph_core::testkit::git_repo();
    let questions = [("RALPH_MOCK_QUESTIONS", "- How is a negative total shown?\n")];
    let run = start_with(repo.path(), &questions, &["--json", "start", "add a thing"]);
    watch(repo.path(), &run);

    let answered = ralph(repo.path(), &[], &["answer", &run, "-$5.00"]);
    watch(repo.path(), &run);
    let revised = ralph(repo.path(), &[], &["revise", &run, "- drop the second step"]);

    assert!(answered.status.success(), "{answered:?}");
    assert!(revised.status.success(), "{revised:?}");
}

#[test]
fn a_runs_slices_are_listed_as_json_and_as_text() {
    let repo = ralph_core::testkit::git_repo();
    let run = start(repo.path(), &[], "add a thing");
    watch(repo.path(), &run);

    let listed = json(&ralph(repo.path(), &[], &["--json", "slices", &run]));
    let text = ralph(repo.path(), &[], &["slices", &run]);

    assert_eq!(listed[0]["name"], "Mock slice");
    assert_eq!(listed[0]["tests"][0], "a mock behaviour");
    assert!(String::from_utf8_lossy(&text.stdout).contains("1. Mock slice"));
}

#[test]
fn a_run_can_pause_after_each_slice() {
    let repo = ralph_core::testkit::git_repo();
    let slices = "[[slice]]\nname = \"One\"\noutcome = \"First.\"\ntests = [\"a\"]\n\n[[slice]]\nname = \"Two\"\noutcome = \"Second.\"\ntests = [\"b\"]\n";
    let env = [("RALPH_MOCK_SLICES", slices)];
    let run = start_with(
        repo.path(),
        &env,
        &["--json", "start", "--auto", "--pause-per-slice", "add a thing"],
    );

    let (code, last) = watch(repo.path(), &run);
    let listed = String::from_utf8_lossy(&ralph(repo.path(), &[], &["slices", &run]).stdout).into_owned();

    assert_eq!((code, last["artifact"].as_str()), (Some(2), Some("slice 1, One")));
    assert!(
        listed.contains(&format!("1. One (building on ralph/{run}-1-one)\n   First.\n   - a")),
        "{listed}"
    );
    assert!(listed.contains("2. Two (pending)"), "{listed}");

    ralph(repo.path(), &[], &["approve", &run]);
    let (code, _) = watch(repo.path(), &run);
    assert_eq!(code, Some(0));
}

#[test]
fn a_runs_prototype_is_shown_with_its_branch_notes_and_screenshots() {
    let repo = ralph_core::testkit::git_repo();
    let run = start_with(repo.path(), &[("RALPH_MOCK_UI", "1")], &["--json", "start", "add a page"]);
    watch(repo.path(), &run);
    ralph(repo.path(), &[], &["approve", &run]);
    let (code, last) = watch(repo.path(), &run);
    assert_eq!((code, last["artifact"].as_str()), (Some(2), Some("prototype")));

    let shown = json(&ralph(repo.path(), &[], &["--json", "prototype", &run]));
    let text = String::from_utf8_lossy(&ralph(repo.path(), &[], &["prototype", &run]).stdout).into_owned();
    let none = ralph(repo.path(), &[], &["prototype", &start(repo.path(), &[], "no page")]);

    assert_eq!(shown["branch"], format!("ralph/{run}-prototype"));
    assert!(shown["screenshots"][0].as_str().unwrap().ends_with("mock-screen.png"));
    assert!(text.contains("mock prototype") && text.contains("mock-screen.png"), "{text}");
    assert!(String::from_utf8_lossy(&none.stdout).contains("no prototype"));
}

#[test]
fn an_agent_can_send_a_note_to_a_run_and_follow_up_once_it_has_finished() {
    let repo = ralph_core::testkit::git_repo();
    let run = start_with(repo.path(), &[], &["--json", "start", "add a thing"]);
    watch(repo.path(), &run);

    let early = ralph(repo.path(), &[], &["follow-up", &run, "tidy the names"]);
    assert!(!early.status.success());
    assert!(String::from_utf8_lossy(&early.stderr).contains("has not finished"), "{early:?}");
    let steered = json(&ralph(repo.path(), &[], &["--json", "steer", &run, "- keep it small"]));
    assert_eq!(steered["outcome"], "steered");
    assert_eq!(
        json(&ralph(repo.path(), &[], &["--json", "show", &run]))["notes"][0],
        "- keep it small"
    );

    ralph(repo.path(), &[], &["cancel", &run]);
    let cancelled = (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        watch(repo.path(), &run).1["type"] == "run_cancelled"
    });
    assert!(cancelled);
    let late = ralph(repo.path(), &[], &["steer", &run, "too late"]);
    assert!(String::from_utf8_lossy(&late.stderr).contains("has already finished"), "{late:?}");

    let run = start(repo.path(), &[], "add another thing");
    watch(repo.path(), &run);
    let followed = ralph(repo.path(), &[], &["follow-up", &run, "tidy the names"]);
    assert_eq!(
        String::from_utf8_lossy(&followed.stdout).trim(),
        format!("run {run} continues with your feedback")
    );
    let (code, last) = watch(repo.path(), &run);
    assert_eq!((code, last["type"].as_str()), (Some(0), Some("run_completed")));
    let shown = json(&ralph(repo.path(), &[], &["--json", "show", &run]));
    assert_eq!(shown["slices"][1]["outcome"], "tidy the names");
}

#[test]
fn help_for_a_command_says_how_to_use_it_and_the_app_is_explained() {
    let repo = ralph_core::testkit::git_repo();
    let help = |args: &[&str]| String::from_utf8_lossy(&ralph(repo.path(), &[], args).stdout).into_owned();

    let watch = help(&["watch", "--help"]);
    assert!(watch.contains("Exit codes:") && watch.contains("2  the run is waiting"), "{watch}");
    let app = help(&["help", "app"]);
    assert!(
        app.contains("Start run") && app.contains("Follow up") && app.contains("ralph-app [repo]"),
        "{app}"
    );
    let old = ralph(repo.path(), &[], &["run", "list"]);
    assert!(!old.status.success());
}
