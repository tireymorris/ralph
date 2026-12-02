use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunnerError {
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
}

pub struct RunContext<'a> {
    pub workdir: &'a Path,
    pub emit: &'a mut dyn FnMut(String),
    pub cancelled: &'a mut dyn FnMut() -> bool,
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
    prompts: Arc<Mutex<Vec<String>>>,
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

    pub fn prompts(&self) -> Vec<String> {
        self.prompts.lock().map(|prompts| prompts.clone()).unwrap_or_default()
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
        if let Some(file) = &self.touch {
            std::fs::write(ctx.workdir.join(file), "touched\n").map_err(|err| RunnerError::Failed(err.to_string()))?;
        }
        for line in &self.lines {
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

pub fn from_env() -> Result<Box<dyn Runner>, RunnerError> {
    let name = std::env::var("RALPH_RUNNER").unwrap_or_else(|_| "claude".into());
    match name.as_str() {
        "mock" => {
            let lines = std::env::var("RALPH_MOCK_LINES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(3usize);
            let delay = std::env::var("RALPH_MOCK_DELAY_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0u64);
            let runner = MockRunner::with_lines((1..=lines).map(|n| format!("mock output {n}"))).delay(Duration::from_millis(delay));
            Ok(Box::new(runner))
        }
        other => Err(RunnerError::Failed(format!(
            "runner {other:?} is not supported yet (set RALPH_RUNNER=mock)"
        ))),
    }
}
