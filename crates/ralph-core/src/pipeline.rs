use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::event::Expect;
use crate::fragments::Fragments;
use crate::profile::Profile;

const DEFAULT_CHECKS: [&str; 3] = ["format", "lint", "test"];
const DEFAULT_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawPhase {
    pub name: String,
    pub kind: String,
    pub prompt: Option<String>,
    pub produces: Option<String>,
    pub approve: Option<bool>,
    pub commands: Option<Vec<String>>,
    pub skip_missing: Option<bool>,
    pub expect: Option<String>,
    pub fix: Option<String>,
    pub attempts: Option<u32>,
    pub when_changed: Option<bool>,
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
    Agent {
        prompt: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        produces: Option<String>,
        approve: bool,
    },
    Ask {
        prompt: String,
    },
    Gate(Gate),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Gate {
    pub commands: Vec<String>,
    pub skip_missing: bool,
    pub expect: Expect,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    pub attempts: u32,
    pub when_changed: bool,
}

impl PhaseKind {
    pub fn label(&self) -> &'static str {
        match self {
            PhaseKind::Agent { .. } => "agent",
            PhaseKind::Ask { .. } => "ask",
            PhaseKind::Gate(_) => "gate",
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
        let is_name = |name: &str| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let mut names = BTreeSet::new();
        let mut artifacts = BTreeSet::new();
        let mut phases = Vec::with_capacity(raw.len());
        for phase in raw {
            let name = &phase.name;
            if !is_name(name) {
                return Err(invalid(format!(
                    "phase name {name:?} must use only letters, digits, dashes and underscores"
                )));
            }
            if !names.insert(name.as_str()) {
                return Err(invalid(format!("phase {name:?} is defined more than once")));
            }
            let fragment = |kind: &str| {
                let prompt = phase
                    .prompt
                    .clone()
                    .ok_or_else(|| invalid(format!("phase {name:?}: {kind} phase needs `prompt`, the name of a fragment")))?;
                if fragments.contains(&prompt) {
                    Ok(prompt)
                } else {
                    Err(invalid(format!("phase {name:?}: there is no fragment named {prompt:?}")))
                }
            };
            let kind = match phase.kind.as_str() {
                "agent" => {
                    let approve = phase.approve.unwrap_or(false);
                    if approve && phase.produces.is_none() {
                        return Err(invalid(format!(
                            "phase {name:?}: `approve` needs `produces`, the name of what the agent writes for review"
                        )));
                    }
                    if let Some(artifact) = &phase.produces {
                        if !is_name(artifact) {
                            return Err(invalid(format!(
                                "phase {name:?}: `produces` {artifact:?} must use only letters, digits, dashes and underscores"
                            )));
                        }
                        if !artifacts.insert(artifact.clone()) {
                            return Err(invalid(format!(
                                "phase {name:?}: {artifact:?} is already produced by an earlier phase"
                            )));
                        }
                    }
                    PhaseKind::Agent {
                        prompt: fragment("an agent")?,
                        produces: phase.produces.clone(),
                        approve,
                    }
                }
                "ask" => {
                    if !artifacts.insert(name.clone()) {
                        return Err(invalid(format!("phase {name:?}: {name:?} is already produced by an earlier phase")));
                    }
                    PhaseKind::Ask {
                        prompt: fragment("an ask")?,
                    }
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
                    let expect = match phase.expect.as_deref() {
                        None | Some("pass") => Expect::Pass,
                        Some("fail") => Expect::Fail,
                        Some(other) => {
                            return Err(invalid(format!(
                                "phase {name:?}: `expect` is {other:?} but must be \"pass\" or \"fail\""
                            )));
                        }
                    };
                    if let Some(fix) = phase.fix.as_ref().filter(|fix| !fragments.contains(fix)) {
                        return Err(invalid(format!("phase {name:?}: there is no fragment named {fix:?}")));
                    }
                    if phase.attempts.is_some() && phase.fix.is_none() {
                        return Err(invalid(format!(
                            "phase {name:?}: `attempts` needs `fix`, the fragment that sends a failure back to the agent"
                        )));
                    }
                    PhaseKind::Gate(Gate {
                        commands,
                        skip_missing,
                        expect,
                        attempts: phase.fix.as_ref().map_or(0, |_| phase.attempts.unwrap_or(DEFAULT_ATTEMPTS)),
                        fix: phase.fix.clone(),
                        when_changed: phase.when_changed.unwrap_or(false),
                    })
                }
                other => {
                    return Err(invalid(format!(
                        "phase {name:?}: unknown kind {other:?} (use \"agent\", \"ask\" or \"gate\")"
                    )));
                }
            };
            phases.push(Phase { name: name.clone(), kind });
        }
        Ok(Self { phases })
    }

    fn default_pipeline() -> Self {
        let phase = |name: &str, kind| Phase {
            name: name.to_owned(),
            kind,
        };
        Self {
            phases: vec![
                phase("clarify", PhaseKind::Ask { prompt: "clarify".into() }),
                phase(
                    "plan",
                    PhaseKind::Agent {
                        prompt: "plan".into(),
                        produces: Some("plan".into()),
                        approve: true,
                    },
                ),
                phase(
                    "tests",
                    PhaseKind::Agent {
                        prompt: "write-tests".into(),
                        produces: None,
                        approve: false,
                    },
                ),
                phase(
                    "red",
                    PhaseKind::Gate(Gate {
                        commands: vec!["test".into()],
                        skip_missing: true,
                        expect: Expect::Fail,
                        fix: Some("tests-must-fail".into()),
                        attempts: DEFAULT_ATTEMPTS,
                        when_changed: true,
                    }),
                ),
                phase(
                    "implement",
                    PhaseKind::Agent {
                        prompt: "implement".into(),
                        produces: None,
                        approve: false,
                    },
                ),
                phase(
                    "checks",
                    PhaseKind::Gate(Gate {
                        commands: DEFAULT_CHECKS.map(str::to_owned).to_vec(),
                        skip_missing: true,
                        expect: Expect::Pass,
                        fix: Some("fix".into()),
                        attempts: DEFAULT_ATTEMPTS,
                        when_changed: false,
                    }),
                ),
            ],
        }
    }

    pub fn describe(&self) -> Vec<String> {
        self.phases
            .iter()
            .map(|phase| {
                let detail = match &phase.kind {
                    PhaseKind::Agent { prompt, produces, approve } => {
                        let writes = produces
                            .as_ref()
                            .map(|artifact| format!(", writes the {artifact}"))
                            .unwrap_or_default();
                        let waits = if *approve { ", waits for approval" } else { "" };
                        format!("agent, prompt fragment {prompt}{writes}{waits}")
                    }
                    PhaseKind::Ask { prompt } => format!("ask, prompt fragment {prompt}, waits for answers"),
                    PhaseKind::Gate(gate) => {
                        let expects = if gate.expect == Expect::Fail { ", which must fail" } else { "" };
                        let fixes = if gate.fix.is_some() {
                            format!(", sends a wrong result back to the agent up to {} times", gate.attempts)
                        } else {
                            String::new()
                        };
                        let skips = if gate.when_changed {
                            ", skipped when the phase before changed nothing"
                        } else {
                            ""
                        };
                        format!("gate, runs {}{expects}{fixes}{skips}", gate.commands.join(", "))
                    }
                };
                format!("{}: {detail}", phase.name)
            })
            .collect()
    }
}
