use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::event::Expect;
use crate::fragments::Fragments;
use crate::profile::Profile;

const DEFAULT_CHECKS: [&str; 3] = ["format", "lint", "test"];
const DEFAULT_ATTEMPTS: u32 = 3;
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawPhase {
    pub name: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub produces: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approve: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commands: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_missing: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expect: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempts: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when_changed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tour: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slices: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub demo: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub demo_upload: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_slice: Option<bool>,
}

impl RawPhase {
    pub fn helpers(&self) -> impl Iterator<Item = &String> {
        self.fix
            .iter()
            .chain(self.triage.iter())
            .chain(self.tour.iter())
            .chain(self.review.iter())
            .chain(self.slices.iter())
    }
}

impl Phase {
    pub fn to_raw(&self) -> RawPhase {
        let mut raw = RawPhase {
            name: self.name.clone(),
            kind: self.kind.label().to_owned(),
            per_slice: self.per_slice.then_some(true),
            ..RawPhase::default()
        };
        match &self.kind {
            PhaseKind::Agent {
                prompt,
                produces,
                requires,
                approve,
            } => {
                raw.prompt = Some(prompt.clone());
                raw.produces = produces.clone();
                raw.requires = (!requires.is_empty()).then(|| requires.clone());
                raw.approve = approve.then_some(true);
            }
            PhaseKind::Ask { prompt } => raw.prompt = Some(prompt.clone()),
            PhaseKind::Slices { prompt, approve } | PhaseKind::Prototype { prompt, approve } => {
                raw.prompt = Some(prompt.clone());
                raw.approve = Some(*approve);
            }
            PhaseKind::Plan(plan) => {
                raw.prompt = Some(plan.prompt.clone());
                raw.review = plan.review.clone();
                raw.slices = Some(plan.slices.clone());
                raw.approve = Some(plan.approve);
            }
            PhaseKind::Gate(gate) => {
                raw.commands = Some(gate.commands.clone());
                raw.skip_missing = gate.skip_missing.then_some(true);
                raw.expect = (gate.expect == Expect::Fail).then(|| "fail".to_owned());
                raw.attempts = gate.fix.as_ref().map(|_| gate.attempts);
                raw.fix = gate.fix.clone();
                raw.when_changed = gate.when_changed.then_some(true);
            }
            PhaseKind::Review { prompt, fix, rounds } => {
                raw.prompt = Some(prompt.clone());
                raw.fix = Some(fix.clone());
                raw.rounds = Some(*rounds);
            }
            PhaseKind::Verify(verify) => {
                raw.attempts = verify.fix.as_ref().map(|_| verify.attempts);
                raw.fix = verify.fix.clone();
                raw.triage = verify.triage.clone();
                raw.tour = verify.tour.clone();
                raw.demo = verify.demo.then_some(true);
                raw.approve = Some(verify.approve);
            }
            PhaseKind::Demo => {}
            PhaseKind::Publish(publish) => {
                raw.prompt = Some(publish.prompt.clone());
                raw.approve = Some(publish.approve);
                raw.remote = Some(publish.remote.clone());
                raw.command = Some(publish.command.clone());
                raw.demo_upload = publish.demo_upload.clone();
            }
        }
        raw
    }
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
    Plan(Plan),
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tour: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub demo: bool,
    pub approve: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    pub slices: String,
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
            PhaseKind::Plan(_) => "plan",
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
            return Ok(Self::standard());
        }
        let is_name = |name: &str| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let mut names = BTreeSet::new();
        let mut artifacts = BTreeSet::new();
        let mut phases = Vec::with_capacity(raw.len());
        for phase in raw {
            let name = &phase.name;
            if !is_name(name) {
                return Err(invalid(format!(
                    "step name {name:?} must use only letters, digits, dashes and underscores"
                )));
            }
            if !names.insert(name.as_str()) {
                return Err(invalid(format!("step {name:?} is defined more than once")));
            }
            let fragment = |kind: &str| {
                let prompt = phase
                    .prompt
                    .clone()
                    .ok_or_else(|| invalid(format!("step {name:?}: {kind} phase needs `prompt`, the name of a fragment")))?;
                if fragments.contains(&prompt) {
                    Ok(prompt)
                } else {
                    Err(invalid(format!("step {name:?}: there is no fragment named {prompt:?}")))
                }
            };
            let kind = match phase.kind.as_str() {
                "agent" => {
                    let approve = phase.approve.unwrap_or(false);
                    if approve && phase.produces.is_none() {
                        return Err(invalid(format!(
                            "step {name:?}: `approve` needs `produces`, the name of what the agent writes for review"
                        )));
                    }
                    let requires = phase.requires.clone().unwrap_or_default();
                    if !requires.is_empty() && phase.produces.is_none() {
                        return Err(invalid(format!(
                            "step {name:?}: `requires` needs `produces`, the name of what the agent writes"
                        )));
                    }
                    if let Some(artifact) = &phase.produces {
                        if !is_name(artifact) {
                            return Err(invalid(format!(
                                "step {name:?}: `produces` {artifact:?} must use only letters, digits, dashes and underscores"
                            )));
                        }
                        if !artifacts.insert(artifact.clone()) {
                            return Err(invalid(format!(
                                "step {name:?}: {artifact:?} is already produced by an earlier phase"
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
                        return Err(invalid(format!("step {name:?}: {name:?} is already produced by an earlier phase")));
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
                        .ok_or_else(|| invalid(format!("step {name:?}: a gate phase needs `commands`")))?;
                    let skip_missing = phase.skip_missing.unwrap_or(false);
                    if let Some(missing) = commands
                        .iter()
                        .find(|command| !skip_missing && !profile.commands.contains_key(*command))
                    {
                        return Err(invalid(format!(
                            "step {name:?}: command {missing:?} is not defined; add it under [commands] or set skip_missing = true"
                        )));
                    }
                    let expect = match phase.expect.as_deref() {
                        None | Some("pass") => Expect::Pass,
                        Some("fail") => Expect::Fail,
                        Some(other) => {
                            return Err(invalid(format!(
                                "step {name:?}: `expect` is {other:?} but must be \"pass\" or \"fail\""
                            )));
                        }
                    };
                    if let Some(fix) = phase.fix.as_ref().filter(|fix| !fragments.contains(fix)) {
                        return Err(invalid(format!("step {name:?}: there is no fragment named {fix:?}")));
                    }
                    if phase.attempts.is_some() && phase.fix.is_none() {
                        return Err(invalid(format!(
                            "step {name:?}: `attempts` needs `fix`, the fragment that sends a failure back to the agent"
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
                        return Err(invalid(format!("step {name:?}: only one phase can build the prototype")));
                    }
                    PhaseKind::Prototype {
                        prompt: fragment("a prototype")?,
                        approve: phase.approve.unwrap_or(true),
                    }
                }
                "slices" => {
                    if !artifacts.insert(SLICES.to_owned()) {
                        return Err(invalid(format!("step {name:?}: only one phase can plan the slices")));
                    }
                    PhaseKind::Slices {
                        prompt: fragment("a slices")?,
                        approve: phase.approve.unwrap_or(true),
                    }
                }
                "plan" => {
                    let prompt = fragment("a plan")?;
                    let slices = phase.slices.clone().unwrap_or_else(|| SLICES.to_owned());
                    let named = [Some(&slices), phase.review.as_ref()];
                    if let Some(missing) = named.into_iter().flatten().find(|fragment| !fragments.contains(fragment)) {
                        return Err(invalid(format!("step {name:?}: there is no fragment named {missing:?}")));
                    }
                    if !artifacts.insert(SLICES.to_owned()) || !artifacts.insert(DESIGN.to_owned()) {
                        return Err(invalid(format!(
                            "step {name:?}: an earlier step already writes the design or plans the slices"
                        )));
                    }
                    PhaseKind::Plan(Plan {
                        prompt,
                        review: phase.review.clone(),
                        slices,
                        approve: phase.approve.unwrap_or(true),
                    })
                }
                "review" => {
                    let prompt = fragment("a review")?;
                    let fix = phase.fix.clone().ok_or_else(|| {
                        invalid(format!(
                            "step {name:?}: a review phase needs `fix`, the fragment that sends the findings back to the agent"
                        ))
                    })?;
                    if !fragments.contains(&fix) {
                        return Err(invalid(format!("step {name:?}: there is no fragment named {fix:?}")));
                    }
                    if !artifacts.insert(name.clone()) {
                        return Err(invalid(format!("step {name:?}: {name:?} is already produced by an earlier phase")));
                    }
                    PhaseKind::Review {
                        prompt,
                        fix,
                        rounds: phase.rounds.unwrap_or(DEFAULT_ROUNDS),
                    }
                }
                "verify" => {
                    let named = [&phase.fix, &phase.triage, &phase.tour];
                    if let Some(missing) = named.into_iter().flatten().find(|fragment| !fragments.contains(fragment)) {
                        return Err(invalid(format!("step {name:?}: there is no fragment named {missing:?}")));
                    }
                    if phase.attempts.is_some() && phase.fix.is_none() {
                        return Err(invalid(format!(
                            "step {name:?}: `attempts` needs `fix`, the fragment that sends a failure back to the agent"
                        )));
                    }
                    PhaseKind::Verify(Verify {
                        attempts: phase.fix.as_ref().map_or(0, |_| phase.attempts.unwrap_or(DEFAULT_ATTEMPTS)),
                        fix: phase.fix.clone(),
                        triage: phase.triage.clone(),
                        tour: phase.tour.clone(),
                        demo: phase.demo.unwrap_or(false),
                        approve: phase.approve.unwrap_or(true),
                    })
                }
                "demo" => PhaseKind::Demo,
                "publish" => {
                    let prompt = fragment("a publish")?;
                    if phase.command.as_ref().is_some_and(Vec::is_empty) {
                        return Err(invalid(format!("step {name:?}: `command` is empty")));
                    }
                    if phase
                        .demo_upload
                        .as_ref()
                        .is_some_and(|upload| !upload.iter().any(|arg| arg.contains("{file}")))
                    {
                        return Err(invalid(format!(
                            "step {name:?}: `demo_upload` must include {{file}}, where the path of the file to upload goes"
                        )));
                    }
                    if !artifacts.insert(PULL_REQUEST.to_owned()) {
                        return Err(invalid(format!("step {name:?}: only one phase can publish")));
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
                        "step {name:?}: unknown kind {other:?} (use \"agent\", \"ask\", \"prototype\", \"plan\", \"slices\", \"gate\", \"review\", \"verify\", \"demo\" or \"publish\")"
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
                        "step {name:?}: this step cannot run once per slice; only agents that write nothing, checks and reviews can"
                    )));
                }
                if !artifacts.contains(SLICES) {
                    return Err(invalid(format!(
                        "step {name:?}: a step that repeats for each slice needs a plan or slices step before it"
                    )));
                }
                if phases.iter().any(|earlier: &Phase| earlier.per_slice) && phases.last().is_some_and(|last| !last.per_slice) {
                    return Err(invalid(format!(
                        "step {name:?}: steps that repeat for each slice must come one after another"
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

    pub fn standard() -> Self {
        let phase = |name: &str, kind| Phase {
            name: name.to_owned(),
            per_slice: PER_SLICE.contains(&name),
            kind,
        };
        Self {
            phases: vec![
                phase(
                    "proposal",
                    PhaseKind::Prototype {
                        prompt: "proposal".into(),
                        approve: true,
                    },
                ),
                phase(
                    "plan",
                    PhaseKind::Plan(Plan {
                        prompt: "plan".into(),
                        review: Some("plan-review".into()),
                        slices: SLICES.into(),
                        approve: true,
                    }),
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
                    "result",
                    PhaseKind::Verify(Verify {
                        fix: Some("fix-flow".into()),
                        attempts: DEFAULT_ATTEMPTS,
                        triage: Some("triage".into()),
                        tour: Some("tour".into()),
                        demo: true,
                        approve: true,
                    }),
                ),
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
        const APPROVAL: &str = " Waits for your approval.";
        let waits = |approve: bool| if approve { APPROVAL } else { "" };
        self.phases
            .iter()
            .map(|phase| {
                let detail = match &phase.kind {
                    PhaseKind::Agent {
                        prompt, produces, approve, ..
                    } => {
                        let does = produces
                            .as_ref()
                            .map_or_else(|| crate::fragments::title(prompt), |artifact| format!("Writes the {artifact}"));
                        format!("{does}.{}", waits(*approve))
                    }
                    PhaseKind::Ask { .. } => "Asks you about anything it can't work out, then waits for your answers.".to_owned(),
                    PhaseKind::Prototype { approve, .. } => {
                        format!(
                            "Mocks the change quickly and records it, so you can see it before any real code is written.{}",
                            waits(*approve)
                        )
                    }
                    PhaseKind::Plan(plan) => {
                        let reviewed = if plan.review.is_some() {
                            ", has it reviewed for code quality,"
                        } else {
                            ""
                        };
                        format!(
                            "Writes the plan for the code{reviewed} and splits it into small pull requests.{}",
                            waits(plan.approve)
                        )
                    }
                    PhaseKind::Slices { approve, .. } => {
                        format!("Splits the work into slices, one pull request each.{}", waits(*approve))
                    }
                    PhaseKind::Review { rounds, .. } => {
                        format!("Reviews the change and fixes what it finds, for up to {rounds} rounds.")
                    }
                    PhaseKind::Publish(publish) => {
                        let pushes = if publish.approve {
                            "Waits for your approval, then pushes"
                        } else {
                            "Pushes"
                        };
                        format!("{pushes} the branches to {} and opens draft pull requests.", publish.remote)
                    }
                    PhaseKind::Demo => "Records a demo of the flows this change added or changed.".to_owned(),
                    PhaseKind::Verify(verify) => {
                        let fixes = if verify.fix.is_some() {
                            format!(" Sends a failing step back to the agent up to {} times.", verify.attempts)
                        } else {
                            String::new()
                        };
                        let records = if verify.demo { " Records the demo." } else { "" };
                        let differs = match (verify.approve, verify.tour.is_some()) {
                            (true, true) => {
                                " Then walks you through the code changes and what changed on screen, and waits for your approval."
                            }
                            (true, false) => " Waits for your approval of anything that differs.",
                            (false, _) => "",
                        };
                        format!("Starts your app and replays every flow, with the change and without it.{fixes}{records}{differs}")
                    }
                    PhaseKind::Gate(gate) => {
                        let expects = if gate.expect == Expect::Fail {
                            ", which must fail because nothing is built yet"
                        } else {
                            ""
                        };
                        let fixes = if gate.fix.is_some() {
                            format!(" Sends a wrong result back to the agent up to {} times.", gate.attempts)
                        } else {
                            String::new()
                        };
                        let skips = if gate.when_changed {
                            " Skipped when the step before changed nothing."
                        } else {
                            ""
                        };
                        format!("Runs {}{expects}.{fixes}{skips}", gate.commands.join(", "))
                    }
                };
                let repeats = if phase.per_slice { " Repeats for each slice." } else { "" };
                format!("{}: {detail}{repeats}", phase.name)
            })
            .collect()
    }
}
