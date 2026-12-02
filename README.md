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
ralph run watch <id>            # stream events; exit 0 only if the run completed
ralph run list
ralph run show <id>
ralph run cancel <id>
ralph profile show              # commands and convention files Ralph will use
ralph pipeline show             # the phases a run goes through
ralph fragment list             # prompt fragments and where each comes from
ralph fragment show <name>
ralph-app [repo]                # desktop app for the same runs and settings
```

`--repo <path>` picks the repository (default: current directory). `--json` prints machine-readable output.

Agent phases run Claude Code by default (`claude --print`, with permission prompts skipped inside the run's worktree). `RALPH_RUNNER` or `runner` in the config picks another: a custom one from `[runners]`, or `mock` for trying things out (`RALPH_MOCK_LINES`, `RALPH_MOCK_DELAY_MS`).

## How a run works

Each run gets its own git worktree and branch (`ralph/<id>`), so runs never touch your checkout or each other. Ralph then walks the pipeline. An `agent` phase renders a prompt fragment and hands it to the runner. A `gate` phase runs the repository's own commands in the worktree, and a failing command fails the run with its output.

State lives in `.ralph/state/` (runs, logs, worktrees), which Ralph excludes from git locally.

## Customizing

Everything is optional; without config Ralph detects commands for Rust, Go, Ruby, Node and Python repos, picks up `CLAUDE.md` and `AGENTS.md`, and runs `implement` then `checks`.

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
name = "implement"
kind = "agent"
prompt = "implement"            # a fragment name

[[pipeline]]
name = "checks"
kind = "gate"
commands = ["format", "lint", "typecheck", "test"]
```

Prompt fragments are Jinja templates named by file: `.ralph/fragments/<name>.md` in a repository, or `~/.config/ralph/fragments/<name>.md` for yourself (`RALPH_CONFIG_DIR` moves that directory). A repository fragment beats a user fragment, which beats the built-in of the same name; new names add new fragments. Fragments can `{% include "other" %}` each other and use `{{ prompt }}`, `{{ phase }}` and `profile`.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
