use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::compare::Rule;
use crate::error::{Error, Result};
use crate::pipeline::RawPhase;
use crate::runner::OutputFormat;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoConfig {
    #[serde(default)]
    pub commands: BTreeMap<String, String>,
    #[serde(default)]
    pub context: ContextConfig,
    #[serde(default)]
    pub pipeline: Vec<RawPhase>,
    #[serde(default)]
    pub runner: Option<String>,
    #[serde(default)]
    pub runners: BTreeMap<String, RunnerConfig>,
    #[serde(default)]
    pub env: Option<EnvConfig>,
    #[serde(default)]
    pub normalise: Vec<Rule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnvConfig {
    pub up: String,
    pub ready: Option<String>,
    pub seed: Option<String>,
    pub down: Option<String>,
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
            ("Address", &self.url),
        ];
        let mut lines = vec![format!("Start: {}", self.up)];
        lines.extend(
            optional
                .into_iter()
                .filter_map(|(name, value)| value.as_ref().map(|value| format!("{name}: {value}"))),
        );
        lines.push(format!("Wait up to: {} seconds", self.ready_timeout_secs));
        lines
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

pub fn with_pipeline(config: &str, steps: &[RawPhase]) -> std::result::Result<String, toml::ser::Error> {
    #[derive(serde::Serialize)]
    struct Tables<'a> {
        pipeline: &'a [RawPhase],
    }
    let mut kept = Vec::new();
    let mut inside = false;
    for line in config.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            inside = trimmed == "[[pipeline]]";
        }
        if !inside {
            kept.push(line);
        }
    }
    let kept = kept.join("\n");
    let kept = kept.trim_end();
    if steps.is_empty() {
        return Ok(if kept.is_empty() { String::new() } else { format!("{kept}\n") });
    }
    let tables = toml::to_string(&Tables { pipeline: steps })?;
    let gap = if kept.is_empty() { "" } else { "\n\n" };
    Ok(format!("{kept}{gap}{}\n", tables.trim_end()))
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
