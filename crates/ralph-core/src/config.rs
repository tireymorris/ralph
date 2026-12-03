use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::compare::Rule;
use crate::error::{Error, Result};
use crate::runner::OutputFormat;
use crate::testing::TestRunner;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoConfig {
    #[serde(default)]
    pub commands: BTreeMap<String, String>,
    #[serde(default)]
    pub context: ContextConfig,
    #[serde(default)]
    pub publish: PublishConfig,
    #[serde(default)]
    pub runner: Option<String>,
    #[serde(default)]
    pub runners: BTreeMap<String, RunnerConfig>,
    #[serde(default)]
    pub env: Option<EnvConfig>,
    #[serde(default)]
    pub normalise: Vec<Rule>,
    #[serde(default)]
    pub tests: Vec<TestRunner>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnvConfig {
    pub prepare: Option<String>,
    pub up: String,
    pub ready: Option<String>,
    pub seed: Option<String>,
    pub down: Option<String>,
    pub cleanup: Option<String>,
    pub url: Option<String>,
    #[serde(default = "default_ready_timeout")]
    pub ready_timeout_secs: u64,
}

fn default_ready_timeout() -> u64 {
    120
}

impl EnvConfig {
    pub fn describe(&self) -> Vec<String> {
        let optional = [
            ("Ready when", &self.ready),
            ("Sample data", &self.seed),
            ("Stop", &self.down),
            ("Clean up a worktree", &self.cleanup),
            ("Address", &self.url),
        ];
        let mut lines: Vec<String> = self
            .prepare
            .iter()
            .map(|prepare| format!("Prepare a worktree: {prepare}"))
            .collect();
        lines.push(format!("Start: {}", self.up));
        lines.extend(
            optional
                .into_iter()
                .filter_map(|(name, value)| value.as_ref().map(|value| format!("{name}: {value}"))),
        );
        lines.push(format!("Wait up to: {} seconds", self.ready_timeout_secs));
        lines
    }
}

const DEFAULT_PUBLISH_COMMAND: [&str; 12] = [
    "gh",
    "pr",
    "create",
    "--draft",
    "--title",
    "{title}",
    "--body-file",
    "{body_file}",
    "--head",
    "{branch}",
    "--base",
    "{base}",
];

fn default_remote() -> String {
    "origin".to_owned()
}

fn default_publish_command() -> Vec<String> {
    DEFAULT_PUBLISH_COMMAND.map(str::to_owned).to_vec()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishConfig {
    #[serde(default = "default_remote")]
    pub remote: String,
    #[serde(default = "default_publish_command")]
    pub command: Vec<String>,
    #[serde(default)]
    pub demo_upload: Option<Vec<String>>,
    #[serde(default)]
    pub watch: Option<String>,
}

impl Default for PublishConfig {
    fn default() -> Self {
        Self {
            remote: default_remote(),
            command: default_publish_command(),
            demo_upload: None,
            watch: None,
        }
    }
}

impl PublishConfig {
    pub fn problem(&self) -> Option<&'static str> {
        if self.command.is_empty() {
            return Some("[publish]: `command` is empty");
        }
        let uploads = |upload: &Vec<String>| upload.iter().any(|arg| arg.contains("{file}"));
        if self.demo_upload.as_ref().is_some_and(|upload| !uploads(upload)) {
            return Some("[publish]: `demo_upload` must include {file}, where the path of the file to upload goes");
        }
        if self.watch.as_ref().is_some_and(|watch| !watch.contains("{branch}")) {
            return Some("[publish]: `watch` must include {branch}, where the branch whose pull request to wait for goes");
        }
        None
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunnerConfig {
    pub command: Vec<String>,
    #[serde(default)]
    pub format: OutputFormat,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextConfig {
    #[serde(default)]
    pub files: Vec<String>,
}

pub fn config_dir(repo: &Path) -> PathBuf {
    repo.join(".ralph")
}

pub fn config_path(repo: &Path) -> PathBuf {
    config_dir(repo).join("config.toml")
}

impl RepoConfig {
    pub fn load(repo: &Path) -> Result<Self> {
        let path = config_path(repo);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(Error::io(&path)(err)),
        };
        toml::from_str(&text).map_err(|err| Error::Config {
            path,
            message: err.message().to_owned(),
        })
    }
}
