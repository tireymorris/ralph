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
const APP: &str = "ralph-app";

const ABOUT: &str = "Takes a prompt to a stack of ready-to-submit draft pull requests";
const OVERVIEW: &str = "\
Typical use:
  ralph start \"add a thing\"   start a run and print its id
  ralph watch <run>           follow it; exits 2 when it needs a reply
  ralph answer | approve | revise <run>
  ralph steer <run> \"...\"     correct it while it works
  ralph follow-up <run> \"...\" change it after it has finished

Prefer a window? `ralph app` opens the desktop app on the same runs.
Every command has its own detailed help: ralph help <command>";

#[derive(Parser)]
#[command(name = "ralph", version, about = ABOUT, after_help = OVERVIEW)]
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
    #[command(flatten)]
    Run(RunAction),
    /// Open the desktop app on this repository
    #[command(after_help = "\
Opens a window showing the same runs as the CLI; anything started in one shows up in the other.

Runs tab:
  - Type what to build at the top and press Start run. The two boxes run it without stopping
    for questions or approvals, or pause it after each slice.
  - Pick a run in the sidebar. The chips show which phase it is in; Activity is its live log.
  - When Ralph needs you, a card appears: answer its questions, or read what it wrote and
    press Approve or Request changes.
  - The field under the chips sends a note to a run that is working (Send note), or asks for a
    change to one that has finished (Follow up).
  - The panel on the right fills in with slices, flow results, differences, the demo,
    screenshots and pull requests. Links open in the browser or the file's own app.

Repository tab: the pipeline, environment, flows, detected profile and prompt fragments.

Needs `ralph-app` installed next to `ralph` or on PATH. It can also be started directly:
  ralph-app [repo]")]
    App,
    /// Show what Ralph detected about this repository
    #[command(subcommand)]
    Profile(ProfileAction),
    /// List or print the prompt fragments sent to agents
    #[command(subcommand)]
    Fragment(FragmentAction),
    /// Show the phases a run goes through
    #[command(subcommand)]
    Pipeline(PipelineAction),
    /// Show the environment started to exercise a change
    #[command(subcommand)]
    Env(EnvAction),
    /// List the user flows replayed to check a change
    #[command(subcommand)]
    Flow(FlowAction),
}

#[derive(Subcommand)]
enum FlowAction {
    /// List the flows in .ralph/flows with their steps
    #[command(after_help = "\
A flow is .ralph/flows/<name>.toml: steps a person would take (visit, fill, click, wait_for,
run) with named snapshots. The verify phase replays every flow before and after the change and
compares the snapshots; the demo phase records the new, changed and `demo = true` ones.

To see how flows went on a particular run, use `ralph flows <run>`.")]
    List,
}

#[derive(Subcommand)]
enum EnvAction {
    /// Show the commands that start, check, seed and stop the environment
    #[command(after_help = "\
Prints the [env] section of .ralph/config.toml: `up` starts the app, `ready` is polled until
it succeeds, `seed` loads data, `down` stops it and `url` is where flows browse. Commands get
$RALPH_PORT and $RALPH_URL. Without an [env] section, only flows made of shell steps can run.")]
    Show,
}

#[derive(Subcommand)]
enum FragmentAction {
    /// List fragments and where each one comes from
    #[command(after_help = "\
Each line is a fragment name and its source: built in, your own (~/.config/ralph/fragments)
or the repository's (.ralph/fragments). A file named like a built-in fragment replaces it.")]
    List,
    /// Print one fragment's text
    #[command(after_help = "\
Prints the Jinja template exactly as agents receive it before values are filled in. Copy it to
.ralph/fragments/<name>.md to change it for this repository, or to
~/.config/ralph/fragments/<name>.md to change it for yourself.

Example:
  ralph fragment show implement > .ralph/fragments/implement.md")]
    Show {
        /// Fragment name, as printed by `ralph fragment list`
        name: String,
    },
}

#[derive(Subcommand)]
enum PipelineAction {
    /// Show the phases a run goes through, in order
    #[command(after_help = "\
One line per phase: its kind, the fragment or commands it uses, whether it repeats per slice
and whether it waits for approval. [[pipeline]] entries in .ralph/config.toml replace the
default pipeline.")]
    Show,
}

#[derive(Subcommand)]
enum ProfileAction {
    /// Show the commands and convention files Ralph will use
    #[command(after_help = "\
Prints the format, lint and test commands Ralph detected (Rust, Go, Ruby, Node, Python) and
the convention files every agent is told to read, such as CLAUDE.md and AGENTS.md. Override
commands under [commands] and add files under [context] in .ralph/config.toml.")]
    Show,
}

#[derive(Subcommand)]
enum RunAction {
    /// Start a run from a prompt
    #[command(after_help = "\
Prints the run id and returns at once; the run carries on as a detached process in its own git
worktree and branch (ralph/<id>), so your checkout is untouched. Follow it with
`ralph watch <run>`.

By default the run stops to ask you questions and to have the design, prototype, slice plan,
differences and pull requests approved.

Examples:
  ralph start \"show a running total in the cart\"
  ralph start --auto \"rename the export command\"
  ralph --json start --pause-per-slice \"add discount codes\"")]
    Start {
        /// What to build, in plain words
        prompt: String,
        /// Do not stop for questions or approvals; publishing still asks, and a possible
        /// regression fails the run
        #[arg(long)]
        auto: bool,
        /// Wait for approval after each slice before building the next
        #[arg(long)]
        pause_per_slice: bool,
    },
    /// Stream a run's events until it finishes or needs a reply
    #[command(after_help = "\
Prints everything from the start of the run, then follows it live. When the run waits, the
questions or the document under review are printed with the command to reply with.

Exit codes:
  0  the run completed
  1  the run failed or was cancelled
  2  the run is waiting for answers or an approval

With --json each line is one event record, for agents and scripts. A usual loop: watch until
it exits 2, reply with answer, approve or revise, then watch again.")]
    Watch {
        /// Run id, as printed by `ralph start` or `ralph list`
        run: RunId,
    },
    /// Answer the questions a run is waiting on
    #[command(after_help = "\
Give one answer per question, in the order they were asked; the count must match. Only works
while the run is waiting for answers (`ralph show <run>` says what it waits on).

Example:
  ralph answer 1a2b3c \"postgres\" \"no, admins only\"")]
    Answer {
        /// Run id
        run: RunId,
        /// One answer per question, in order
        #[arg(required = true, allow_hyphen_values = true)]
        answers: Vec<String>,
    },
    /// Approve what a run is waiting to have reviewed
    #[command(after_help = "\
Accepts whatever the run is showing you (the design, the prototype, the slice plan, a finished
slice, the differences found by verify, or the pull request descriptions) and lets it carry
on. Approving the pull requests pushes the branches and opens the drafts. Only works while the
run is waiting for approval.")]
    Approve {
        /// Run id
        run: RunId,
    },
    /// Send what a run is waiting to have reviewed back with feedback
    #[command(after_help = "\
The agent redoes the thing under review with your feedback, then the run waits for approval
again. Only works while the run is waiting for approval; to correct a run at any other time
use `ralph steer`, and for a finished run `ralph follow-up`.

Example:
  ralph revise 1a2b3c \"split the second slice in two\"")]
    Revise {
        /// Run id
        run: RunId,
        /// What should change
        #[arg(allow_hyphen_values = true)]
        feedback: String,
    },
    /// Send a note to a run that is underway
    #[command(after_help = "\
Works at any point before the run finishes. If an agent is working, it is stopped and its step
starts again with your note, keeping what it has already written. Otherwise the note is kept
for the next agent. Notes stay with the run: every later agent is told all of them.

Example:
  ralph steer 1a2b3c \"use the existing Money type, do not add a new one\"")]
    Steer {
        /// Run id
        run: RunId,
        /// What the agents should keep in mind
        #[arg(allow_hyphen_values = true)]
        note: String,
    },
    /// Change a run that has finished, or continue one that stopped
    #[command(after_help = "\
On a completed run, your feedback is built as one more slice on top of the stack, then verify,
demo and publish run again. Only the new slice gets a pull request; the others are left alone.

On a failed or cancelled run, the run continues from where it stopped with your feedback as a
note. Finished phases and built slices are not redone.

Returns at once; follow the run with `ralph watch <run>`. Needs the run's worktree to still
exist.

Example:
  ralph follow-up 1a2b3c \"round the total to two decimals\"")]
    FollowUp {
        /// Run id
        run: RunId,
        /// The change to make, or how to continue
        #[arg(allow_hyphen_values = true)]
        feedback: String,
    },
    /// Ask a run to stop
    #[command(after_help = "\
The agent that is working is stopped and the run ends as cancelled. Its worktree and branches
are kept, so `ralph follow-up` can continue it later. A finished run cannot be cancelled.")]
    Cancel {
        /// Run id
        run: RunId,
    },
    /// List runs, newest first
    #[command(after_help = "\
One line per run: its id, status (pending, running, waiting, cancelling, completed, failed or
cancelled) and prompt. With --json, each run's full state.")]
    List,
    /// Show one run's state
    #[command(after_help = "\
Prints the run's status and prompt, its error if it failed, its pull requests, and what it is
waiting on with the command to reply with. With --json, the full state: phase, branch,
worktree, slices, flow results, differences, demos and notes.")]
    Show {
        /// Run id
        run: RunId,
    },
    /// List the slices a run is building, in order
    #[command(after_help = "\
Each slice with its status (pending, building, built or stopped), its branch, the outcome it
delivers, its tests and its pull request once opened. Slices are stacked: each branch starts
from the one before.")]
    Slices {
        /// Run id
        run: RunId,
    },
    /// Show a run's user interface prototype
    #[command(after_help = "\
Prints the prototype's branch, the agent's notes and the paths of its screenshots. Only runs
whose design says the change has a user interface build one.")]
    Prototype {
        /// Run id
        run: RunId,
    },
    /// Show how the user flows went on a run
    #[command(after_help = "\
One entry per flow and target: on the change, and on the base it is compared against. Each
says whether it passed, where it failed if not, and the directory holding its snapshots.")]
    Flows {
        /// Run id
        run: RunId,
    },
    /// Show what a run's change makes the flows show differently
    #[command(after_help = "\
Each difference between the snapshots before and after the change, with the diff and how it
was sorted: intended, possible regression or not sorted, and whether it has been accepted.
Approving the differences accepts them; revising sends them back to be fixed.")]
    Differences {
        /// Run id
        run: RunId,
    },
    /// Show a run's demo
    #[command(after_help = "\
The files recorded for each demonstrated flow: a video (when ffmpeg is installed),
screenshots and a transcript, plus the link once uploaded.")]
    Demo {
        /// Run id
        run: RunId,
    },
}

#[cfg(test)]
fn cli_path(capability: Capability) -> &'static [&'static str] {
    match capability {
        Capability::StartRun => &["start"],
        Capability::CancelRun => &["cancel"],
        Capability::AnswerQuestions => &["answer"],
        Capability::Approve => &["approve"],
        Capability::Revise => &["revise"],
        Capability::Steer => &["steer"],
        Capability::FollowUp => &["follow-up"],
        Capability::ListRuns => &["list"],
        Capability::ShowRun => &["show"],
        Capability::ListSlices => &["slices"],
        Capability::ShowPrototype => &["prototype"],
        Capability::WatchRun => &["watch"],
        Capability::ShowProfile => &["profile", "show"],
        Capability::ListFragments => &["fragment", "list"],
        Capability::ShowFragment => &["fragment", "show"],
        Capability::ShowPipeline => &["pipeline", "show"],
        Capability::ShowEnvironment => &["env", "show"],
        Capability::ListFlows => &["flow", "list"],
        Capability::ShowFlowResults => &["flows"],
        Capability::ShowDifferences => &["differences"],
        Capability::ShowDemo => &["demo"],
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
        Area::App => return open_app(&engine),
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

fn open_app(engine: &Engine) -> Result<ExitCode> {
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(APP)));
    let program = beside.filter(|path| path.is_file()).unwrap_or_else(|| PathBuf::from(APP));
    match std::process::Command::new(&program).arg(engine.repo()).spawn() {
        Ok(_) => Ok(ExitCode::SUCCESS),
        Err(error) => anyhow::bail!("could not open {APP}: {error}; install it as the README describes, or run it directly"),
    }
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
        Waiting::Answers { .. } => format!("reply with: ralph answer {run} \"<answer 1>\" \"<answer 2>\" ..."),
        Waiting::Approval { .. } => format!("reply with: ralph approve {run}\n        or: ralph revise {run} \"<what to change>\""),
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
            let path = cli_path(kind);
            let found = path.iter().try_fold(&root, |command, name| command.find_subcommand(name));
            assert!(found.is_some(), "no `ralph {}` for {kind:?}", path.join(" "));
        }
    }

    fn leaves(command: &clap::Command, path: String, found: &mut Vec<(String, bool)>) {
        let path = format!("{path} {}", command.get_name());
        if command.get_subcommands().next().is_none() {
            found.push((path.clone(), command.get_after_help().is_some()));
        }
        command.get_subcommands().for_each(|sub| leaves(sub, path.clone(), found));
    }

    #[test]
    fn every_command_explains_itself_in_detail_and_the_main_help_stays_short() {
        let mut root = Cli::command();
        let mut found = Vec::new();
        leaves(&root, String::new(), &mut found);
        let bare: Vec<&String> = found.iter().filter(|(_, detailed)| !detailed).map(|(path, _)| path).collect();
        assert!(bare.is_empty(), "no detailed help for{bare:?}");

        let main = root.render_help().to_string();
        assert!(main.contains("ralph app") && main.lines().count() < 50, "{main}");
        assert!(!main.contains("Exit codes"));
    }
}
