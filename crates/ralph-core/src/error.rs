use std::path::PathBuf;

use crate::id::RunId;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("a prompt is required")]
    EmptyPrompt,
    #[error("run {run} not found")]
    RunNotFound { run: RunId },
    #[error("run {run} has already finished; follow up on it instead")]
    RunFinished { run: RunId },
    #[error("run {run} has not finished; send it a note instead")]
    RunNotFinished { run: RunId },
    #[error("run {run} is not waiting for {what}")]
    NotWaiting { run: RunId, what: &'static str },
    #[error("the run asked {expected} questions but got {given} answers; give one answer per question, in order")]
    AnswerCount { expected: usize, given: usize },
    #[error("say what should change")]
    EmptyFeedback,
    #[error("run {run} did not respond; its worker may have stopped")]
    WorkerUnresponsive { run: RunId },
    #[error("invalid run id {value:?}: use letters, digits and dashes")]
    InvalidRunId { value: String },
    #[error("{} is not a git repository", path.display())]
    NotAGitRepo { path: PathBuf },
    #[error("{} has no commits yet; commit something before starting a run", path.display())]
    NoCommits { path: PathBuf },
    #[error("{command} failed: {message}")]
    Git { command: String, message: String },
    #[error("{}: {message}", path.display())]
    Config { path: PathBuf, message: String },
    #[error("fragment {name}: {message}")]
    Fragment { name: String, message: String },
    #[error("timed out waiting for run {run}")]
    Timeout { run: RunId },
    #[error("could not start a worker for run {run}: {reason}")]
    Spawn { run: RunId, reason: String },
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path} line {line}: {source}")]
    Corrupt {
        path: PathBuf,
        line: usize,
        source: serde_json::Error,
    },
}

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Error {
        let path = path.into();
        move |source| Error::Io { path, source }
    }
}
