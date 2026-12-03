#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::Command;

pub fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "-c",
            "user.name=ralph",
            "-c",
            "user.email=ralph@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .expect("git is installed");
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

pub fn git_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(dir.path(), &["commit", "-q", "--allow-empty", "-m", "initial commit"]);
    dir
}

pub const CLASSIC_STEPS: &str = r###"
[[pipeline]]
name = "clarify"
kind = "ask"
prompt = "clarify"

[[pipeline]]
name = "design"
kind = "agent"
prompt = "design"
produces = "design"
requires = ["## Outcome", "## Architecture", "## Program design", "## Alternatives", "## Risks", "## Test strategy", "User interface:"]
approve = true

[[pipeline]]
name = "prototype"
kind = "prototype"
prompt = "prototype"

[[pipeline]]
name = "slices"
kind = "slices"
prompt = "slices"

[[pipeline]]
name = "tests"
kind = "agent"
prompt = "write-tests"
per_slice = true

[[pipeline]]
name = "red"
kind = "gate"
commands = ["test"]
skip_missing = true
expect = "fail"
fix = "tests-must-fail"
when_changed = true
per_slice = true

[[pipeline]]
name = "implement"
kind = "agent"
prompt = "implement"
per_slice = true

[[pipeline]]
name = "checks"
kind = "gate"
commands = ["format", "lint", "test"]
skip_missing = true
fix = "fix"
per_slice = true

[[pipeline]]
name = "review"
kind = "review"
prompt = "review"
fix = "address-review"
per_slice = true

[[pipeline]]
name = "recheck"
kind = "gate"
commands = ["format", "lint", "test"]
skip_missing = true
fix = "fix"
when_changed = true
per_slice = true

[[pipeline]]
name = "verify"
kind = "verify"
fix = "fix-flow"
triage = "triage"

[[pipeline]]
name = "demo"
kind = "demo"

[[pipeline]]
name = "publish"
kind = "publish"
prompt = "pr-description"
"###;

pub fn classic_repo() -> tempfile::TempDir {
    let dir = git_repo();
    let _ = std::fs::create_dir_all(dir.path().join(".ralph"));
    let _ = std::fs::write(dir.path().join(".ralph/config.toml"), CLASSIC_STEPS);
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "use the classic steps"]);
    dir
}
