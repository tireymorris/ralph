#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn ralph(repo: &Path, env: &[(&str, &str)], args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ralph"));
    command.arg("--repo").arg(repo).args(args).env("RALPH_RUNNER", "mock");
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
    let output = ralph(repo, env, &["--json", "run", "start", prompt]);
    assert!(output.status.success(), "{output:?}");
    let started = json(&output);
    assert_eq!(started["outcome"], "run_started");
    started["run"].as_str().unwrap().to_owned()
}

#[test]
fn an_agent_can_start_a_run_and_watch_it_complete() {
    let repo = ralph_core::testkit::git_repo();
    let run = start(repo.path(), &[("RALPH_MOCK_LINES", "2")], "add a thing");

    let watched = ralph(repo.path(), &[], &["--json", "run", "watch", &run]);

    assert!(watched.status.success(), "{watched:?}");
    let types: Vec<String> = json_lines(&watched)
        .iter()
        .map(|e| e["type"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(types.first().map(String::as_str), Some("run_created"));
    assert_eq!(types.iter().filter(|t| *t == "output").count(), 2);
    assert!(types.contains(&"phase_started".to_owned()));
    assert_eq!(types.last().map(String::as_str), Some("run_completed"));

    let shown = json(&ralph(repo.path(), &[], &["--json", "run", "show", &run]));
    assert_eq!(shown["status"], "completed");
    assert_eq!(shown["prompt"], "add a thing");

    let listed = json(&ralph(repo.path(), &[], &["--json", "run", "list"]));
    assert_eq!(listed[0]["id"], run.as_str());
}

#[test]
fn cancelling_a_run_stops_it_and_watch_reports_failure() {
    let repo = ralph_core::testkit::git_repo();
    let slow = [("RALPH_MOCK_LINES", "2000"), ("RALPH_MOCK_DELAY_MS", "10")];
    let run = start(repo.path(), &slow, "long job");

    let cancelled = ralph(repo.path(), &[], &["--json", "run", "cancel", &run]);
    assert!(cancelled.status.success(), "{cancelled:?}");
    assert_eq!(json(&cancelled)["outcome"], "cancel_requested");

    let watched = ralph(repo.path(), &[], &["run", "watch", &run]);
    assert!(!watched.status.success());
    let shown = json(&ralph(repo.path(), &[], &["--json", "run", "show", &run]));
    assert_eq!(shown["status"], "cancelled");
}

#[test]
fn a_person_gets_readable_output_without_json() {
    let repo = ralph_core::testkit::git_repo();
    let run = start(repo.path(), &[("RALPH_MOCK_LINES", "1")], "say hi");

    let watched = ralph(repo.path(), &[], &["run", "watch", &run]);
    let text = String::from_utf8_lossy(&watched.stdout);

    assert!(text.contains("mock output 1"), "{text}");
    assert!(text.contains("completed"), "{text}");
}

#[test]
fn an_unknown_run_fails_with_a_clear_error() {
    let repo = ralph_core::testkit::git_repo();

    let output = ralph(repo.path(), &[], &["run", "cancel", "0000-missing"]);

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("run 0000-missing not found"));
}

#[test]
fn an_unsupported_runner_fails_the_run_with_a_reason() {
    let repo = ralph_core::testkit::git_repo();
    let run = start(repo.path(), &[("RALPH_RUNNER", "nope")], "x");

    ralph(repo.path(), &[], &["run", "watch", &run]);
    let shown = json(&ralph(repo.path(), &[], &["--json", "run", "show", &run]));

    assert_eq!(shown["status"], "failed");
    assert!(shown["error"].as_str().unwrap().contains("not supported"));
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
