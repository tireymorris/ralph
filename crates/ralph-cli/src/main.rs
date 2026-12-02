use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::Result;
use clap::{Parser, Subcommand};
#[cfg(test)]
use ralph_core::command::Capability;
use ralph_core::command::{Command, Outcome};
use ralph_core::config::EnvConfig;
use ralph_core::engine::Engine;
use ralph_core::flow::Flow;
use ralph_core::id::RunId;
use ralph_core::present::{self, Entry};
use ralph_core::state::{RunSummary, Status, Waiting};

const WATCH_POLL: Duration = Duration::from_millis(100);
const WAITING_EXIT: u8 = 2;

#[derive(Parser)]
#[command(
    name = "ralph",
    version,
    about = "Automates the path from a prompt to a ready-to-submit pull request"
)]
struct Cli {
    /// Repository to work in (defaults to the current directory)
    #[arg(long, global = true, default_value = ".")]
    repo: PathBuf,
    /// Print machine-readable JSON
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    area: Area,
}

#[derive(Subcommand)]
enum Area {
    /// Start, inspect and control runs
    #[command(subcommand)]
    Run(RunAction),
    /// Inspect what Ralph knows about this repository
    #[command(subcommand)]
    Profile(ProfileAction),
    /// Inspect the prompt fragments Ralph sends to agents
    #[command(subcommand)]
    Fragment(FragmentAction),
    /// Inspect the phases a run goes through
    #[command(subcommand)]
    Pipeline(PipelineAction),
    /// Inspect the environment Ralph starts to exercise a change
    #[command(subcommand)]
    Env(EnvAction),
    /// Inspect the user flows Ralph replays to check a change
    #[command(subcommand)]
    Flow(FlowAction),
}

#[derive(Subcommand)]
enum FlowAction {
    /// List the flows in .ralph/flows with their steps
    List,
}

#[derive(Subcommand)]
enum EnvAction {
    /// Show the commands that start, check, seed and stop the environment
    Show,
}

#[derive(Subcommand)]
enum FragmentAction {
    /// List fragments and where each one comes from
    List,
    /// Print one fragment's text
    Show { name: String },
}

#[derive(Subcommand)]
enum PipelineAction {
    /// Show the phases a run goes through, in order
    Show,
}

#[derive(Subcommand)]
enum ProfileAction {
    /// Show the commands and convention files Ralph will use
    Show,
}

#[derive(Subcommand)]
enum RunAction {
    /// Start a run from a prompt
    Start {
        prompt: String,
        /// Do not stop for questions or approvals
        #[arg(long)]
        auto: bool,
        /// Wait for approval after each slice before building the next
        #[arg(long)]
        pause_per_slice: bool,
    },
    /// Ask a run to stop
    Cancel { run: RunId },
    /// Answer the questions a run is waiting on, one answer per question, in order
    Answer {
        run: RunId,
        #[arg(required = true, allow_hyphen_values = true)]
        answers: Vec<String>,
    },
    /// Approve what a run is waiting to have reviewed
    Approve { run: RunId },
    /// Send what a run is waiting to have reviewed back with feedback
    Revise {
        run: RunId,
        #[arg(allow_hyphen_values = true)]
        feedback: String,
    },
    /// Send a note to a run that is underway; the agent starts its step again with it
    Steer {
        run: RunId,
        #[arg(allow_hyphen_values = true)]
        note: String,
    },
    /// Ask for a change to a run that has finished, or continue one that stopped
    FollowUp {
        run: RunId,
        #[arg(allow_hyphen_values = true)]
        feedback: String,
    },
    /// List runs, newest first
    List,
    /// Show one run's state
    Show { run: RunId },
    /// List the slices a run is building, in order
    Slices { run: RunId },
    /// Show a run's user interface prototype: its branch, notes and screenshots
    Prototype { run: RunId },
    /// Show how the user flows went on a run's change
    Flows { run: RunId },
    /// Show what a run's change makes the flows show differently from before
    Differences { run: RunId },
    /// Show a run's demo: the recorded video, screenshots and transcripts
    Demo { run: RunId },
    /// Stream a run's events until it finishes (exit 0), fails (1) or waits for a reply (2)
    Watch { run: RunId },
}

#[cfg(test)]
fn cli_path(capability: Capability) -> [&'static str; 2] {
    match capability {
        Capability::StartRun => ["run", "start"],
        Capability::CancelRun => ["run", "cancel"],
        Capability::AnswerQuestions => ["run", "answer"],
        Capability::Approve => ["run", "approve"],
        Capability::Revise => ["run", "revise"],
        Capability::Steer => ["run", "steer"],
        Capability::FollowUp => ["run", "follow-up"],
        Capability::ListRuns => ["run", "list"],
        Capability::ShowRun => ["run", "show"],
        Capability::ListSlices => ["run", "slices"],
        Capability::ShowPrototype => ["run", "prototype"],
        Capability::WatchRun => ["run", "watch"],
        Capability::ShowProfile => ["profile", "show"],
        Capability::ListFragments => ["fragment", "list"],
        Capability::ShowFragment => ["fragment", "show"],
        Capability::ShowPipeline => ["pipeline", "show"],
        Capability::ShowEnvironment => ["env", "show"],
        Capability::ListFlows => ["flow", "list"],
        Capability::ShowFlowResults => ["run", "flows"],
        Capability::ShowDifferences => ["run", "differences"],
        Capability::ShowDemo => ["run", "demo"],
    }
}

fn flow_lines(flow: &Flow) -> Vec<String> {
    let steps = flow
        .describe()
        .into_iter()
        .enumerate()
        .map(|(index, step)| format!("  {}. {step}", index + 1));
    std::iter::once(flow.summary()).chain(steps).collect()
}

fn main() -> ExitCode {
    if let Some(code) = ralph_core::worker::run_if_requested(std::env::args_os()) {
        return ExitCode::from(code as u8);
    }
    let cli = Cli::parse();
    match execute(&cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn execute(cli: &Cli) -> Result<ExitCode> {
    let engine = Engine::open(std::path::absolute(&cli.repo)?);
    let action = match &cli.area {
        Area::Run(action) => action,
        Area::Profile(ProfileAction::Show) => {
            let profile = engine.profile()?;
            print(cli, &profile, profile.describe())?;
            return Ok(ExitCode::SUCCESS);
        }
        Area::Fragment(FragmentAction::List) => {
            let fragments = engine.fragments()?.list();
            let lines = fragments.iter().map(|f| format!("{} ({})", f.name, f.source.label())).collect();
            print(cli, &fragments, lines)?;
            return Ok(ExitCode::SUCCESS);
        }
        Area::Fragment(FragmentAction::Show { name }) => {
            let fragment = engine.fragments()?.get(name)?;
            print(cli, &fragment, vec![fragment.text.clone()])?;
            return Ok(ExitCode::SUCCESS);
        }
        Area::Pipeline(PipelineAction::Show) => {
            let pipeline = engine.pipeline()?;
            print(cli, &pipeline, pipeline.describe())?;
            return Ok(ExitCode::SUCCESS);
        }
        Area::Flow(FlowAction::List) => {
            let flows = engine.flows()?;
            let mut lines: Vec<String> = flows.iter().flat_map(flow_lines).collect();
            if lines.is_empty() {
                lines.push("no flows in .ralph/flows".to_owned());
            }
            print(cli, &flows, lines)?;
            return Ok(ExitCode::SUCCESS);
        }
        Area::Env(EnvAction::Show) => {
            let environment = engine.environment()?;
            let lines = environment
                .as_ref()
                .map_or_else(|| vec!["no environment configured".to_owned()], EnvConfig::describe);
            print(cli, &environment, lines)?;
            return Ok(ExitCode::SUCCESS);
        }
    };
    match action {
        RunAction::Start {
            prompt,
            auto,
            pause_per_slice,
        } => {
            let command = Command::StartRun {
                prompt: prompt.clone(),
                auto: *auto,
                pause: *pause_per_slice,
            };
            report(cli, &engine.dispatch(command)?)?;
        }
        RunAction::Cancel { run } => report(cli, &engine.dispatch(Command::CancelRun { run: run.clone() })?)?,
        RunAction::Answer { run, answers } => {
            let command = Command::AnswerQuestions {
                run: run.clone(),
                answers: answers.clone(),
            };
            report(cli, &engine.dispatch(command)?)?;
        }
        RunAction::Approve { run } => report(cli, &engine.dispatch(Command::Approve { run: run.clone() })?)?,
        RunAction::Revise { run, feedback } => {
            let command = Command::Revise {
                run: run.clone(),
                feedback: feedback.clone(),
            };
            report(cli, &engine.dispatch(command)?)?;
        }
        RunAction::Steer { run, note } => {
            let command = Command::Steer {
                run: run.clone(),
                note: note.clone(),
            };
            report(cli, &engine.dispatch(command)?)?;
        }
        RunAction::FollowUp { run, feedback } => {
            let command = Command::FollowUp {
                run: run.clone(),
                feedback: feedback.clone(),
            };
            report(cli, &engine.dispatch(command)?)?;
        }
        RunAction::List => {
            let runs = engine.runs()?;
            if cli.json {
                println!("{}", serde_json::to_string(&runs)?);
            } else {
                runs.iter().for_each(|run| println!("{}", summary_line(run)));
            }
        }
        RunAction::Show { run } => {
            let run = engine.run(run)?;
            if cli.json {
                println!("{}", serde_json::to_string(&run)?);
            } else {
                println!("{}", summary_line(&run));
                if let Some(error) = &run.state.error {
                    println!("error: {error}");
                }
                for url in &run.state.pull_requests {
                    println!("pull request: {url}");
                }
                if let Some(waiting) = &run.state.waiting {
                    println!("{}", waiting_text(&run.id, waiting));
                }
            }
        }
        RunAction::Slices { run } => {
            let slices = engine.run(run)?.state.slices;
            let lines = present::slices(&slices).text();
            print(cli, &slices, lines)?;
        }
        RunAction::Prototype { run } => {
            let prototype = engine.run(run)?.state.prototype;
            let lines = match &prototype {
                Some(prototype) => {
                    let mut lines = vec![format!("branch: {}", prototype.branch), prototype.notes.trim().to_owned()];
                    lines.extend(prototype.screenshots.iter().map(|path| format!("screenshot: {}", path.display())));
                    lines
                }
                None => vec!["this run has no prototype".to_owned()],
            };
            print(cli, &prototype, lines)?;
        }
        RunAction::Flows { run } => {
            let flows = engine.run(run)?.state.flows;
            let mut lines = present::flows(&flows).text();
            if lines.is_empty() {
                lines.push("this run has replayed no flows".to_owned());
            }
            print(cli, &flows, lines)?;
        }
        RunAction::Differences { run } => {
            let differences = engine.run(run)?.state.differences;
            let mut lines = present::differences(&differences).text();
            if lines.is_empty() {
                lines.push("this run has found no differences from before the change".to_owned());
            }
            print(cli, &differences, lines)?;
        }
        RunAction::Demo { run } => {
            let demos = engine.run(run)?.state.demos;
            let mut lines = present::demos(&demos).text();
            if lines.is_empty() {
                lines.push("this run has recorded no demo".to_owned());
            }
            print(cli, &demos, lines)?;
        }
        RunAction::Watch { run } => return watch(cli, &engine, run),
    }
    Ok(ExitCode::SUCCESS)
}

fn print(cli: &Cli, value: &impl serde::Serialize, lines: Vec<String>) -> Result<()> {
    if cli.json {
        println!("{}", serde_json::to_string(value)?);
    } else {
        lines.iter().for_each(|line| println!("{line}"));
    }
    Ok(())
}

fn report(cli: &Cli, outcome: &Outcome) -> Result<()> {
    if cli.json {
        println!("{}", serde_json::to_string(outcome)?);
        return Ok(());
    }
    match outcome {
        Outcome::RunStarted { run } => println!("started run {run}"),
        Outcome::CancelRequested { run } => println!("cancel requested for run {run}"),
        Outcome::Answered { run } => println!("answers sent to run {run}"),
        Outcome::Approved { run } => println!("approved; run {run} continues"),
        Outcome::RevisionRequested { run } => println!("changes requested for run {run}"),
        Outcome::Steered { run } => println!("note sent to run {run}"),
        Outcome::FollowUpStarted { run } => println!("run {run} continues with your feedback"),
    }
    Ok(())
}

fn watch(cli: &Cli, engine: &Engine, run: &RunId) -> Result<ExitCode> {
    let mut next_seq = 0;
    let mut stdout = std::io::stdout().lock();
    loop {
        let state = engine.run(run)?.state;
        let status = state.status;
        for record in engine.events(run, next_seq)? {
            next_seq = record.seq + 1;
            if cli.json {
                writeln!(stdout, "{}", serde_json::to_string(&record)?)?;
            } else if let Some(entry) = Entry::of(&record.event) {
                writeln!(stdout, "{}", entry.line())?;
            }
        }
        stdout.flush()?;
        if status == Status::Waiting {
            if let Some(waiting) = state.waiting.as_ref().filter(|_| !cli.json) {
                writeln!(stdout, "{}", waiting_text(run, waiting))?;
            }
            return Ok(ExitCode::from(WAITING_EXIT));
        }
        if status.is_terminal() {
            return Ok(if status == Status::Completed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            });
        }
        std::thread::sleep(WATCH_POLL);
    }
}

fn waiting_text(run: &RunId, waiting: &Waiting) -> String {
    let what = match waiting {
        Waiting::Answers { questions, .. } => {
            let numbered: Vec<String> = questions.iter().enumerate().map(|(i, q)| format!("{}. {q}", i + 1)).collect();
            format!("waiting for answers:\n{}", numbered.join("\n"))
        }
        Waiting::Approval { artifact, content, .. } => format!("waiting for approval of the {artifact}:\n{}", content.trim_end()),
    };
    format!("{what}\n{}", reply_hint(run, waiting))
}

fn reply_hint(run: &RunId, waiting: &Waiting) -> String {
    match waiting {
        Waiting::Answers { .. } => format!("reply with: ralph run answer {run} \"<answer 1>\" \"<answer 2>\" ..."),
        Waiting::Approval { .. } => format!("reply with: ralph run approve {run}\n        or: ralph run revise {run} \"<what to change>\""),
    }
}

fn summary_line(run: &RunSummary) -> String {
    format!("{}  {:<10}  {}", run.id, run.state.status.label(), run.state.prompt)
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn every_engine_capability_has_a_cli_subcommand() {
        let root = Cli::command();
        for kind in Capability::ALL {
            let [area, action] = cli_path(kind);
            let found = root.find_subcommand(area).and_then(|area| area.find_subcommand(action));
            assert!(found.is_some(), "no `ralph {area} {action}` for {kind:?}");
        }
    }
}
