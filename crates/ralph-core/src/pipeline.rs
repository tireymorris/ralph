use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::fragments::Fragments;
use crate::profile::Profile;

const DEFAULT_CHECKS: [&str; 3] = ["format", "lint", "test"];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawPhase {
    pub name: String,
    pub kind: String,
    pub prompt: Option<String>,
    pub commands: Option<Vec<String>>,
    pub skip_missing: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Phase {
    pub name: String,
    #[serde(flatten)]
    pub kind: PhaseKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PhaseKind {
    Agent { prompt: String },
    Gate { commands: Vec<String>, skip_missing: bool },
}

impl PhaseKind {
    pub fn label(&self) -> &'static str {
        match self {
            PhaseKind::Agent { .. } => "agent",
            PhaseKind::Gate { .. } => "gate",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pipeline {
    pub phases: Vec<Phase>,
}

impl Pipeline {
    pub fn resolve(raw: &[RawPhase], profile: &Profile, fragments: &Fragments, config_path: &Path) -> Result<Self> {
        let invalid = |message: String| Error::Config {
            path: config_path.to_owned(),
            message,
        };
        if raw.is_empty() {
            return Ok(Self::default_pipeline());
        }
        let mut names = BTreeSet::new();
        let mut phases = Vec::with_capacity(raw.len());
        for phase in raw {
            let name = &phase.name;
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err(invalid(format!(
                    "phase name {name:?} must use only letters, digits, dashes and underscores"
                )));
            }
            if !names.insert(name.as_str()) {
                return Err(invalid(format!("phase {name:?} is defined more than once")));
            }
            let kind = match phase.kind.as_str() {
                "agent" => {
                    let prompt = phase
                        .prompt
                        .clone()
                        .ok_or_else(|| invalid(format!("phase {name:?}: an agent phase needs `prompt`, the name of a fragment")))?;
                    if !fragments.contains(&prompt) {
                        return Err(invalid(format!("phase {name:?}: there is no fragment named {prompt:?}")));
                    }
                    PhaseKind::Agent { prompt }
                }
                "gate" => {
                    let commands = phase
                        .commands
                        .clone()
                        .filter(|c| !c.is_empty())
                        .ok_or_else(|| invalid(format!("phase {name:?}: a gate phase needs `commands`")))?;
                    let skip_missing = phase.skip_missing.unwrap_or(false);
                    if let Some(missing) = commands
                        .iter()
                        .find(|command| !skip_missing && !profile.commands.contains_key(*command))
                    {
                        return Err(invalid(format!(
                            "phase {name:?}: command {missing:?} is not defined; add it under [commands] or set skip_missing = true"
                        )));
                    }
                    PhaseKind::Gate { commands, skip_missing }
                }
                other => {
                    return Err(invalid(format!(
                        "phase {name:?}: unknown kind {other:?} (use \"agent\" or \"gate\")"
                    )));
                }
            };
            phases.push(Phase { name: name.clone(), kind });
        }
        Ok(Self { phases })
    }

    fn default_pipeline() -> Self {
        Self {
            phases: vec![
                Phase {
                    name: "implement".into(),
                    kind: PhaseKind::Agent {
                        prompt: "implement".into(),
                    },
                },
                Phase {
                    name: "checks".into(),
                    kind: PhaseKind::Gate {
                        commands: DEFAULT_CHECKS.map(str::to_owned).to_vec(),
                        skip_missing: true,
                    },
                },
            ],
        }
    }

    pub fn describe(&self) -> Vec<String> {
        self.phases
            .iter()
            .map(|phase| match &phase.kind {
                PhaseKind::Agent { prompt } => format!("{}: agent, prompt fragment {prompt}", phase.name),
                PhaseKind::Gate { commands, .. } => format!("{}: gate, runs {}", phase.name, commands.join(", ")),
            })
            .collect()
    }
}
