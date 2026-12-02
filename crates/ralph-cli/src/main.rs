use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::Result;
use clap::{Parser, Subcommand};
#[cfg(test)]
use ralph_core::command::Capability;
use ralph_core::command::{Command, Outcome};
use ralph_core::engine::Engine;
use ralph_core::id::RunId;
use ralph_core::state::{RunSummary, Status};

const WATCH_POLL: Duration = Duration::from_millis(100);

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
    Start { prompt: String },
    /// Ask a run to stop
    Cancel { run: RunId },
    /// List runs, newest first
    List,
    /// Show one run's state
    Show { run: RunId },
    /// Stream a run's events until it finishes
    Watch { run: RunId },
}

#[cfg(test)]
fn cli_path(capability: Capability) -> [&'static str; 2] {
    match capability {
        Capability::StartRun => ["run", "start"],
        Capability::CancelRun => ["run", "cancel"],
        Capability::ListRuns => ["run", "list"],
        Capability::ShowRun => ["run", "show"],
        Capability::WatchRun => ["run", "watch"],
        Capability::ShowProfile => ["profile", "show"],
        Capability::ListFragments => ["fragment", "list"],
        Capability::ShowFragment => ["fragment", "show"],
        Capability::ShowPipeline => ["pipeline", "show"],
    }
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
    };
    match action {
        RunAction::Start { prompt } => {
            report(cli, &engine.dispatch(Command::StartRun { prompt: prompt.clone() })?)?;
        }
        RunAction::Cancel { run } => report(cli, &engine.dispatch(Command::CancelRun { run: run.clone() })?)?,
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
            }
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
    }
    Ok(())
}

fn watch(cli: &Cli, engine: &Engine, run: &RunId) -> Result<ExitCode> {
    let mut next_seq = 0;
    let mut stdout = std::io::stdout().lock();
    loop {
        let status = engine.run(run)?.state.status;
        for record in engine.events(run, next_seq)? {
            next_seq = record.seq + 1;
            if cli.json {
                writeln!(stdout, "{}", serde_json::to_string(&record)?)?;
            } else {
                writeln!(stdout, "{}", record.event.describe())?;
            }
        }
        stdout.flush()?;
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
