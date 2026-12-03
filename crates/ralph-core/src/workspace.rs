use std::path::PathBuf;

use crate::compare::{Normaliser, Rule};
use crate::config::{self, EnvConfig, PublishConfig, RepoConfig};
use crate::error::Error;
use crate::error::Result;
use crate::fragments::Fragments;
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
    pub publish: PublishConfig,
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
        let invalid = |message: String| Error::Config {
            path: config::config_path(&self.repo),
            message,
        };
        if let Some(problem) = config.publish.problem() {
            return Err(invalid(problem.to_owned()));
        }
        Normaliser::new(&config.normalise).map_err(invalid)?;
        Ok(Setup {
            profile,
            fragments,
            publish: config.publish,
            environment: config.env,
            normalise: config.normalise,
        })
    }
}
