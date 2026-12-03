use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::event::{Event, Record};

pub const START: &str = "start";
pub const BETWEEN: &str = "between steps";
const TOOL_PREFIX: &str = "tool: ";
const SLOWEST: usize = 8;
const TOOLS_SHOWN: usize = 4;
const HEADLINE_FLOOR_MS: u64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    Agent,
    Check,
    Environment,
    Flow,
    Video,
    Publish,
    Wait,
}

impl Work {
    const SHOWN: [Work; 6] = [Work::Agent, Work::Check, Work::Environment, Work::Flow, Work::Video, Work::Publish];

    pub fn label(self) -> &'static str {
        match self {
            Work::Agent => "agent",
            Work::Check => "check",
            Work::Environment => "environment",
            Work::Flow => "flow",
            Work::Video => "video",
            Work::Publish => "publish",
            Work::Wait => "wait",
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Work::Agent => "Agents",
            Work::Check => "Checks",
            Work::Environment => "Environment",
            Work::Flow => "Flows",
            Work::Video => "Video",
            Work::Publish => "Publish",
            Work::Wait => "Waiting",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub turns: u64,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub cached_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cost_usd: f64,
    #[serde(default)]
    pub api_ms: u64,
}

impl Usage {
    fn add(&mut self, other: &Usage) {
        self.turns += other.turns;
        self.input_tokens += other.input_tokens;
        self.cached_tokens += other.cached_tokens;
        self.output_tokens += other.output_tokens;
        self.cost_usd += other.cost_usd;
        self.api_ms += other.api_ms;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub work: Work,
    pub name: String,
    pub phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slice: Option<u32>,
    pub start_ms: u64,
    pub took_ms: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

impl Span {
    fn end_ms(&self) -> u64 {
        self.start_ms + self.took_ms
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepTime {
    pub phase: String,
    pub slice: Option<u32>,
    pub runs: u32,
    pub wall_ms: u64,
    pub spent: BTreeMap<Work, u64>,
}

impl StepTime {
    pub fn waiting_ms(&self) -> u64 {
        self.spent.get(&Work::Wait).copied().unwrap_or(0)
    }

    pub fn working_ms(&self) -> u64 {
        self.wall_ms.saturating_sub(self.waiting_ms())
    }

    pub fn other_ms(&self) -> u64 {
        self.wall_ms.saturating_sub(self.spent.values().sum())
    }

    fn label(&self) -> String {
        let name = match self.slice {
            Some(slice) => format!("slice {slice} {}", self.phase),
            None => self.phase.clone(),
        };
        if self.runs > 1 && self.phase != BETWEEN {
            format!("{name} x{}", self.runs)
        } else {
            name
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ToolTime {
    pub calls: u32,
    pub ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AgentTime {
    pub name: String,
    pub runs: u32,
    pub took_ms: u64,
    pub usage: Usage,
    pub tools: BTreeMap<String, ToolTime>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub working_ms: u64,
    pub waiting_ms: u64,
    pub steps: Vec<StepTime>,
    pub agents: Vec<AgentTime>,
    pub slowest: Vec<Span>,
}

pub fn report(records: &[Record], spans: &[Span]) -> Report {
    let last = records
        .last()
        .map(|record| record.at_ms)
        .into_iter()
        .chain(spans.iter().map(Span::end_ms))
        .max()
        .unwrap_or(0);
    let mut steps: Vec<StepTime> = Vec::new();
    let mut open: Option<(String, Option<u32>, u64)> = None;
    let mut slice = None;
    for record in records {
        let next = match &record.event {
            Event::RunStarted => Some(Some((START.to_owned(), None))),
            Event::PhaseStarted { phase, .. } => Some(Some((phase.clone(), slice))),
            Event::PhaseCompleted { .. } => Some(Some((BETWEEN.to_owned(), None))),
            Event::RunCompleted | Event::RunFailed { .. } | Event::RunCancelled => Some(None),
            Event::SliceStarted { index, .. } => {
                slice = Some(*index);
                None
            }
            Event::SliceCompleted { .. } => {
                slice = None;
                None
            }
            _ => None,
        };
        let Some(next) = next else { continue };
        if let Some((phase, slice, since)) = open.take() {
            let step = step(&mut steps, &phase, slice);
            step.runs += 1;
            step.wall_ms += record.at_ms.saturating_sub(since);
        }
        open = next.map(|(phase, slice)| (phase, slice, record.at_ms));
    }
    if let Some((phase, slice, since)) = open {
        let step = step(&mut steps, &phase, slice);
        step.runs += 1;
        step.wall_ms += last.saturating_sub(since);
    }
    for span in spans {
        *step(&mut steps, &span.phase, span.slice).spent.entry(span.work).or_default() += span.took_ms;
    }
    steps.retain(|step| step.wall_ms > 0 || !step.spent.is_empty());

    let mut agents: Vec<AgentTime> = Vec::new();
    for span in spans.iter().filter(|span| span.work == Work::Agent) {
        let agent = agent(&mut agents, &span.name);
        agent.runs += 1;
        agent.took_ms += span.took_ms;
        if let Some(usage) = &span.usage {
            agent.usage.add(usage);
        }
    }
    for (index, record) in records.iter().enumerate() {
        let Event::Output { text } = &record.event else { continue };
        let Some(tool) = text.strip_prefix(TOOL_PREFIX).and_then(|said| said.split_whitespace().next()) else {
            continue;
        };
        let during = |span: &&Span| span.work == Work::Agent && span.start_ms <= record.at_ms && record.at_ms <= span.end_ms();
        let Some(span) = spans.iter().find(during) else { continue };
        let until = records.get(index + 1).map_or(span.end_ms(), |next| next.at_ms.min(span.end_ms()));
        let tally = agent(&mut agents, &span.name).tools.entry(tool.to_owned()).or_default();
        tally.calls += 1;
        tally.ms += until.saturating_sub(record.at_ms);
    }

    let mut slowest: Vec<Span> = spans.iter().filter(|span| span.work != Work::Wait).cloned().collect();
    slowest.sort_by_key(|span| std::cmp::Reverse(span.took_ms));
    slowest.truncate(SLOWEST);

    let wall: u64 = steps.iter().map(|step| step.wall_ms).sum();
    let waiting_ms = spans.iter().filter(|span| span.work == Work::Wait).map(|span| span.took_ms).sum();
    Report {
        working_ms: wall.saturating_sub(waiting_ms),
        waiting_ms,
        steps,
        agents,
        slowest,
    }
}

fn step<'a>(steps: &'a mut Vec<StepTime>, phase: &str, slice: Option<u32>) -> &'a mut StepTime {
    let found = steps.iter().position(|step| step.phase == phase && step.slice == slice);
    let index = found.unwrap_or_else(|| {
        steps.push(StepTime {
            phase: phase.to_owned(),
            slice,
            runs: 0,
            wall_ms: 0,
            spent: BTreeMap::new(),
        });
        steps.len() - 1
    });
    &mut steps[index]
}

fn agent<'a>(agents: &'a mut Vec<AgentTime>, name: &str) -> &'a mut AgentTime {
    let found = agents.iter().position(|agent| agent.name == name);
    let index = found.unwrap_or_else(|| {
        agents.push(AgentTime {
            name: name.to_owned(),
            runs: 0,
            took_ms: 0,
            usage: Usage::default(),
            tools: BTreeMap::new(),
        });
        agents.len() - 1
    });
    &mut agents[index]
}

impl Report {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn total(&self) -> String {
        if self.waiting_ms == 0 {
            format!("{} of work", clock(self.working_ms))
        } else {
            format!("{} of work and {} waiting for you", clock(self.working_ms), clock(self.waiting_ms))
        }
    }

    pub fn headline(&self) -> String {
        let mut phases: Vec<(&str, u64)> = Vec::new();
        for step in &self.steps {
            match phases.iter_mut().find(|(phase, _)| *phase == step.phase) {
                Some((_, ms)) => *ms += step.working_ms(),
                None => phases.push((&step.phase, step.working_ms())),
            }
        }
        let listed: Vec<String> = phases
            .iter()
            .filter(|(_, ms)| *ms >= HEADLINE_FLOOR_MS)
            .map(|(phase, ms)| format!("{phase} {}", clock(*ms)))
            .collect();
        if listed.is_empty() {
            format!("took {}", self.total())
        } else {
            format!("took {}: {}", self.total(), listed.join(", "))
        }
    }

    pub fn render(&self) -> String {
        let shown: Vec<Work> = Work::SHOWN
            .into_iter()
            .filter(|work| self.steps.iter().any(|step| step.spent.contains_key(work)))
            .collect();
        let cell = |ms: u64| if ms == 0 { "-".to_owned() } else { clock(ms) };
        let mut heading = vec!["Step".to_owned(), "Time".to_owned()];
        heading.extend(shown.iter().map(|work| work.heading().to_owned()));
        heading.extend(["Other".to_owned(), Work::Wait.heading().to_owned()]);
        let mut rows = vec![heading];
        for step in &self.steps {
            let mut row = vec![step.label(), clock(step.working_ms())];
            row.extend(shown.iter().map(|work| cell(step.spent.get(work).copied().unwrap_or(0))));
            row.extend([cell(step.other_ms()), cell(step.waiting_ms())]);
            rows.push(row);
        }
        let mut total = vec!["total".to_owned(), clock(self.working_ms)];
        total.extend(
            shown
                .iter()
                .map(|work| cell(self.steps.iter().filter_map(|step| step.spent.get(work)).sum())),
        );
        total.extend([cell(self.steps.iter().map(StepTime::other_ms).sum()), cell(self.waiting_ms)]);
        rows.push(total);
        let mut parts = vec![self.total(), table(&rows, &[0])];

        if !self.agents.is_empty() {
            let metered = self.agents.iter().any(|agent| agent.usage != Usage::default());
            let mut heading = vec!["Agent".to_owned(), "Runs".to_owned(), "Time".to_owned()];
            if metered {
                heading.extend(["Turns", "Cost", "In", "Cached", "Out"].map(str::to_owned));
            }
            heading.push("Longest waits after a tool call".to_owned());
            let mut rows = vec![heading];
            for agent in &self.agents {
                let mut row = vec![agent.name.clone(), agent.runs.to_string(), clock(agent.took_ms)];
                if metered {
                    let usage = &agent.usage;
                    row.extend([
                        usage.turns.to_string(),
                        format!("${:.2}", usage.cost_usd),
                        count(usage.input_tokens),
                        count(usage.cached_tokens),
                        count(usage.output_tokens),
                    ]);
                }
                let mut tools: Vec<(&String, &ToolTime)> = agent.tools.iter().collect();
                tools.sort_by_key(|(_, tool)| std::cmp::Reverse(tool.ms));
                let tools: Vec<String> = tools
                    .iter()
                    .take(TOOLS_SHOWN)
                    .map(|(name, tool)| format!("{name} x{} {}", tool.calls, clock(tool.ms)))
                    .collect();
                row.push(tools.join(", "));
                rows.push(row);
            }
            let last = rows[0].len() - 1;
            parts.push(table(&rows, &[0, last]));
        }

        if !self.slowest.is_empty() {
            let mut rows = vec![["Slowest", "Work", "Step", "What"].map(str::to_owned).to_vec()];
            for span in &self.slowest {
                let place = match span.slice {
                    Some(slice) => format!("slice {slice} {}", span.phase),
                    None => span.phase.clone(),
                };
                let what = if span.ok {
                    span.name.clone()
                } else {
                    format!("{} (did not succeed)", span.name)
                };
                rows.push(vec![clock(span.took_ms), span.work.label().to_owned(), place, what]);
            }
            parts.push(table(&rows, &[1, 2, 3]));
        }
        parts.join("\n\n")
    }
}

fn table(rows: &[Vec<String>], left: &[usize]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |column: usize| {
        rows.iter()
            .filter_map(|row| row.get(column))
            .map(|cell| cell.chars().count())
            .max()
            .unwrap_or(0)
    };
    let widths: Vec<usize> = (0..columns).map(width).collect();
    let lines: Vec<String> = rows
        .iter()
        .map(|row| {
            let cells: Vec<String> = row
                .iter()
                .zip(&widths)
                .enumerate()
                .map(|(column, (cell, width))| {
                    if left.contains(&column) {
                        format!("{cell:<width$}")
                    } else {
                        format!("{cell:>width$}")
                    }
                })
                .collect();
            cells.join("  ").trim_end().to_owned()
        })
        .collect();
    lines.join("\n")
}

pub fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0 if ms == 0 => "0s".to_owned(),
        0..10 => format!("{}.{}s", seconds, ms % 1000 / 100),
        10..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60),
    }
}

fn count(tokens: u64) -> String {
    match tokens {
        0..1000 => tokens.to_string(),
        1000..1_000_000 => format!("{:.1}k", tokens as f64 / 1000.0),
        _ => format!("{:.2}M", tokens as f64 / 1_000_000.0),
    }
}
