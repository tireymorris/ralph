use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Deserialize;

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
