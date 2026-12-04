use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::config;
use crate::error::{Error, Result};

const DEFAULT_WAIT_SECS: u64 = 10;
const FRAMES_DIR: &str = "frames";
const SEEDED_FILE: &str = "seeded";
const SCRIPTS_DIR: &str = ".ralph/bin";
pub const TRY_DIR_VAR: &str = "RALPH_TRY_DIR";
pub const SEED_VAR: &str = "RALPH_SEED";
const ENVIRONMENT_VARS: [&str; 3] = ["RALPH_ENV", "RALPH_PORT", "RALPH_URL"];
const ACTIONS: &str = "visit, click, fill, wait_for, snapshot, run";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Flow {
    pub name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub demo: bool,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Step {
    Visit { path: String },
    Click { target: String },
    Fill { target: String, value: String },
    WaitFor { target: String, timeout_secs: u64 },
    Snapshot { name: String, selector: Option<String> },
    Run { command: String, snapshot: Option<String> },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFlow {
    #[serde(default)]
    demo: bool,
    #[serde(default)]
    step: Vec<RawStep>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    visit: Option<String>,
    click: Option<String>,
    fill: Option<String>,
    value: Option<String>,
    wait_for: Option<String>,
    timeout_secs: Option<u64>,
    snapshot: Option<String>,
    selector: Option<String>,
    run: Option<String>,
}

pub trait Page {
    fn visit(&mut self, url: &str) -> std::result::Result<(), String>;
    fn click(&mut self, target: &str) -> std::result::Result<(), String>;
    fn fill(&mut self, target: &str, value: &str) -> std::result::Result<(), String>;
    fn wait_for(&mut self, target: &str, timeout: Duration) -> std::result::Result<(), String>;
    fn text(&mut self, selector: Option<&str>) -> std::result::Result<String, String>;
    fn screenshot(&mut self) -> std::result::Result<Vec<u8>, String>;
    fn film(&mut self, frames: &Path) -> std::result::Result<(), String>;
    fn cut(&mut self);
}

pub trait Browser {
    fn open(&self) -> std::result::Result<Box<dyn Page>, String>;
}

pub struct Target<'a> {
    pub url: Option<&'a str>,
    pub dir: &'a Path,
    pub vars: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepFailure {
    pub step: usize,
    pub description: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replay {
    pub flow: String,
    pub snapshots: Vec<Snapshot>,
    pub failure: Option<StepFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    pub replay: Replay,
    pub screenshots: Vec<PathBuf>,
    pub transcript: Option<PathBuf>,
    pub frames: Option<PathBuf>,
}

pub fn flows_dir(repo: &Path) -> PathBuf {
    config::config_dir(repo).join("flows")
}

pub fn load_all(repo: &Path) -> Result<Vec<Flow>> {
    let dir = flows_dir(repo);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(Error::io(&dir)(error)),
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|entry| entry.ok().map(|entry| entry.path())).collect();
    paths.retain(|path| path.extension().is_some_and(|extension| extension == "toml"));
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
            let text = fs::read_to_string(&path).map_err(Error::io(&path))?;
            parse(&name, &text).map_err(|message| Error::Config { path, message })
        })
        .collect()
}

pub fn parse(name: &str, text: &str) -> std::result::Result<Flow, String> {
    let raw: RawFlow = toml::from_str(text).map_err(|error| error.message().to_owned())?;
    if raw.step.is_empty() {
        return Err("a flow has no steps; add at least one [[step]]".into());
    }
    let demo = raw.demo;
    let steps = raw
        .step
        .into_iter()
        .enumerate()
        .map(|(index, step)| step.resolve().map_err(|message| format!("step {}: {message}", index + 1)))
        .collect::<std::result::Result<_, _>>()?;
    Ok(Flow {
        name: name.to_owned(),
        demo,
        steps,
    })
}

impl RawStep {
    fn resolve(self) -> std::result::Result<Step, String> {
        let actions = [&self.visit, &self.click, &self.fill, &self.wait_for, &self.run];
        let chosen = actions.into_iter().flatten().count() + usize::from(self.snapshot.is_some() && self.run.is_none());
        if chosen != 1 {
            return Err(format!("give exactly one of {ACTIONS}"));
        }
        let extras = |allowed: &[&str]| {
            let given = [
                ("value", self.value.is_some()),
                ("timeout_secs", self.timeout_secs.is_some()),
                ("selector", self.selector.is_some()),
            ];
            match given.into_iter().find(|(name, set)| *set && !allowed.contains(name)) {
                Some((name, _)) => Err(format!("{name} does not apply to this step")),
                None => Ok(()),
            }
        };
        if let Some(name) = self.snapshot.as_ref().filter(|name| !is_name(name)) {
            return Err(format!(
                "snapshot name {name:?} must use only letters, digits, dashes and underscores"
            ));
        }
        if let Some(path) = self.visit.clone() {
            extras(&[])?;
            return Ok(Step::Visit { path });
        }
        if let Some(target) = self.click.clone() {
            extras(&[])?;
            return Ok(Step::Click { target });
        }
        if let Some(target) = self.fill.clone() {
            extras(&["value"])?;
            let value = self.value.ok_or("fill needs a value")?;
            return Ok(Step::Fill { target, value });
        }
        if let Some(target) = self.wait_for.clone() {
            extras(&["timeout_secs"])?;
            let timeout_secs = self.timeout_secs.unwrap_or(DEFAULT_WAIT_SECS);
            return Ok(Step::WaitFor { target, timeout_secs });
        }
        if let Some(command) = self.run.clone() {
            extras(&[])?;
            return Ok(Step::Run {
                command,
                snapshot: self.snapshot,
            });
        }
        extras(&["selector"])?;
        let name = self.snapshot.ok_or_else(|| format!("give exactly one of {ACTIONS}"))?;
        Ok(Step::Snapshot {
            name,
            selector: self.selector,
        })
    }
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Flow {
    pub fn describe(&self) -> Vec<String> {
        self.steps.iter().map(Step::describe).collect()
    }

    pub fn summary(&self) -> String {
        let steps = self.steps.len();
        format!("{} ({steps} {})", self.name, if steps == 1 { "step" } else { "steps" })
    }
}

impl Step {
    fn action(&self) -> &'static str {
        match self {
            Step::Visit { .. } => "visit",
            Step::Click { .. } => "click",
            Step::Fill { .. } => "fill",
            Step::WaitFor { .. } => "wait-for",
            Step::Snapshot { .. } => "snapshot",
            Step::Run { .. } => "run",
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Step::Visit { path } => format!("visit {path}"),
            Step::Click { target } => format!("click {target:?}"),
            Step::Fill { target, value } => format!("fill {target:?} with {value:?}"),
            Step::WaitFor { target, timeout_secs } => format!("wait for {target:?} ({timeout_secs}s)"),
            Step::Snapshot { name, selector: None } => format!("snapshot {name}"),
            Step::Snapshot {
                name,
                selector: Some(selector),
            } => format!("snapshot {name} of {selector:?}"),
            Step::Run { command, snapshot: None } => format!("run {command}"),
            Step::Run {
                command,
                snapshot: Some(name),
            } => format!("run {command}, snapshot {name}"),
        }
    }
}

pub fn replay(flow: &Flow, target: &Target<'_>, browser: &dyn Browser) -> Replay {
    replay_steps(flow, target, browser, true, None).replay
}

pub fn replay_past_failures(flow: &Flow, target: &Target<'_>, browser: &dyn Browser) -> Replay {
    replay_steps(flow, target, browser, false, None).replay
}

pub fn record(flow: &Flow, target: &Target<'_>, browser: &dyn Browser, dir: &Path) -> Recording {
    replay_steps(flow, target, browser, true, Some(dir))
}

pub fn try_file(file: &Path, browser: &dyn Browser) -> (String, bool) {
    let name = file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let flow = match fs::read_to_string(file)
        .map_err(|error| error.to_string())
        .and_then(|text| parse(&name, &text))
    {
        Ok(flow) => flow,
        Err(problem) => return (format!("{}: {problem}", file.display()), false),
    };
    let dir = std::env::current_dir().unwrap_or_default();
    let folder = std::env::var_os(TRY_DIR_VAR).map_or_else(|| std::env::temp_dir().join("ralph-try"), PathBuf::from);
    let vars: Vec<(String, String)> = ENVIRONMENT_VARS
        .iter()
        .filter_map(|name| std::env::var(name).ok().map(|value| ((*name).to_owned(), value)))
        .collect();
    let url = std::env::var("RALPH_URL").ok().filter(|url| !url.is_empty());
    let target = Target {
        url: url.as_deref(),
        dir: &dir,
        vars,
    };
    if let Err(problem) = seed_again(&target, &folder) {
        return (format!("the sample data could not be loaded: {problem}"), false);
    }
    try_out(&flow, &target, browser, &folder.join(&flow.name))
}

pub fn try_out(flow: &Flow, target: &Target<'_>, browser: &dyn Browser, dir: &Path) -> (String, bool) {
    let _ = fs::remove_dir_all(dir);
    let recording = record(flow, target, browser, dir);
    let stopped = recording
        .replay
        .failure
        .as_ref()
        .map_or(flow.steps.len() + 1, |failure| failure.step);
    let mut report: Vec<String> = flow
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| match (index + 1).cmp(&stopped) {
            std::cmp::Ordering::Less => format!("passed   {}. {}", index + 1, step.describe()),
            std::cmp::Ordering::Equal => format!("FAILED   {}. {}", index + 1, step.describe()),
            std::cmp::Ordering::Greater => format!("not run  {}. {}", index + 1, step.describe()),
        })
        .collect();
    if let Some(failure) = &recording.replay.failure {
        report.push(format!("\nStep {} failed: {}", failure.step, failure.message));
    }
    for snapshot in &recording.replay.snapshots {
        report.push(format!("\nSnapshot {}:\n{}", snapshot.name, snapshot.text.trim_end()));
    }
    if let Some(last) = recording.screenshots.last() {
        report.push(format!(
            "\nThe page after each step is pictured in {}. The last picture is {}.",
            dir.display(),
            last.display()
        ));
    }
    (report.join("\n"), recording.replay.failure.is_none())
}

fn seed_again(target: &Target<'_>, folder: &Path) -> std::result::Result<(), String> {
    let Ok(seed) = std::env::var(SEED_VAR) else {
        return Ok(());
    };
    let stamp = folder.join(SEEDED_FILE);
    let seeded = fs::metadata(&stamp).and_then(|file| file.modified()).ok();
    let changed = newest(&target.dir.join(SCRIPTS_DIR));
    if seeded.is_none() || changed <= seeded {
        return fs::create_dir_all(folder)
            .and_then(|()| fs::write(&stamp, ""))
            .map_err(|error| error.to_string());
    }
    run(&seed, target)?;
    fs::write(&stamp, "").map_err(|error| error.to_string())
}

fn newest(dir: &Path) -> Option<std::time::SystemTime> {
    let entries = fs::read_dir(dir).ok()?;
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                newest(&path)
            } else {
                entry.metadata().and_then(|file| file.modified()).ok()
            }
        })
        .max()
}

fn replay_steps(flow: &Flow, target: &Target<'_>, browser: &dyn Browser, stop_at_failure: bool, record: Option<&Path>) -> Recording {
    let mut page: Option<Box<dyn Page>> = None;
    let mut snapshots = Vec::new();
    let mut screenshots = Vec::new();
    let mut last: Option<Vec<u8>> = None;
    let mut transcript = String::new();
    let mut frames = None;
    let _ = record.map(fs::create_dir_all);
    let mut failures = flow.steps.iter().enumerate().filter_map(|(index, step)| {
        let outcome = match step {
            Step::Run { command, snapshot } => {
                let ran = run(command, target);
                let printed = ran.as_ref().map_or_else(String::as_str, String::as_str).trim_end();
                transcript.push_str(&format!("$ {command}\n{printed}\n"));
                ran.map(|output| snapshot.clone().map(|name| (name, output)))
            }
            _ => {
                let opened = page.is_some();
                open(target, browser, &mut page).and_then(|page| {
                    let done = on_page(step, target, page);
                    if let (false, Some(dir)) = (opened, record) {
                        frames = page.film(&dir.join(FRAMES_DIR)).ok().map(|()| dir.join(FRAMES_DIR));
                    }
                    done
                })
            }
        };
        let pictured = !matches!(step, Step::Run { .. } | Step::Snapshot { .. });
        if let (Some(dir), Some(page), true) = (record, page.as_mut(), pictured) {
            let path = dir.join(format!("{:02}-{}.png", index + 1, step.action()));
            let picture = page.screenshot().ok().filter(|picture| last.as_ref() != Some(picture));
            if let Some(picture) = picture.filter(|picture| fs::write(&path, picture).is_ok()) {
                screenshots.push(path);
                last = Some(picture);
            }
        }
        match outcome {
            Ok(snapshot) => {
                snapshots.extend(snapshot.map(|(name, text)| Snapshot { name, text }));
                None
            }
            Err(message) => Some(StepFailure {
                step: index + 1,
                description: step.describe(),
                message,
            }),
        }
    });
    let failure = failures.next();
    if !stop_at_failure {
        // Tolerant replay still runs later steps but reports only the first failure.
        for _ in failures {}
    }
    if let (Some(page), Some(_)) = (page.as_mut(), &frames) {
        page.cut();
    }
    let transcript = record.filter(|_| !transcript.is_empty()).and_then(|dir| {
        let path = dir.join("transcript.txt");
        fs::write(&path, &transcript).ok().map(|()| path)
    });
    Recording {
        replay: Replay {
            flow: flow.name.clone(),
            snapshots,
            failure,
        },
        screenshots,
        transcript,
        frames,
    }
}

type Captured = Option<(String, String)>;

fn open<'a>(
    target: &Target<'_>,
    browser: &dyn Browser,
    page: &'a mut Option<Box<dyn Page>>,
) -> std::result::Result<&'a mut Box<dyn Page>, String> {
    target
        .url
        .ok_or("this flow opens a page, so the repository's config needs an [env] section with a url")?;
    match page {
        Some(page) => Ok(page),
        None => Ok(page.insert(browser.open()?)),
    }
}

fn on_page(step: &Step, target: &Target<'_>, page: &mut Box<dyn Page>) -> std::result::Result<Captured, String> {
    let url = target.url.unwrap_or_default();
    match step {
        Step::Visit { path } => page.visit(&format!("{}{path}", url.trim_end_matches('/'))).map(|()| None),
        Step::Click { target } => page.click(target).map(|()| None),
        Step::Fill { target, value } => page.fill(target, value).map(|()| None),
        Step::WaitFor { target, timeout_secs } => page.wait_for(target, Duration::from_secs(*timeout_secs)).map(|()| None),
        Step::Snapshot { name, selector } => page.text(selector.as_deref()).map(|text| Some((name.clone(), text))),
        Step::Run { .. } => Ok(None),
    }
}

fn run(command: &str, target: &Target<'_>) -> std::result::Result<String, String> {
    let output = Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(target.dir)
        .envs(target.vars.iter().map(|(name, value)| (name.as_str(), value.as_str())))
        .output()
        .map_err(|error| format!("could not run {command:?}: {error}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if output.status.success() {
        Ok(text)
    } else {
        Err(format!("{} ({})", text.trim_end(), output.status))
    }
}
