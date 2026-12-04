# Ralph v2

Ralph is a desktop app that takes a sentence about what to build to a ready-to-submit stack of draft pull requests. The steps and what counts as passing are fixed in code; coding agents do the parts that need judgment.

v2 is a rebuild in Rust. The v1 Go implementation lives on `main`.

## Install

You need [Rust](https://rustup.rs) 1.90 or newer and git. Then:

```bash
cargo install --locked --git https://github.com/tireymorris/ralph --branch v2 ralph
```

To install the checkout you already have, from that directory:

```bash
./install.sh
```

Either way this builds `ralph` into `~/.cargo/bin` (a couple of minutes the first time). Run the same command again to update, and `cargo uninstall ralph` to remove it. If `ralph` is not found afterwards, add `~/.cargo/bin` to your `PATH`.

Ralph drives other tools as it works. Install the ones for the parts you want:

| Tool | Needed for |
|------|------------|
| [Claude Code](https://claude.com/claude-code) (`claude`), signed in, or [Pi](https://github.com/badlogic/pi-mono) (`pi`) | The agents. Or point `runner` at another agent, see Customizing. |
| [GitHub CLI](https://cli.github.com) (`gh`), signed in | Opening the draft pull requests. |
| Chrome or Chromium | Flows that use a browser. |
| `ffmpeg` | The demo video. Without it you still get screenshots and a transcript. |

To try it without spending anything on agents, start it with the built-in mock agent: `RALPH_RUNNER=mock ralph`.

## Use

Run `ralph`. It opens the repository you start it in, or the last one you used; **Open a repository**, or the repository name in the sidebar, picks another. Ralph keeps everything it writes in `.ralph/` inside the repository and hides that folder from git itself, so nothing of Ralph's lands in your pull requests.

1. **Set up, once per repository.** Ralph checks its work in your running app, so it has to know how to start it. Press **Set up**: an agent reads the repository, works out how to start the app, starts it, writes a few starter flows and replays them, then shows you what it found. Approve and it is saved to `.ralph/config.toml`, `.ralph/bin` and `.ralph/flows`. Add a hint first if there is something the repository does not say, like "start it the way bin/dev does". You can skip this; Ralph then builds and tests but cannot check the running app or record a demo.
2. **New change.** Say what to change the way you would to a teammate and press **Start**. The two boxes run it without stopping for your approval, or pause after each pull request.
3. **Review three things.** A change moves through **Proposal · Plan · Build · Result**, and stops for you three times:
   - **Proposal.** Ralph decides whether you asked for a fix or for something new. For a fix it changes no code and records the problem in your app as it is today: **That's the problem** or **Request changes**. For something new it mocks the change quickly and records that: **Looks right** or **Request changes** until it is what you meant.
   - **Plan.** The plan for the real code, already reviewed by a second agent, and the small pull requests it will be built as. **Approve and build** starts the build.
   - **Result.** The same recording before and after the change, side by side, then a tour of the code one stop at a time with the real diffs, ending with what changed on screen.
4. **Publish, or don't.** Ralph shows the pull request titles and descriptions. **Open pull requests** opens them as stacked drafts; **Not now** leaves the branches in your repository.
5. **Steer it.** While a change is working, type a note and **Send** it; the agent restarts its step with it. **Follow up** asks a finished change for more, or picks a failed or stopped one back up where it left off. **Stop** ends one, and **Discard** removes a finished one with its worktree and branches. **Show activity** reveals the live log, the build, flow results and files.

Click any screenshot, or press **Full view**, and the recording fills the window: ← and → step through it, space plays it, esc closes it, and **Open the video** hands the recording to your video player.

**Settings** shows how Ralph starts your app, the flows it replays and the checks a change has to pass. **Instructions** is the wording Ralph gives its agents at each step; edit one and **Save**, or **Restore Ralph's wording** to put it back.

## How a run works

Each run is a detached process with its own git worktree and branch (`ralph/<id>`), so runs never touch your checkout or each other. State lives in `.ralph/state/`.

| Phase | What happens |
|-------|--------------|
| `proposal` | An agent decides whether the task is a fix or something new and writes a flow that shows it. For a fix it changes no code (Ralph undoes any it does) and the flow is recorded on the code as it is. For something new it mocks the change the quick way on a throwaway branch and the flow is recorded on the mock. You approve the recording or send it back. A change with nothing to show skips this. The flow becomes the acceptance test for the real code. |
| `plan` | An agent plans the code, a second agent reviews the plan for code quality and it is rewritten once if needed, then it is split into small pull requests. You approve it or send it back. |
| `tests` → `red` | Per slice: tests are written first, and the test files just written must fail. |
| `implement` → `checks` | Per slice: the change is made; format and lint must pass, and so must the tests the change wrote and the existing tests an agent finds that exercise it. |
| `review` → `recheck` | Per slice: an agent reviews the diff, another addresses it, checks run again. |
| `result` | The app is started and every flow in `.ralph/flows` is replayed before and after the change, and the demo flows are recorded on both. You get the demo before and after, side by side, and a **tour** of the code, each stop with the real diff, ending with what changed on screen. |
| `publish` | You approve the titles and descriptions and Ralph pushes each slice branch and opens one stacked draft pull request per slice, the last with the demo from before and after the change, or you decline and it finishes without publishing. |

**Where the time goes.** Every run times what it does: each agent, check, start of the app, flow replay, video and upload, and each wait for your approval. When a run ends it says so in the activity log (`took 9m 12s of work and 3m 40s waiting for you: proposal 4m 01s, plan 2m 58s, ...`). For the whole picture, in the repository:

```bash
ralph --timings          # the newest change; `ralph --timings <id>` for another, `ralph --timings all` for one line each
```

That prints one row per step, split into agents, checks, environment, flows, video and publishing, with what is left over as Other (Ralph's own git and file work) and the time spent waiting for you kept apart. Below it, each agent with its runs, turns, cost and tokens (Claude Code reports these; other runners show time only) and the tool calls it waited longest after, then the slowest single pieces of work. The time after a tool call runs until the agent's next line of output, so it includes the model reading the result. The raw numbers are one JSON object per line in `.ralph/state/runs/<id>/timings.ndjson`, next to `events.ndjson`.

Every slice is its own branch stacked on the one before. With **Run without stopping for my approval** ticked, Ralph approves everything except publishing, and fails the change if a possible regression remains.

## Customizing

Agents run through Pi by default. `RALPH_RUNNER` or `runner` in the config picks another built-in (`claude` or `mock`), or one you define under `[runners]`. The Pi runner invokes `pi --print --no-session` and sends each prompt on stdin.

Everything here is optional, and Set up writes the common parts for you. Without config Ralph detects commands for Rust, Go, Ruby, Node and Python and reads `CLAUDE.md` and `AGENTS.md`. Settings shows what a repository will get. The steps themselves are fixed; what you change is the wording each agent gets, on the Instructions screen.

`.ralph/config.toml`:

```toml
runner = "mine"                       # default: pi

[runners.mine]                        # any program that reads the prompt on stdin
command = ["my-agent", "--yes"]

[commands]                            # override or add to the detected commands
lint = "bin/lint --quiet {files: **/*.rb}"   # {files} is replaced by the files a change touched

[checks]
timeout_secs = 1200                   # a check still running after this is stopped and counts as failing

[[tests]]                             # how to run the tests Ralph names; Set up writes what detection misses
name = "rspec"
files = ["spec/**/*_spec.rb"]
run = "bundle exec rspec {files}"     # or {dirs} for a runner that tests a folder or package at a time
at = "bundle exec rspec {lines}"      # optional: run only the tests at `file:line` places

[context]
files = ["docs/conventions.md"]       # extra files every agent reads

[env]                                 # how to start the app; Set up writes this
prepare = "sh .ralph/bin/prepare.sh"  # makes a fresh worktree usable: dependencies, its own database
up = "sh .ralph/bin/up.sh"
ready = "curl -sf $RALPH_URL/health"
seed = "sh .ralph/bin/seed.sh"
down = "sh .ralph/bin/down.sh"
cleanup = "sh .ralph/bin/cleanup.sh"  # removes what prepare created outside the worktree
url = "http://localhost:{port}"

[[normalise]]                         # values that differ on every run
pattern = 'Order #\d+'
replace = "Order #<id>"

[publish]
remote = "upstream"                   # default: origin
```

Scripts those commands call live in `.ralph/bin/`. Ralph copies that folder into every worktree it works in, a change can extend it (new sample data, say), and what a change adds is copied back to your checkout when it finishes. If the app will not start for a change, an agent repairs the scripts and Ralph tries again. Checks see `RALPH_BASE`, the commit the change started from.

**Which tests run.** With a test runner, Ralph never runs the whole suite. Before a slice's code is written it runs the test files that slice just wrote, and they must fail. A runner with `at` runs only the places the slice wrote: Ralph takes the non-blank lines it added to each existing test file from the diff and gives them as `file:line` in place of `{lines}`, so two new examples in a long spec file do not run the whole file. A new test file, one that only lost lines, one with more than 40 changed lines, and any runner without `at` run whole. The detected RSpec runner and Minitest under `bin/rails` have `at`; Vitest is left out because it matches only the line a test starts on. After each later step it runs every test file the change wrote or edited, plus the existing tests that exercise the code it touched. Those are found for each change by a separate agent, not the one writing the code: it follows the diff out to its callers and lists the tests that reach them at every level, from unit to end-to-end, with a reason for each. Ralph keeps only listed files that exist and that a runner can run, caps the list at 30, shows it in the activity log, and asks again at a later step if the code has changed since. That agent and the reviewer only read: anything they change in the code is undone. A slice that changes code without adding or changing a test file is sent back for one. A runner that works a folder or package at a time takes `{dirs}` instead of `{files}`, or with `near = "Cargo.toml"` the nearest package above each file. RSpec, Minitest, Cargo, Go, Vitest, Jest and pytest are detected; for anything else Set up writes a `[[tests]]` entry and tries it on one real test file. The activity log says so when a change ran no test at all. Agents are told the same rule, so nobody runs the suite by hand. The whole suite is CI's job. A repository whose tests cannot be run a file at a time sets `[commands] test` instead, and Ralph runs that as it is.

A flow is `.ralph/flows/<name>.toml`, replayed in headless Chrome or the shell. Agents add and update flows as they build, and Ralph copies them back to your checkout when a change finishes:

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

Agent instructions are Jinja templates. Saving one on the Instructions screen writes `.ralph/fragments/<name>.md`. To share anything under `.ralph/` with your team, add it to git yourself with `git add -f`. A file of the same name in `~/.config/ralph/fragments/` applies to every repository you open.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RALPH_SCREENS_DIR=<dir> cargo test -p ralph --test screens   # a picture of every app screen
```
