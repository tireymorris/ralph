use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::event::Expect;
use crate::fragments::Fragments;
use crate::profile::Profile;

const DEFAULT_CHECKS: [&str; 3] = ["format", "lint", "test"];
const DEFAULT_ATTEMPTS: u32 = 3;
const DESIGN_PARTS: [&str; 7] = [
    "## Outcome",
    "## Architecture",
    "## Program design",
    "## Alternatives",
    "## Risks",
    "## Test strategy",
    "User interface:",
];
const DEFAULT_ROUNDS: u32 = 2;
const DEFAULT_REMOTE: &str = "origin";
pub const PULL_REQUEST: &str = "pull-request";
pub const SLICES: &str = "slices";
pub const PROTOTYPE: &str = "prototype";
pub const DESIGN: &str = "design";
const PER_SLICE: [&str; 6] = ["tests", "red", "implement", "checks", "review", "recheck"];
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

fn default_publish_command() -> Vec<String> {
    DEFAULT_PUBLISH_COMMAND.map(str::to_owned).to_vec()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawPhase {
    pub name: String,
    pub kind: String,
    pub prompt: Option<String>,
    pub produces: Option<String>,
    pub requires: Option<Vec<String>>,
    pub approve: Option<bool>,
    pub commands: Option<Vec<String>>,
    pub skip_missing: Option<bool>,
    pub expect: Option<String>,
    pub fix: Option<String>,
    pub attempts: Option<u32>,
    pub when_changed: Option<bool>,
    pub rounds: Option<u32>,
    pub triage: Option<String>,
    pub demo_upload: Option<Vec<String>>,
    pub remote: Option<String>,
    pub command: Option<Vec<String>>,
    pub per_slice: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Phase {
    pub name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub per_slice: bool,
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
        #[serde(skip_serializing_if = "Vec::is_empty")]
        requires: Vec<String>,
        approve: bool,
    },
    Ask {
        prompt: String,
    },
    Slices {
        prompt: String,
        approve: bool,
    },
    Prototype {
        prompt: String,
        approve: bool,
    },
    Gate(Gate),
    Review {
        prompt: String,
        fix: String,
        rounds: u32,
    },
    Verify(Verify),
    Demo,
    Publish(Publish),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Verify {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    pub attempts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triage: Option<String>,
    pub approve: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Publish {
    pub prompt: String,
    pub approve: bool,
    pub remote: String,
    pub command: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub demo_upload: Option<Vec<String>>,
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
            PhaseKind::Slices { .. } => "slices",
            PhaseKind::Prototype { .. } => "prototype",
            PhaseKind::Gate(_) => "gate",
            PhaseKind::Review { .. } => "review",
            PhaseKind::Verify(_) => "verify",
            PhaseKind::Demo => "demo",
            PhaseKind::Publish(_) => "publish",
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
                    let requires = phase.requires.clone().unwrap_or_default();
                    if !requires.is_empty() && phase.produces.is_none() {
                        return Err(invalid(format!(
                            "phase {name:?}: `requires` needs `produces`, the name of what the agent writes"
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
                        requires,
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
                "prototype" => {
                    if !artifacts.insert(PROTOTYPE.to_owned()) {
                        return Err(invalid(format!("phase {name:?}: only one phase can build the prototype")));
                    }
                    PhaseKind::Prototype {
                        prompt: fragment("a prototype")?,
                        approve: phase.approve.unwrap_or(true),
                    }
                }
                "slices" => {
                    if !artifacts.insert(SLICES.to_owned()) {
                        return Err(invalid(format!("phase {name:?}: only one phase can plan the slices")));
                    }
                    PhaseKind::Slices {
                        prompt: fragment("a slices")?,
                        approve: phase.approve.unwrap_or(true),
                    }
                }
                "review" => {
                    let prompt = fragment("a review")?;
                    let fix = phase.fix.clone().ok_or_else(|| {
                        invalid(format!(
                            "phase {name:?}: a review phase needs `fix`, the fragment that sends the findings back to the agent"
                        ))
                    })?;
                    if !fragments.contains(&fix) {
                        return Err(invalid(format!("phase {name:?}: there is no fragment named {fix:?}")));
                    }
                    if !artifacts.insert(name.clone()) {
                        return Err(invalid(format!("phase {name:?}: {name:?} is already produced by an earlier phase")));
                    }
                    PhaseKind::Review {
                        prompt,
                        fix,
                        rounds: phase.rounds.unwrap_or(DEFAULT_ROUNDS),
                    }
                }
                "verify" => {
                    let named = [&phase.fix, &phase.triage];
                    if let Some(missing) = named.into_iter().flatten().find(|fragment| !fragments.contains(fragment)) {
                        return Err(invalid(format!("phase {name:?}: there is no fragment named {missing:?}")));
                    }
                    if phase.attempts.is_some() && phase.fix.is_none() {
                        return Err(invalid(format!(
                            "phase {name:?}: `attempts` needs `fix`, the fragment that sends a failure back to the agent"
                        )));
                    }
                    PhaseKind::Verify(Verify {
                        attempts: phase.fix.as_ref().map_or(0, |_| phase.attempts.unwrap_or(DEFAULT_ATTEMPTS)),
                        fix: phase.fix.clone(),
                        triage: phase.triage.clone(),
                        approve: phase.approve.unwrap_or(true),
                    })
                }
                "demo" => PhaseKind::Demo,
                "publish" => {
                    let prompt = fragment("a publish")?;
                    if phase.command.as_ref().is_some_and(Vec::is_empty) {
                        return Err(invalid(format!("phase {name:?}: `command` is empty")));
                    }
                    if phase
                        .demo_upload
                        .as_ref()
                        .is_some_and(|upload| !upload.iter().any(|arg| arg.contains("{file}")))
                    {
                        return Err(invalid(format!(
                            "phase {name:?}: `demo_upload` must include {{file}}, where the path of the file to upload goes"
                        )));
                    }
                    if !artifacts.insert(PULL_REQUEST.to_owned()) {
                        return Err(invalid(format!("phase {name:?}: only one phase can publish")));
                    }
                    PhaseKind::Publish(Publish {
                        prompt,
                        approve: phase.approve.unwrap_or(true),
                        remote: phase.remote.clone().unwrap_or_else(|| DEFAULT_REMOTE.to_owned()),
                        command: phase.command.clone().unwrap_or_else(default_publish_command),
                        demo_upload: phase.demo_upload.clone(),
                    })
                }
                other => {
                    return Err(invalid(format!(
                        "phase {name:?}: unknown kind {other:?} (use \"agent\", \"ask\", \"prototype\", \"slices\", \"gate\", \"review\", \"verify\", \"demo\" or \"publish\")"
                    )));
                }
            };
            let per_slice = phase.per_slice.unwrap_or(false);
            if per_slice {
                if !matches!(
                    kind,
                    PhaseKind::Agent { produces: None, .. } | PhaseKind::Gate(_) | PhaseKind::Review { .. }
                ) {
                    return Err(invalid(format!(
                        "phase {name:?}: this phase cannot run once per slice; only agent phases that produce nothing, gates and reviews can"
                    )));
                }
                if !artifacts.contains(SLICES) {
                    return Err(invalid(format!("phase {name:?}: `per_slice` needs a `slices` phase before it")));
                }
                if phases.iter().any(|earlier: &Phase| earlier.per_slice) && phases.last().is_some_and(|last| !last.per_slice) {
                    return Err(invalid(format!(
                        "phase {name:?}: phases with `per_slice` must come one after another"
                    )));
                }
            }
            phases.push(Phase {
                name: name.clone(),
                per_slice,
                kind,
            });
        }
        Ok(Self { phases })
    }

    fn default_pipeline() -> Self {
        let phase = |name: &str, kind| Phase {
            name: name.to_owned(),
            per_slice: PER_SLICE.contains(&name),
            kind,
        };
        Self {
            phases: vec![
                phase("clarify", PhaseKind::Ask { prompt: "clarify".into() }),
                phase(
                    "design",
                    PhaseKind::Agent {
                        prompt: "design".into(),
                        produces: Some("design".into()),
                        requires: DESIGN_PARTS.map(str::to_owned).to_vec(),
                        approve: true,
                    },
                ),
                phase(
                    "prototype",
                    PhaseKind::Prototype {
                        prompt: "prototype".into(),
                        approve: true,
                    },
                ),
                phase(
                    "slices",
                    PhaseKind::Slices {
                        prompt: "slices".into(),
                        approve: true,
                    },
                ),
                phase(
                    "tests",
                    PhaseKind::Agent {
                        prompt: "write-tests".into(),
                        produces: None,
                        requires: Vec::new(),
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
                        requires: Vec::new(),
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
                phase(
                    "review",
                    PhaseKind::Review {
                        prompt: "review".into(),
                        fix: "address-review".into(),
                        rounds: DEFAULT_ROUNDS,
                    },
                ),
                phase(
                    "recheck",
                    PhaseKind::Gate(Gate {
                        commands: DEFAULT_CHECKS.map(str::to_owned).to_vec(),
                        skip_missing: true,
                        expect: Expect::Pass,
                        fix: Some("fix".into()),
                        attempts: DEFAULT_ATTEMPTS,
                        when_changed: true,
                    }),
                ),
                phase(
                    "verify",
                    PhaseKind::Verify(Verify {
                        fix: Some("fix-flow".into()),
                        attempts: DEFAULT_ATTEMPTS,
                        triage: Some("triage".into()),
                        approve: true,
                    }),
                ),
                phase("demo", PhaseKind::Demo),
                phase(
                    "publish",
                    PhaseKind::Publish(Publish {
                        prompt: "pr-description".into(),
                        approve: true,
                        remote: DEFAULT_REMOTE.into(),
                        command: default_publish_command(),
                        demo_upload: None,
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
                    PhaseKind::Agent {
                        prompt, produces, approve, ..
                    } => {
                        let writes = produces
                            .as_ref()
                            .map(|artifact| format!(", writes the {artifact}"))
                            .unwrap_or_default();
                        let waits = if *approve { ", waits for approval" } else { "" };
                        format!("agent, prompt fragment {prompt}{writes}{waits}")
                    }
                    PhaseKind::Ask { prompt } => format!("ask, prompt fragment {prompt}, waits for answers"),
                    PhaseKind::Prototype { prompt, approve } => {
                        let waits = if *approve { ", waits for approval" } else { "" };
                        format!("prototype, prompt fragment {prompt}, only when the design has a user interface{waits}")
                    }
                    PhaseKind::Slices { prompt, approve } => {
                        let waits = if *approve { ", waits for approval" } else { "" };
                        format!("slices, prompt fragment {prompt}, splits the work into slices{waits}")
                    }
                    PhaseKind::Review { prompt, fix, rounds } => {
                        format!("review, prompt fragment {prompt}, sends findings to {fix} for up to {rounds} rounds")
                    }
                    PhaseKind::Publish(publish) => {
                        let waits = if publish.approve { "waits for approval, then " } else { "" };
                        let program = publish.command.first().map_or("", String::as_str);
                        format!(
                            "publish, prompt fragment {}, {waits}pushes to {} and runs {program}",
                            publish.prompt, publish.remote
                        )
                    }
                    PhaseKind::Demo => "demo, records the flows the run added or changed, and any marked demo = true".to_owned(),
                    PhaseKind::Verify(verify) => {
                        let fixes = if verify.fix.is_some() {
                            format!(", sends a failing step back to the agent up to {} times", verify.attempts)
                        } else {
                            String::new()
                        };
                        let waits = if verify.approve {
                            ", waits for approval of what differs from before the change"
                        } else {
                            ""
                        };
                        format!("verify, starts the environment and replays the flows in .ralph/flows against the change{fixes}{waits}")
                    }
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
                let repeats = if phase.per_slice { ", once per slice" } else { "" };
                format!("{}: {detail}{repeats}", phase.name)
            })
            .collect()
    }
}
