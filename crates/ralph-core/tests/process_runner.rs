#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::time::{Duration, Instant};

use ralph_core::config::RepoConfig;
use ralph_core::runner::{self, OutputFormat, ProcessRunner, RunContext, Runner, RunnerError};
use ralph_core::timing::Usage;

fn sh(script: &str, format: OutputFormat) -> ProcessRunner {
    ProcessRunner::new(vec!["sh".into(), "-c".into(), script.into()], format)
}

fn run(runner: &dyn Runner, prompt: &str, workdir: &Path, cancel_after: Option<usize>) -> (Result<(), RunnerError>, Vec<String>) {
    let (result, lines, _) = run_metered(runner, prompt, workdir, cancel_after);
    (result, lines)
}

fn run_metered(
    runner: &dyn Runner,
    prompt: &str,
    workdir: &Path,
    cancel_after: Option<usize>,
) -> (Result<(), RunnerError>, Vec<String>, Vec<Usage>) {
    let mut lines = Vec::new();
    let mut used = Vec::new();
    let mut usage = |spent: Usage| used.push(spent);
    let mut polls = 0;
    let mut emit = |line: String| lines.push(line);
    let mut cancelled = || {
        polls += 1;
        cancel_after.is_some_and(|limit| polls > limit)
    };
    let result = runner.run(
        prompt,
        &mut RunContext {
            workdir,
            artifact: None,
            emit: &mut emit,
            cancelled: &mut cancelled,
            usage: &mut usage,
        },
    );
    (result, lines, used)
}

#[test]
fn the_agent_gets_the_prompt_on_stdin_and_runs_in_the_worktree() {
    let dir = tempfile::tempdir().unwrap();

    let (result, lines) = run(&sh("cat; echo; pwd", OutputFormat::Text), "line one\nline two", dir.path(), None);

    assert_eq!(result, Ok(()));
    assert_eq!(&lines[..2], ["line one", "line two"]);
    assert!(lines[2].ends_with(dir.path().file_name().unwrap().to_str().unwrap()), "{lines:?}");
}

#[test]
fn a_failing_agent_reports_its_exit_status_and_stderr() {
    let dir = tempfile::tempdir().unwrap();

    let (result, _) = run(&sh("echo 'rate limited' >&2; exit 7", OutputFormat::Text), "p", dir.path(), None);

    let Err(RunnerError::Failed(message)) = result else {
        panic!("{result:?}")
    };
    assert!(message.contains('7'), "{message}");
    assert!(message.contains("rate limited"), "{message}");
}

#[test]
fn a_missing_agent_program_is_reported_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let runner = ProcessRunner::new(vec!["definitely-not-installed-agent".into()], OutputFormat::Text);

    let (result, _) = run(&runner, "p", dir.path(), None);

    let Err(RunnerError::Failed(message)) = result else {
        panic!("{result:?}")
    };
    assert!(message.contains("definitely-not-installed-agent"), "{message}");
}

#[test]
fn cancelling_stops_a_running_agent_promptly() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();

    let (result, _) = run(&sh("sleep 30", OutputFormat::Text), "p", dir.path(), Some(2));

    assert_eq!(result, Err(RunnerError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn claude_stream_output_is_shown_as_readable_lines() {
    let dir = tempfile::tempdir().unwrap();
    let stream = r#"cat >/dev/null
echo '{"type":"system","subtype":"init"}'
echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Reading the code."},{"type":"tool_use","name":"Bash","input":{"command":"cargo test"}}]}}'
echo '{"type":"user","message":{"content":[]}}'
echo '{"type":"result","subtype":"success","is_error":false,"result":"done"}'"#;

    let (result, lines) = run(&sh(stream, OutputFormat::ClaudeStreamJson), "p", dir.path(), None);

    assert_eq!(result, Ok(()));
    assert_eq!(lines, ["Reading the code.", "tool: Bash cargo test"]);
}

#[test]
fn a_claude_result_reports_what_the_agent_used() {
    let dir = tempfile::tempdir().unwrap();
    let stream = r#"cat >/dev/null
echo '{"type":"result","subtype":"success","is_error":false,"result":"done","num_turns":4,"total_cost_usd":0.25,"duration_api_ms":900,"usage":{"input_tokens":10,"cache_creation_input_tokens":5,"cache_read_input_tokens":300,"output_tokens":70}}'"#;

    let (result, _, used) = run_metered(&sh(stream, OutputFormat::ClaudeStreamJson), "p", dir.path(), None);

    assert_eq!(result, Ok(()));
    let expected = Usage {
        turns: 4,
        input_tokens: 15,
        cached_tokens: 300,
        output_tokens: 70,
        cost_usd: 0.25,
        api_ms: 900,
    };
    assert_eq!(used, [expected]);
}

#[test]
fn a_claude_error_result_fails_the_phase_with_its_message() {
    let dir = tempfile::tempdir().unwrap();
    let stream =
        r#"cat >/dev/null; echo '{"type":"result","subtype":"error_during_execution","is_error":true,"result":"credit balance too low"}'"#;

    let (result, _) = run(&sh(stream, OutputFormat::ClaudeStreamJson), "p", dir.path(), None);

    assert_eq!(result, Err(RunnerError::Failed("credit balance too low".into())));
}

#[test]
fn runners_are_chosen_by_name_from_built_ins_and_repo_config() {
    let config: RepoConfig = toml::from_str("runner = \"mine\"\n\n[runners.mine]\ncommand = [\"my-agent\", \"--yes\"]\n").unwrap();

    assert!(runner::resolve(None, &config).is_ok());
    assert!(runner::resolve(Some("claude"), &config).is_ok());
    assert!(runner::resolve(Some("pi"), &config).is_ok());
    assert!(runner::resolve(Some("mock"), &config).is_ok());
    let message = runner::resolve(Some("nope"), &config).err().unwrap();
    assert!(
        message.contains("nope") && message.contains("mine") && message.contains("claude") && message.contains("pi"),
        "{message}"
    );
    assert!(runner::resolve(None, &RepoConfig::default()).is_ok());
}
