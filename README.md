# Ralph v2

Ralph automates the path from a prompt to a ready-to-submit pull request. An engine in code decides the steps and what counts as passing; coding agents do the parts that need judgment.

v2 is a ground-up rebuild in Rust. The v1 Go implementation lives on `main`.

## Layout

| Crate | Role |
|-------|------|
| `ralph-core` | Engine: commands, events, run store, runners, worker |
| `ralph-cli` | `ralph`, the CLI for agents and scripts (`--json` everywhere) |
| `ralph-app` | `ralph-app`, the Iced desktop app for people |

Both front ends only send `Command`s to the engine and render its `Event`s, so they stay at feature parity: adding a command without wiring it into both fails the build.

Each run is a detached worker process that appends to `.ralph/state/runs/<id>/events.ndjson` in the repo. The CLI and the app can watch and control the same run at once, and a run outlives whichever one started it.

## Use

```bash
ralph run start "add a thing"   # start a run and print its id
ralph run start --auto "..."    # same, without stopping for questions or approvals
ralph run start --pause-per-slice "..."   # wait for approval after each slice
ralph run watch <id>            # stream events; exit 0 completed, 1 failed, 2 waiting for a reply
ralph run answer <id> "a" "b"   # answer the run's questions, in order
ralph run approve <id>          # approve what the run is waiting on: a design, differences, pull requests
ralph run revise <id> "..."     # send either back with feedback
ralph run list
ralph run show <id>
ralph run slices <id>           # the slices the run is building, in order
ralph run prototype <id>        # the prototype's branch, notes and screenshots
ralph run flows <id>            # how the user flows went, before and after the change
ralph run differences <id>      # what the flows show differently from before the change
ralph run demo <id>             # the recorded demo: videos, screenshots and transcripts
ralph run cancel <id>
ralph profile show              # commands and convention files Ralph will use
ralph pipeline show             # the phases a run goes through
ralph env show                  # the commands that start, check, seed and stop the environment
ralph flow list                 # the user flows in .ralph/flows and their steps
ralph fragment list             # prompt fragments and where each comes from
ralph fragment show <name>
ralph-app [repo]                # desktop app for the same runs and settings
```

To see every screen of the app without opening it, `RALPH_SCREENS_DIR=<dir> cargo test -p ralph-app --test screens` drives it through a mock run and writes a picture of each state.

`--repo <path>` picks the repository (default: current directory). `--json` prints machine-readable output.

Agent phases run Claude Code by default (`claude --print`, with permission prompts skipped inside the run's worktree). `RALPH_RUNNER` or `runner` in the config picks another: a custom one from `[runners]`, or `mock` for trying things out (`RALPH_MOCK_LINES`, `RALPH_MOCK_DELAY_MS`).

## How a run works

Each run gets its own git worktree and branch (`ralph/<id>`), so runs never touch your checkout or each other. Ralph then walks the pipeline:

1. `clarify`: an agent reads the code and writes down questions only a person can answer. The run waits for the answers (it moves on by itself when there are none).
2. `design`: an agent writes the design: outcome, architecture, program design, alternatives, risks, test strategy, and whether the change has a user interface. Ralph sends a design with a missing part straight back to the agent. The run then waits until you approve it or send it back with feedback, as many times as you like.
3. `prototype`: only when the design says the change has a user interface. An agent builds a throwaway prototype on its own branch, `ralph/<id>-prototype`, from the application's real components with sample data, and saves screenshots. The run waits until you approve it or send it back. The prototype guides the real build but its branch is never merged.
4. `slices`: an agent splits the approved design into vertical slices, each with one outcome a user or caller could notice and the tests that prove it. Ralph sends an unusable list back to the agent, then waits for you to approve the list or send it back.
Steps 5 to 10 run once for each slice. Every slice is built on its own branch, `ralph/<id>-<n>-<name>`, stacked on the slice before it, and its review looks only at that slice's changes. With `--pause-per-slice` the run waits after each slice but the last: approve to go on, or send the slice back with feedback to have it reworked.

5. `tests`: an agent writes the tests for the change and nothing else.
6. `red`: Ralph runs the test command and requires it to fail, which proves the tests test something. If it passes, the tests go back to the agent. This gate is skipped when the agent found nothing to test and changed nothing.
7. `implement`: an agent makes the change, following the answers and the approved design, until the tests pass.
8. `checks`: Ralph runs the repository's own format, lint and test commands in the worktree. A failing command goes back to an agent with its output, up to three times; after that the run fails with the output.

9. `review`: an agent reads the whole diff and lists what it would insist on changing. Another agent addresses the list, and the change is reviewed again, for up to two rounds.
10. `recheck`: the checks run again if the review changed anything.
11. `verify`: Ralph starts the application from the run's worktree and replays every user flow in `.ralph/flows` against it. A step that fails goes back to an agent with what it looked for, up to three times. Ralph then replays the same flows against the code from before the change and compares each snapshot, after replacing values that differ on every run (dates, times, generated ids, each copy's own address). An agent sorts every difference into intended or possible regression, and the run waits: approve to accept the differences, or send them back with feedback to have the change fixed and verified again. Accepted differences are remembered in `.ralph/state/accepted.json` and not asked about again unless they change. This phase is skipped when the repository has no flows.
12. `demo`: Ralph replays the flows the run added or changed, and any flow marked `demo = true`, and records them: a screenshot after every step that changes the page, a video of the page when `ffmpeg` is installed, and a transcript of what each command printed. A flow that fails here is reported but does not fail the run. This phase is skipped when there is nothing to show.
13. `publish`: an agent writes a pull request title and description for each slice. The run waits until you approve them all or send them back. On approval Ralph pushes every slice branch and opens one draft pull request per slice with `gh`, the first into the branch the run started from and each later one into the slice before it. The last pull request's description gets a Demo section with what the demo's commands printed. With `demo_upload` set, each demo's video (or its last screenshot when there is no video) is uploaded after you approve, never before, and linked there. This phase is skipped when the repository has no `origin` remote or the run made no commits.

`--auto` (or the checkbox in the app) skips the questions and approves the design, the prototype and the slices. It accepts differences the sorting agent calls intended, sends possible regressions back to an agent, and fails the run if they remain. It never approves publishing: nothing is pushed until you approve, unless the repository's config sets `approve = false` on the publish phase.

State lives in `.ralph/state/` (runs, logs, worktrees), which Ralph excludes from git locally.

## Customizing

Everything is optional; without config Ralph detects commands for Rust, Go, Ruby, Node and Python repos, picks up `CLAUDE.md` and `AGENTS.md`, and runs the pipeline above.

`.ralph/config.toml`, checked into the repository:

```toml
[commands]                      # override detected commands or add your own
test = "cargo nextest run"
typecheck = "cargo check"

[context]
files = ["docs/conventions.md"] # extra files every agent is told to read

runner = "mine"                 # default: claude

[runners.mine]                  # any program that reads the prompt on stdin
command = ["my-agent", "--yes"]

[[pipeline]]                    # replace the default pipeline
name = "clarify"
kind = "ask"                    # an agent writes questions; the run waits for answers
prompt = "clarify"              # a fragment name

[[pipeline]]
name = "design"
kind = "agent"
prompt = "design"
produces = "design"             # the agent must write this; later prompts can read it
requires = ["## Risks"]         # lines it must contain, or it goes back to the agent
approve = true                  # wait for approval before going on

[[pipeline]]
name = "prototype"
kind = "prototype"              # skipped unless the design says "User interface: yes"
prompt = "prototype"

[[pipeline]]
name = "slices"
kind = "slices"                 # the agent writes the slice list; approve = true by default
prompt = "slices"

[[pipeline]]
name = "tests"
kind = "agent"
prompt = "write-tests"
per_slice = true                # run once for each slice; such phases must sit together

[[pipeline]]
name = "red"
kind = "gate"                   # runs commands from [commands]
commands = ["test"]
expect = "fail"                 # default: "pass"
fix = "tests-must-fail"         # fragment that sends a wrong result back to the agent
attempts = 3                    # how many times, before the run fails
when_changed = true             # skip when the phase before changed nothing
skip_missing = true             # skip commands this repository does not have

[[pipeline]]
name = "implement"
kind = "agent"
prompt = "implement"

[[pipeline]]
name = "checks"
kind = "gate"
commands = ["format", "lint", "typecheck", "test"]
fix = "fix"

[[pipeline]]
name = "review"
kind = "review"
prompt = "review"               # the reviewer; writes findings, changes nothing
fix = "address-review"          # the agent that addresses them
rounds = 2

[[pipeline]]
name = "verify"
kind = "verify"                 # replays the flows in .ralph/flows; skipped when there are none
fix = "fix-flow"                # fragment that sends a failing step, or rejected differences, back to the agent
attempts = 3
triage = "triage"               # fragment for the agent that sorts differences; without it a person sorts them
approve = true                  # default: wait for a person to accept what differs

[[pipeline]]
name = "demo"
kind = "demo"                   # records the flows the run added or changed, and any marked demo = true

[[pipeline]]
name = "publish"
kind = "publish"
prompt = "pr-description"       # first line is the title, the rest is the description
approve = true                  # default; not skipped by --auto
remote = "origin"
command = ["gh", "pr", "create", "--draft", "--title", "{title}", "--body-file", "{body_file}", "--head", "{branch}", "--base", "{base}"]
demo_upload = ["bin/upload", "{file}"]   # optional: prints a link to the uploaded demo file
```

The environment is how Ralph starts the application to exercise a change. Each copy gets a free port and runs in its own directory, so the code before the change and the code after it can run side by side:

```toml
[env]
up = "bin/dev --port $RALPH_PORT"     # starts the application; may keep running
ready = "curl -sf $RALPH_URL/health"  # polled until it passes
seed = "bin/seed"                     # run once the environment is ready
down = "bin/stop"                     # run after the up process is stopped
url = "http://localhost:{port}"
ready_timeout_secs = 120              # default
```

Every command sees `RALPH_ENV` (`base` or `change`), `RALPH_PORT` and `RALPH_URL`. Without `ready`, the environment is ready when `up` exits successfully.

A user flow is a file of steps, `.ralph/flows/<name>.toml`, that Ralph replays in headless Chrome (pages) or the shell (commands). Agents add and update flows as they build, when a repository has flows or an environment:

```toml
demo = true               # optional: record this flow in every run's demo

[[step]]
visit = "/todos"          # a path under the environment's url

[[step]]
fill = "Title"            # a CSS selector, a label, a placeholder or a field name
value = "Buy milk"

[[step]]
click = "Add"             # a CSS selector or the visible text

[[step]]
wait_for = "Buy milk"     # a CSS selector or text on the page
timeout_secs = 10         # default

[[step]]
snapshot = "after-add"    # keeps the visible text of the page, or of one element
selector = "main"

[[step]]
run = "bin/todos list"    # a shell command in the worktree; an error exit fails the flow
snapshot = "listed"       # optional: keeps the command's output
```

Flows made only of `run` steps need no environment and no browser, so they work for command line tools and libraries too. Page steps need `[env]` with a `url`, and Chrome (set `CHROME` to its path if it is not found). Snapshots are saved under the run's state directory.

Add your own replacements for values that change on every run; they apply before the built-in ones:

```toml
[[normalise]]
pattern = 'Order #\d+'          # a regular expression
replace = "Order #<id>"
```

Prompt fragments are Jinja templates named by file: `.ralph/fragments/<name>.md` in a repository, or `~/.config/ralph/fragments/<name>.md` for yourself (`RALPH_CONFIG_DIR` moves that directory). A repository fragment beats a user fragment, which beats the built-in of the same name; new names add new fragments. Fragments can `{% include "other" %}` each other and use:

| Variable | Holds |
|----------|-------|
| `prompt` | the task as typed |
| `phase` | the name of the phase being run |
| `profile` | the repository's commands and convention files |
| `artifact_path` | where this phase must write what it `produces` (or its questions) |
| `artifacts.<name>` | what earlier phases produced; an `ask` phase stores its questions and answers under its own name; a verify phase stores `differences` and the sorting agent's `verification` |
| `base`, `branch` | the commit the run started from and the run's branch |
| `prototype_dir` | where the prototype agent saves its screenshots |
| `slice` | in a `per_slice` phase: `index`, `total`, `name`, `outcome`, `tests`, and `feedback` when the slice was sent back |
| `feedback` | the reviewer's feedback when a design or a pull request description is sent back |
| `failure` | in a gate's `fix` fragment: the `command` name, the command line it `run`, and its `output`; in a verify phase's: the flow name, the step and what went wrong |
| `flows` | true when the repository has flows or an environment |

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
