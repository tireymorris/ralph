use crate::event::Expect;

pub const PULL_REQUEST: &str = "pull-request";
pub const SLICES: &str = "slices";
pub const PROTOTYPE: &str = "proposal";
pub const DESIGN: &str = "plan";
pub const ATTEMPTS: u32 = 3;
pub const REVIEW_ROUNDS: u32 = 2;
const TESTS: &[&str] = &["test"];
const CHECKS: &[&str] = &["format", "lint", "test"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Proposal,
    Plan,
    Build,
    Result,
}

impl Stage {
    pub const ALL: [Stage; 4] = [Stage::Proposal, Stage::Plan, Stage::Build, Stage::Result];

    pub fn title(self) -> &'static str {
        match self {
            Stage::Proposal => "Proposal",
            Stage::Plan => "Plan",
            Stage::Build => "Build",
            Stage::Result => "Result",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Phase {
    pub name: &'static str,
    pub stage: Stage,
    pub kind: PhaseKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseKind {
    Proposal,
    Plan,
    Agent { prompt: &'static str },
    Gate(Gate),
    Review,
    Result,
    Publish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    pub commands: &'static [&'static str],
    pub expect: Expect,
    pub fix: &'static str,
    pub when_changed: bool,
}

impl PhaseKind {
    pub fn label(self) -> &'static str {
        match self {
            PhaseKind::Proposal => "proposal",
            PhaseKind::Plan => "plan",
            PhaseKind::Agent { .. } => "agent",
            PhaseKind::Gate(_) => "gate",
            PhaseKind::Review => "review",
            PhaseKind::Result => "result",
            PhaseKind::Publish => "publish",
        }
    }
}

const fn phase(name: &'static str, stage: Stage, kind: PhaseKind) -> Phase {
    Phase { name, stage, kind }
}

const fn checks(when_changed: bool) -> PhaseKind {
    PhaseKind::Gate(Gate {
        commands: CHECKS,
        expect: Expect::Pass,
        fix: "fix",
        when_changed,
    })
}

const RED: PhaseKind = PhaseKind::Gate(Gate {
    commands: TESTS,
    expect: Expect::Fail,
    fix: "tests-must-fail",
    when_changed: true,
});

pub const PHASES: [Phase; 10] = [
    phase("proposal", Stage::Proposal, PhaseKind::Proposal),
    phase("plan", Stage::Plan, PhaseKind::Plan),
    phase("tests", Stage::Build, PhaseKind::Agent { prompt: "write-tests" }),
    phase("red", Stage::Build, RED),
    phase("implement", Stage::Build, PhaseKind::Agent { prompt: "implement" }),
    phase("checks", Stage::Build, checks(false)),
    phase("review", Stage::Build, PhaseKind::Review),
    phase("recheck", Stage::Build, checks(true)),
    phase("result", Stage::Result, PhaseKind::Result),
    phase("publish", Stage::Result, PhaseKind::Publish),
];

pub fn names() -> Vec<String> {
    PHASES.iter().map(|phase| phase.name.to_owned()).collect()
}
