use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::config::RepoConfig;
use crate::process;
use crate::timing::Usage;

pub const MOCK_PLAN: &str = "## Approach\nmock approach\n\n## Risks\nnone\n\n## Tests\nmock tests\n";
pub const MOCK_SLICES: &str = "[[slice]]\nname = \"Mock slice\"\noutcome = \"The mock outcome.\"\ntests = [\"a mock behaviour\"]\n";
pub const RUNNER_ENV: &str = "RALPH_RUNNER";
pub const DEFAULT_RUNNER: &str = "pi";

#[cfg(test)]
mod tests {
    use super::DEFAULT_RUNNER;

    #[test]
    fn pi_is_the_default_runner() {
        assert_eq!(DEFAULT_RUNNER, "pi");
    }
}
const BUILT_IN: [&str; 3] = ["claude", "pi", "mock"];
const PI_COMMAND: [&str; 3] = ["pi", "--print", "--no-session"];
const CLAUDE_COMMAND: [&str; 6] = [
    "claude",
    "--print",
    "--verbose",
    "--output-format",
    "stream-json",
    "--dangerously-skip-permissions",
];
const POLL: Duration = Duration::from_millis(100);
const STDERR_TAIL_LINES: usize = 20;
const TOOL_SUMMARY_KEYS: [&str; 6] = ["command", "file_path", "path", "pattern", "url", "description"];
const TOOL_SUMMARY_CHARS: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunnerError {
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
}

pub struct RunContext<'a> {
    pub workdir: &'a Path,
    pub artifact: Option<&'a Path>,
    pub emit: &'a mut dyn FnMut(String),
    pub cancelled: &'a mut dyn FnMut() -> bool,
    pub usage: &'a mut dyn FnMut(Usage),
}

pub trait Runner: Send + Sync {
    fn run(&self, prompt: &str, ctx: &mut RunContext<'_>) -> Result<(), RunnerError>;
}

#[derive(Debug, Clone, Default)]
pub struct MockRunner {
    lines: Vec<String>,
    delay: Duration,
    failure: Option<String>,
    touch: Option<String>,
    touch_when: Vec<(String, String)>,
    remove_when: Vec<(String, String)>,
    files: Vec<(String, String)>,
    commit: bool,
    turns: BTreeMap<String, Vec<String>>,
    written: Arc<Mutex<BTreeMap<String, usize>>>,
    artifacts: BTreeMap<String, String>,
    skip_artifacts: bool,
    prompts: Arc<Mutex<Vec<String>>>,
    finish_when: Option<String>,
    fail_when: Option<(String, String)>,
}

impl MockRunner {
    pub fn with_lines<S: Into<String>>(lines: impl IntoIterator<Item = S>) -> Self {
        Self {
            lines: lines.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    pub fn delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    pub fn touching(mut self, file: impl Into<String>) -> Self {
        self.touch = Some(file.into());
        self
    }

    pub fn touching_when(mut self, prompt_contains: impl Into<String>, file: impl Into<String>) -> Self {
        self.touch_when.push((prompt_contains.into(), file.into()));
        self
    }

    pub fn removing_when(mut self, prompt_contains: impl Into<String>, file: impl Into<String>) -> Self {
        self.remove_when.push((prompt_contains.into(), file.into()));
        self
    }

    pub fn writing_file(mut self, file: impl Into<String>, text: impl Into<String>) -> Self {
        self.files.push((file.into(), text.into()));
        self
    }

    pub fn committing(mut self) -> Self {
        self.commit = true;
        self
    }

    pub fn writing_in_turn<S: Into<String>>(mut self, artifact: impl Into<String>, texts: impl IntoIterator<Item = S>) -> Self {
        self.turns.insert(artifact.into(), texts.into_iter().map(Into::into).collect());
        self
    }

    fn artifact_text(&self, name: &str) -> String {
        let turn = self.written.lock().ok().map_or(0, |mut written| {
            let count = written.entry(name.to_owned()).or_default();
            *count += 1;
            *count - 1
        });
        let in_turn = self.turns.get(name).and_then(|texts| texts.get(turn).or(texts.last()));
        in_turn.or(self.artifacts.get(name)).cloned().unwrap_or_else(|| match name {
            "plan" => MOCK_PLAN.to_owned(),
            "slices" => MOCK_SLICES.to_owned(),
            "plan-review" => String::new(),
            _ => format!("mock {name}\n"),
        })
    }

    pub fn writing(mut self, artifact: impl Into<String>, text: impl Into<String>) -> Self {
        self.artifacts.insert(artifact.into(), text.into());
        self
    }

    pub fn writing_nothing(mut self) -> Self {
        self.skip_artifacts = true;
        self
    }

    pub fn prompts(&self) -> Vec<String> {
        self.prompts.lock().map(|prompts| prompts.clone()).unwrap_or_default()
    }

    pub fn finishing_when(mut self, prompt_contains: impl Into<String>) -> Self {
        self.finish_when = Some(prompt_contains.into());
        self
    }

    pub fn failing_when(mut self, prompt_contains: impl Into<String>, without: impl Into<String>) -> Self {
        self.fail_when = Some((prompt_contains.into(), without.into()));
        self
    }

    pub fn failing(mut self, error: impl Into<String>) -> Self {
        self.failure = Some(error.into());
        self
    }
}

impl Runner for MockRunner {
    fn run(&self, prompt: &str, ctx: &mut RunContext<'_>) -> Result<(), RunnerError> {
        if let Ok(mut prompts) = self.prompts.lock() {
            prompts.push(prompt.to_owned());
        }
        if let Some((_, without)) = self
            .fail_when
            .as_ref()
            .filter(|(with, without)| prompt.contains(with) && !prompt.contains(without))
        {
            return Err(RunnerError::Failed(format!("mock runner: not told to {without}")));
        }
        let matching = self
            .touch_when
            .iter()
            .filter(|(needle, _)| prompt.contains(needle))
            .map(|(_, file)| file);
        for file in self.touch.iter().chain(matching) {
            std::fs::write(ctx.workdir.join(file), "touched\n").map_err(|err| RunnerError::Failed(err.to_string()))?;
        }
        for (file, text) in &self.files {
            if let Some(parent) = ctx.workdir.join(file).parent() {
                std::fs::create_dir_all(parent).map_err(|err| RunnerError::Failed(err.to_string()))?;
            }
            std::fs::write(ctx.workdir.join(file), text).map_err(|err| RunnerError::Failed(err.to_string()))?;
        }
        for (_, file) in self.remove_when.iter().filter(|(needle, _)| prompt.contains(needle)) {
            let _ = std::fs::remove_file(ctx.workdir.join(file));
        }
        if let Some(path) = ctx.artifact.filter(|_| !self.skip_artifacts) {
            let name = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
            std::fs::write(path, self.artifact_text(name)).map_err(|err| RunnerError::Failed(err.to_string()))?;
        }
        if self.commit {
            let identity = [
                "-c",
                "user.name=ralph",
                "-c",
                "user.email=ralph@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ];
            for args in [&["add", "-A"][..], &["commit", "--quiet", "--allow-empty", "-m", "mock change"]] {
                let done = Command::new("git").current_dir(ctx.workdir).args(identity).args(args).output();
                if !done.is_ok_and(|output| output.status.success()) {
                    return Err(RunnerError::Failed(format!("mock runner: git {} failed", args[0])));
                }
            }
        }
        let told = self.finish_when.as_ref().is_some_and(|needle| prompt.contains(needle));
        for line in self.lines.iter().filter(|_| !told) {
            if (ctx.cancelled)() {
                return Err(RunnerError::Cancelled);
            }
            (ctx.emit)(line.clone());
            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }
        }
        match &self.failure {
            Some(error) => Err(RunnerError::Failed(error.clone())),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutputFormat {
    #[default]
    Text,
    ClaudeStreamJson,
}

#[derive(Debug, Clone)]
pub struct ProcessRunner {
    command: Vec<String>,
    format: OutputFormat,
}

impl ProcessRunner {
    pub fn new(command: Vec<String>, format: OutputFormat) -> Self {
        Self { command, format }
    }

    pub fn claude() -> Self {
        Self::new(CLAUDE_COMMAND.map(String::from).to_vec(), OutputFormat::ClaudeStreamJson)
    }

    pub fn pi() -> Self {
        Self::new(PI_COMMAND.map(String::from).to_vec(), OutputFormat::Text)
    }
}

impl Runner for ProcessRunner {
    fn run(&self, prompt: &str, ctx: &mut RunContext<'_>) -> Result<(), RunnerError> {
        let Some((program, args)) = self.command.split_first() else {
            return Err(RunnerError::Failed("the runner has an empty command".into()));
        };
        let start_failed = |error: std::io::Error| RunnerError::Failed(format!("could not start {program}: {error}"));
        let mut command = Command::new(program);
        command.args(args).current_dir(ctx.workdir);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        process::in_own_group(&mut command);
        let mut child = command.spawn().map_err(start_failed)?;

        let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let prompt = prompt.to_owned();
        std::thread::spawn(move || {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(prompt.as_bytes());
            }
        });
        let errors = std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut stderr) = stderr {
                let _ = stderr.read_to_string(&mut text);
            }
            text
        });
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            let Some(stdout) = stdout else { return };
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });

        let mut reported = None;
        loop {
            match lines.recv_timeout(POLL) {
                Ok(line) => match self.format {
                    OutputFormat::Text => (ctx.emit)(line),
                    OutputFormat::ClaudeStreamJson => read_claude_line(&line, ctx.emit, ctx.usage, &mut reported),
                },
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if (ctx.cancelled)() {
                process::stop_group(&mut child);
                return Err(RunnerError::Cancelled);
            }
        }

        let status = child.wait().map_err(start_failed)?;
        if let Some(message) = reported {
            return Err(RunnerError::Failed(message));
        }
        if status.success() {
            return Ok(());
        }
        let errors = process::tail(&errors.join().unwrap_or_default(), STDERR_TAIL_LINES);
        Err(RunnerError::Failed(
            format!("{program} failed ({status})\n{errors}").trim_end().to_owned(),
        ))
    }
}

fn read_claude_line(line: &str, emit: &mut dyn FnMut(String), usage: &mut dyn FnMut(Usage), failure: &mut Option<String>) {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        if !line.trim().is_empty() {
            emit(line.to_owned());
        }
        return;
    };
    if message["type"].as_str() == Some("result") {
        let number = |value: &Value| value.as_u64().unwrap_or(0);
        let tokens = &message["usage"];
        usage(Usage {
            turns: number(&message["num_turns"]),
            input_tokens: number(&tokens["input_tokens"]) + number(&tokens["cache_creation_input_tokens"]),
            cached_tokens: number(&tokens["cache_read_input_tokens"]),
            output_tokens: number(&tokens["output_tokens"]),
            cost_usd: message["total_cost_usd"].as_f64().unwrap_or(0.0),
            api_ms: number(&message["duration_api_ms"]),
        });
    }
    match message["type"].as_str() {
        Some("assistant") => {
            for block in message["message"]["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => block["text"]
                        .as_str()
                        .into_iter()
                        .flat_map(str::lines)
                        .filter(|line| !line.trim().is_empty())
                        .for_each(|line| emit(line.to_owned())),
                    Some("tool_use") => emit(describe_tool(block)),
                    _ => {}
                }
            }
        }
        Some("result") if message["is_error"].as_bool() == Some(true) || message["subtype"].as_str() != Some("success") => {
            let text = message["result"]
                .as_str()
                .or(message["subtype"].as_str())
                .unwrap_or("the agent reported an error");
            *failure = Some(text.to_owned());
        }
        _ => {}
    }
}

fn describe_tool(block: &Value) -> String {
    let name = block["name"].as_str().unwrap_or("unknown");
    let detail = TOOL_SUMMARY_KEYS
        .iter()
        .find_map(|key| block["input"][key].as_str())
        .and_then(|text| text.lines().next())
        .map(|line| line.chars().take(TOOL_SUMMARY_CHARS).collect::<String>());
    match detail {
        Some(detail) => format!("tool: {name} {detail}"),
        None => format!("tool: {name}"),
    }
}

pub fn resolve(name: Option<&str>, config: &RepoConfig) -> Result<Box<dyn Runner>, String> {
    let name = name.or(config.runner.as_deref()).unwrap_or(DEFAULT_RUNNER);
    if let Some(custom) = config.runners.get(name) {
        if custom.command.is_empty() {
            return Err(format!("runner {name:?} has an empty command"));
        }
        return Ok(Box::new(ProcessRunner::new(custom.command.clone(), custom.format)));
    }
    match name {
        "claude" => Ok(Box::new(ProcessRunner::claude())),
        "pi" => Ok(Box::new(ProcessRunner::pi())),
        "mock" => Ok(Box::new(mock_from_env())),
        _ => {
            let known: Vec<&str> = config.runners.keys().map(String::as_str).chain(BUILT_IN).collect();
            Err(format!("unknown runner {name:?} (available: {})", known.join(", ")))
        }
    }
}

fn mock_from_env() -> MockRunner {
    let number = |name: &str, default: u64| std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default);
    let lines = number("RALPH_MOCK_LINES", 3);
    let runner = MockRunner::with_lines((1..=lines).map(|n| format!("mock output {n}")))
        .delay(Duration::from_millis(number("RALPH_MOCK_DELAY_MS", 0)));
    let scripted = [("RALPH_MOCK_SLICES", "slices"), ("RALPH_MOCK_ENVIRONMENT", "environment")];
    scripted
        .into_iter()
        .fold(runner.committing(), |runner, (variable, artifact)| match std::env::var(variable) {
            Ok(text) => runner.writing(artifact, text),
            Err(_) => runner,
        })
}
