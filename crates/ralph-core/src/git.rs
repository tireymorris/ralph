use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, Result};

const STATE_EXCLUDE: &str = ".ralph/state/";

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let failed = |message: String| Error::Git {
        command: format!("git {}", args.join(" ")),
        message,
    };
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|err| failed(err.to_string()))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(failed(String::from_utf8_lossy(&output.stderr).trim().to_owned()))
    }
}

pub fn ensure_ready(repo: &Path) -> Result<()> {
    if git(repo, &["rev-parse", "--is-inside-work-tree"]).is_err() {
        return Err(Error::NotAGitRepo { path: repo.to_owned() });
    }
    if git(repo, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_err() {
        return Err(Error::NoCommits { path: repo.to_owned() });
    }
    exclude_state(repo)
}

pub fn is_repository(dir: &Path) -> bool {
    git(dir, &["rev-parse", "--is-inside-work-tree"]).is_ok()
}

pub fn current_branch(dir: &Path) -> Option<String> {
    git(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok()
}

pub fn head(dir: &Path) -> Result<String> {
    git(dir, &["rev-parse", "HEAD"])
}

pub fn has_remote(dir: &Path, remote: &str) -> bool {
    git(dir, &["remote", "get-url", remote]).is_ok()
}

pub fn has_commits_since(dir: &Path, base: &str) -> Result<bool> {
    Ok(git(dir, &["rev-list", "--count", &format!("{base}..HEAD")])? != "0")
}

pub fn commit_only(dir: &Path, paths: &[&str], message: &str) -> Result<()> {
    let mut add = vec!["add", "--"];
    add.extend(paths);
    git(dir, &add)?;
    let mut commit = vec!["commit", "--quiet", "--only", "-m", message, "--"];
    commit.extend(paths);
    git(dir, &commit).map(drop)
}

pub fn commit_everything(dir: &Path, message: &str) -> Result<()> {
    git(dir, &["add", "--all"])?;
    if git(dir, &["diff", "--cached", "--quiet"]).is_ok() {
        return Ok(());
    }
    git(dir, &["commit", "--quiet", "-m", message]).map(drop)
}

pub fn push(dir: &Path, remote: &str, branch: &str) -> Result<()> {
    git(dir, &["push", "--quiet", "--set-upstream", remote, branch]).map(drop)
}

pub fn switch_to_new_branch(dir: &Path, branch: &str) -> Result<()> {
    git(dir, &["switch", "--quiet", "--create", branch]).map(drop)
}

pub fn switch(dir: &Path, branch: &str) -> Result<()> {
    git(dir, &["switch", "--quiet", branch]).map(drop)
}

pub fn has_branch(dir: &Path, branch: &str) -> bool {
    git(dir, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok()
}

pub fn tip(dir: &Path, branch: &str) -> Result<String> {
    git(dir, &["rev-parse", branch])
}

pub fn switch_back(dir: &Path, branch: &str) -> Result<()> {
    git(dir, &["checkout", "--force", "--quiet", branch])?;
    git(dir, &["clean", "--force", "-d", "--quiet"]).map(drop)
}

pub fn summary_since(dir: &Path, base: &str) -> Result<String> {
    let range = format!("{base}..HEAD");
    let commits = git(dir, &["log", "--oneline", "--reverse", &range])?;
    let files = git(dir, &["diff", "--stat", &range])?;
    Ok(format!("{commits}\n\n{files}").trim().to_owned())
}

pub fn diff_since(dir: &Path, base: &str) -> Result<String> {
    git(dir, &["diff", "--no-color", "--no-ext-diff", "--find-renames", base])
}

pub fn snapshot(dir: &Path) -> Result<String> {
    Ok(format!(
        "{}\n{}",
        git(dir, &["rev-parse", "HEAD"])?,
        git(dir, &["status", "--porcelain"])?
    ))
}

pub fn add_worktree(repo: &Path, path: &Path, branch: &str) -> Result<()> {
    let path = path.to_string_lossy();
    git(repo, &["worktree", "add", "--quiet", "-b", branch, &path, "HEAD"]).map(drop)
}

pub fn changed_files(dir: &Path, base: &str, within: &str) -> Result<Vec<PathBuf>> {
    let tracked = git(dir, &["diff", "--name-only", base, "--", within])?;
    let untracked = git(dir, &["ls-files", "--others", "--exclude-standard", "--", within])?;
    Ok(tracked.lines().chain(untracked.lines()).map(PathBuf::from).collect())
}

pub fn is_ignored(dir: &Path, path: &str) -> bool {
    git(dir, &["check-ignore", "-q", path]).is_ok()
}

pub fn show(dir: &Path, branch: &str, path: &str) -> Result<String> {
    git(dir, &["show", &format!("{branch}:{path}")])
}

pub fn take_from(dir: &Path, branch: &str, paths: &[String]) -> Result<()> {
    let mut args = vec!["checkout", branch, "--"];
    args.extend(paths.iter().map(String::as_str));
    git(dir, &args).map(drop)
}

pub fn add_detached_worktree(repo: &Path, path: &Path, commit: &str) -> Result<()> {
    let path = path.to_string_lossy();
    git(repo, &["worktree", "add", "--quiet", "--detach", &path, commit]).map(drop)
}

pub fn remove_worktree(repo: &Path, path: &Path) {
    let _ = git(repo, &["worktree", "remove", "--force", &path.to_string_lossy()]);
}

fn exclude_state(repo: &Path) -> Result<()> {
    let common = PathBuf::from(git(repo, &["rev-parse", "--git-common-dir"])?);
    let info = if common.is_absolute() { common } else { repo.join(common) }.join("info");
    let exclude = info.join("exclude");
    let current = fs::read_to_string(&exclude).unwrap_or_default();
    if current.lines().any(|line| line.trim() == STATE_EXCLUDE) {
        return Ok(());
    }
    fs::create_dir_all(&info).map_err(Error::io(&info))?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&exclude)
        .map_err(Error::io(&exclude))?;
    let separator = if current.is_empty() || current.ends_with('\n') { "" } else { "\n" };
    writeln!(file, "{separator}{STATE_EXCLUDE}").map_err(Error::io(&exclude))
}
