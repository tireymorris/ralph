# TODO

Open work on Ralph v2, from running AI-3989 through it on TravelJoy (3 December 2026).

## Speed

After the proposal fix, the measured phases on TravelJoy add up to about 13 minutes: proposal 4, plan 3, build and checks 2, result 4. No run has been timed end to end since. Every run now times itself: `ralph --timings` shows where it went.

- **Give the fix-flow agent the try command.** Only the proposal agent gets `try-flow.sh`. A flow that breaks after the build is still debugged by an agent with no way to replay it through Ralph's recorder.
- **Boot each environment once per run.** The result phase starts the base and the change environments twice each. Keep one of each up from the first time it is needed until the run ends.
- **Record only the flows the change touches.** The result phase replays every flow on both the base and the change. For AI-3989 that meant the sign-in and sold-out flows, which the change could not affect.
- **Start the app while the agent reads the code.** The proposal waits for the environment before the agent starts (about 40 seconds on TravelJoy). Start it in the background and hand the agent the command once it is ready.
- **Speed up planning.** Three minutes for a two-line fix. Look at what the plan agent spends them on. `ralph --timings` lists the plan agents' turns and the tool calls they waited longest after.
- **Measure again.** The 24.4 to 4.0 minute proposal result is one run each, on one ticket. Repeat it on a new feature and on a second repository.

## Correctness

- **Drop the base worktree's database when a run stops.** Stopping a run removes its base worktree without running the repository's `cleanup` there. On TravelJoy this left `_w2`, `_w7` and `_w8` databases behind. Discard has the same gap: it runs `cleanup` in the change worktree only.
- **Stop app servers a finished run leaves behind.** Eight `node server.js` processes from finished scratch runs were still listening a day later.
- **Handle mapped tests that cannot pass locally.** The test-mapping agent picked seven TravelJoy feature specs that fail in a Ralph worktree with or without the change, and checks stalled for the full 20-minute limit. Ralph should run mapped tests on the base first and drop the ones that already fail, and should give each test command its own shorter limit. The workaround today is `[[tests]]` entries in the repository's `.ralph/config.toml`.
- **Decide whether the proposal should record on a fresh app.** It now records on the server the agent has been trying flows against. A flow that changes data can leave the app in a different state from the fresh one the result phase records on.
- **Test the pull request body with uploaded videos.** The before and after sections are covered by tests with a mock upload only.

## Demo recording

- **Shorten the sign-in preamble.** The first four seconds of every TravelJoy demo are the sign-in form. Either let a flow mark setup steps that are not filmed, or start filming at the first step after sign-in.
- **Show the pointer in the app's own session film.** `examples/film.rs` records the Ralph window with no pointer or click highlight, so an approval shows only as the screen moving on.
- **Decide what to do with `examples/film.rs`.** It hardcodes the walk through proposal, plan, result and publish, and always declines to publish. Either make it a supported way to record a session or keep it as a scratch tool.

## Documentation

- **README and the Ralph skill:** describe the recorder changes (pointer, smooth scrolling, steady pacing) and the proposal's try command.
- **Flows fragment:** say that Ralph starts the application for the proposal, so agents in other phases do not copy the old habit of starting it themselves.
