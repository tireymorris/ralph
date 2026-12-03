# Ralph v2

Ralph is a desktop app that takes a sentence about what to build to a ready-to-submit stack of draft pull requests. An engine in code decides the steps and what counts as passing; coding agents do the parts that need judgment.

v2 is a rebuild in Rust. The v1 Go implementation lives on `main`.

## Install

You need [Rust](https://rustup.rs) 1.90 or newer and git. Then:

```bash
cargo install --locked --git https://github.com/tireymorris/ralph --branch v2 ralph
```

This builds `ralph` into `~/.cargo/bin` (a couple of minutes the first time). Run the same command again to update, and `cargo uninstall ralph` to remove it. If `ralph` is not found afterwards, add `~/.cargo/bin` to your `PATH`.

Ralph drives other tools as it works. Install the ones for the parts you want:

| Tool | Needed for |
|------|------------|
| [Claude Code](https://claude.com/claude-code) (`claude`), signed in | The agents. Or point `runner` at another agent, see Customizing. |
| [GitHub CLI](https://cli.github.com) (`gh`), signed in | Opening the draft pull requests. |
| Chrome or Chromium | Flows that use a browser. |
| `ffmpeg` | The demo video. Without it you still get screenshots and a transcript. |

To try it without spending anything on agents, start it with the built-in mock agent: `RALPH_RUNNER=mock ralph`.

## Use

Run `ralph`. It opens the repository you start it in, or the last one you used; **Open a repository** and the **switch** link under the name pick another. Ralph keeps its state in `.ralph/state/` inside the repository and hides it from git itself.

1. **Set up, once per repository.** Ralph checks its work in your running app, so it has to know how to start it. Press **Set up**: an agent reads the repository, works out how to start the app, starts it, writes a few starter flows and replays them, then shows you what it found. Approve and it is saved to `.ralph/config.toml`. Add a hint first if there is something the repository does not say, like "start it the way bin/dev does". You can skip this; Ralph then builds and tests but cannot check the running app or record a demo.
2. **New change.** Say what to build the way you would to a teammate and press **Start**. The two boxes run it without stopping for approvals, or check in with you after each pull request's worth of work.
3. **Review three things.** A change moves through **Proposal · Plan · Build · Result**, and stops for you three times:
   - **Proposal.** Ralph mocks the change quickly and records it. Watch the recording, read what it assumed and what is faked, and **Approve** or **Request changes** until it is what you want.
   - **Plan.** The plan for the real code, already reviewed by a second agent for code quality, and the small pull requests it will be built as.
   - **Result.** After the build: the demo recorded against the real code, then a tour of the code one stop at a time with the real diffs, ending with what changed on screen.
4. **Publish, or don't.** At the end Ralph shows the pull request titles and descriptions. **Publish** opens them as stacked drafts; **Not now** leaves the branches in your repository.
5. **Steer it.** **Send note** tells a working change something to keep in mind; the agent restarts its step with it. **Follow up** asks a finished change for more or picks a failed or stopped one back up where it left off. **Stop** ends one. **Show details** reveals the live log, slices, flow results and files.

**Settings** has two parts. **Repository** shows how Ralph starts your app, the flows it replays and the checks a change has to pass. **Steps** is everything a change goes through, in order: rename a step, edit its instructions, choose whether it waits for your approval or repeats for each slice, add, remove and reorder steps, and **Save**. Ralph refuses an order that cannot run and says why. **Use the standard steps** puts everything back.

## How a run works

Each run is a detached process with its own git worktree and branch (`ralph/<id>`), so runs never touch your checkout or each other. State lives in `.ralph/state/`, which Ralph keeps out of git.

| Phase | What happens |
|-------|--------------|
| `proposal` | An agent mocks the change the quick way on a throwaway branch and writes a flow that shows it. Ralph records that flow and you approve it or send it back. A change with nothing to show skips this. The flow becomes the acceptance test for the real code. |
| `plan` | An agent plans the code, a second agent reviews the plan for code quality and it is rewritten once if needed, then it is split into small pull requests. You approve it or send it back. |
| `tests` → `red` | Per slice: tests are written first and must fail. |
| `implement` → `checks` | Per slice: the change is made; the repo's format, lint and test commands must pass. |
| `review` → `recheck` | Per slice: an agent reviews the diff, another addresses it, checks run again. |
| `result` | The app is started and every flow in `.ralph/flows` is replayed before and after the change, and the demo is recorded. You get the demo and a **tour** of the code, each stop with the real diff, ending with what changed on screen. |
| `publish` | You approve the titles and descriptions and Ralph pushes each slice branch and opens one stacked draft pull request per slice, or you decline and it finishes without publishing. |

Every slice is its own branch stacked on the one before. With **Don't stop for questions or approvals** ticked, Ralph approves everything except publishing, and fails the change if a possible regression remains.

## Customizing

Agents run through Claude Code by default. `RALPH_RUNNER` or `runner` in the config picks another: one you define under `[runners]`, or `mock`.

Everything here is optional, and Set up and the Steps screen write the common parts for you. Without config Ralph detects commands for Rust, Go, Ruby, Node and Python, reads `CLAUDE.md` and `AGENTS.md`, and runs the steps above. Settings shows what a repository will get.

`.ralph/config.toml`, checked in:

```toml
runner = "mine"                       # default: claude

[runners.mine]                        # any program that reads the prompt on stdin
command = ["my-agent", "--yes"]

[commands]                            # override or add to the detected commands
test = "cargo nextest run"

[context]
files = ["docs/conventions.md"]       # extra files every agent reads

[env]                                 # how to start the app; Set up writes this
up = "bin/dev --port $RALPH_PORT"
ready = "curl -sf $RALPH_URL/health"
seed = "bin/seed"
down = "bin/stop"
url = "http://localhost:{port}"

[[normalise]]                         # values that differ on every run
pattern = 'Order #\d+'
replace = "Order #<id>"

[[pipeline]]                          # the Steps screen writes these; they replace the standard steps
name = "checks"
kind = "gate"                         # ask, agent, prototype, plan, slices, gate, review, verify, demo, publish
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

Agent instructions are Jinja templates. Saving one on the Steps screen writes `.ralph/fragments/<name>.md`; commit it to share it. A file of the same name in `~/.config/ralph/fragments/` applies to every repository you open.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RALPH_SCREENS_DIR=<dir> cargo test -p ralph --test screens   # a picture of every app screen
```
