# Ralph v2

Ralph takes a prompt to a ready-to-submit stack of pull requests. An engine in code decides the steps and what counts as passing; coding agents do the parts that need judgment.

v2 is a rebuild in Rust. The v1 Go implementation lives on `main`.

## Install

```bash
cargo install --git https://github.com/tireymorris/ralph --branch v2 ralph-cli ralph-app
```

This gives you `ralph` (CLI, for agents and scripts) and `ralph-app` (desktop app, for people). Both drive the same engine and render the same descriptions of a run, and tests fail when either lacks something the engine can do.

## Use

```bash
ralph run start "add a thing"     # prints the run id; --auto skips questions and approvals,
                                  # --pause-per-slice waits after each slice
ralph run watch <id>              # stream events; exit 0 completed, 1 failed, 2 waiting for you
ralph run answer <id> "a" "b"     # answer its questions, in order
ralph run approve <id>            # approve what it waits on
ralph run revise <id> "..."       # or send it back with feedback
ralph run steer <id> "..."        # note for a run underway; the agent restarts its step with it
ralph run follow-up <id> "..."    # change a finished run (one more slice) or continue a stopped one
ralph run list | show <id> | cancel <id>
ralph run slices | prototype | flows | differences | demo <id>
ralph profile show                # detected commands and convention files
ralph pipeline show | env show | flow list | fragment list | fragment show <name>
ralph-app [repo]                  # the same runs and settings, in a window
```

`--repo <path>` picks the repository (default: current directory); `--json` prints machine-readable output.

Agents run through Claude Code by default. `RALPH_RUNNER` or `runner` in the config picks another: one you define under `[runners]`, or `mock`.

## How a run works

Each run is a detached process with its own git worktree and branch (`ralph/<id>`), so runs never touch your checkout or each other. State lives in `.ralph/state/`, which Ralph keeps out of git.

| Phase | What happens |
|-------|--------------|
| `clarify` | An agent asks only what a person can answer; the run waits for answers. |
| `design` | An agent writes the design; you approve it or send it back. |
| `prototype` | For changes with a user interface: a throwaway prototype with screenshots, for approval. |
| `slices` | The design is split into vertical slices, each with its tests, for approval. |
| `tests` → `red` | Per slice: tests are written first and must fail. |
| `implement` → `checks` | Per slice: the change is made; the repo's format, lint and test commands must pass. |
| `review` → `recheck` | Per slice: an agent reviews the diff, another addresses it, checks run again. |
| `verify` | The app is started and every flow in `.ralph/flows` is replayed before and after the change. You accept what differs or send it back. |
| `demo` | New, changed and `demo = true` flows are recorded: screenshots, a video (with `ffmpeg`), a transcript. |
| `publish` | You approve the titles and descriptions; Ralph pushes each slice branch and opens one stacked draft pull request per slice. |

Every slice is its own branch stacked on the one before. `--auto` approves everything except publishing; it fails the run if a possible regression remains.

## Customizing

Everything is optional. Without config Ralph detects commands for Rust, Go, Ruby, Node and Python, reads `CLAUDE.md` and `AGENTS.md`, and runs the pipeline above. `ralph pipeline show` and `ralph profile show` print what a repository will get.

`.ralph/config.toml`, checked in:

```toml
runner = "mine"                       # default: claude

[runners.mine]                        # any program that reads the prompt on stdin
command = ["my-agent", "--yes"]

[commands]                            # override or add to the detected commands
test = "cargo nextest run"

[context]
files = ["docs/conventions.md"]       # extra files every agent reads

[env]                                 # how to start the app for flows and demos
up = "bin/dev --port $RALPH_PORT"
ready = "curl -sf $RALPH_URL/health"
seed = "bin/seed"
down = "bin/stop"
url = "http://localhost:{port}"

[[normalise]]                         # values that differ on every run
pattern = 'Order #\d+'
replace = "Order #<id>"

[[pipeline]]                          # one or more of these replace the default pipeline
name = "checks"
kind = "gate"                         # ask, agent, prototype, slices, gate, review, verify, demo, publish
commands = ["format", "lint", "test"]
fix = "fix"                           # fragment that sends a failure back to the agent
```

A flow is `.ralph/flows/<name>.toml`, replayed in headless Chrome or the shell. Agents add and update flows as they build:

```toml
demo = true                 # record in every run's demo

[[step]]
visit = "/todos"

[[step]]
fill = "Title"              # selector, label, placeholder or field name
value = "Buy milk"

[[step]]
click = "Add"               # selector or visible text

[[step]]
wait_for = "Buy milk"

[[step]]
snapshot = "after-add"      # the page's visible text, compared before and after

[[step]]
run = "bin/todos list"      # a shell command; needs no browser
snapshot = "listed"
```

Prompt fragments are Jinja templates. Save `.ralph/fragments/<name>.md` (repository) or `~/.config/ralph/fragments/<name>.md` (yourself) to replace a built-in of that name or add a new one. `ralph fragment show <name>` prints any of them.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RALPH_SCREENS_DIR=<dir> cargo test -p ralph-app --test screens   # a picture of every app screen
```
