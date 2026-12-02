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

Each run is a detached worker process that appends to `.ralph/runs/<id>/events.ndjson` in the repo. The CLI and the app can watch and control the same run at once, and a run outlives whichever one started it.

## Use

```bash
ralph run start "add a thing"   # prints the run id
ralph run watch <id>            # stream events; exit 0 only if the run completed
ralph run list
ralph run show <id>
ralph run cancel <id>
ralph-app [repo]                # desktop app for the same runs
```

`--repo <path>` picks the repository (default: current directory). `--json` prints machine-readable output.

Only the `mock` runner exists so far: `RALPH_RUNNER=mock` (`RALPH_MOCK_LINES`, `RALPH_MOCK_DELAY_MS`).

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
