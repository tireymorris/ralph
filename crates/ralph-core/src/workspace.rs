use std::path::PathBuf;

use crate::compare::{Normaliser, Rule};
use crate::config::{self, EnvConfig, RepoConfig};
use crate::error::Error;
use crate::error::Result;
use crate::fragments::Fragments;
use crate::pipeline::Pipeline;
use crate::profile::Profile;

pub const CONFIG_DIR_ENV: &str = "RALPH_CONFIG_DIR";

#[derive(Debug, Clone)]
pub struct Workspace {
    pub repo: PathBuf,
    pub user_dir: Option<PathBuf>,
}

pub struct Setup {
    pub profile: Profile,
    pub fragments: Fragments,
    pub pipeline: Pipeline,
    pub environment: Option<EnvConfig>,
    pub normalise: Vec<Rule>,
}

impl Workspace {
    pub fn new(repo: impl Into<PathBuf>) -> Self {
        Self {
            repo: repo.into(),
            user_dir: None,
        }
    }

    pub fn from_env(repo: impl Into<PathBuf>) -> Self {
        let user_dir = std::env::var_os(CONFIG_DIR_ENV)
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config").join("ralph")));
        Self {
            repo: repo.into(),
            user_dir,
        }
    }

    pub fn setup(&self) -> Result<Setup> {
        let config = RepoConfig::load(&self.repo)?;
        let profile = Profile::from_config(&self.repo, &config)?;
        let fragments = Fragments::load(&self.repo, self.user_dir.as_deref())?;
        let pipeline = Pipeline::resolve(&config.pipeline, &profile, &fragments, &config::config_path(&self.repo))?;
        Normaliser::new(&config.normalise).map_err(|message| Error::Config {
            path: config::config_path(&self.repo),
            message,
        })?;
        Ok(Setup {
            profile,
            fragments,
            pipeline,
            environment: config.env,
            normalise: config.normalise,
        })
    }
}
