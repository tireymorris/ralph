## User flows

This repository keeps user flows in `.ralph/flows/<name>.toml`. Ralph starts the application and replays every flow after the change is built, so a flow is how a change proves that a person can still do what they could before, and can now do what the task adds.

When this change adds or alters something a person does or sees, add a flow for it or update the one that covers it. Do not write flows for behaviour the tests already prove and no person sees. A flow is a list of steps:

```toml
[[step]]
visit = "/todos"          # a path in the running application

[[step]]
fill = "Title"            # a CSS selector, a label, a placeholder or a field name
value = "Buy milk"

[[step]]
click = "Add"             # a CSS selector or the visible text

[[step]]
wait_for = "Buy milk"     # a CSS selector or text on the page
timeout_secs = 10

[[step]]
snapshot = "after-add"    # keeps the visible text, here of one element
selector = "main"

[[step]]
run = "bin/todos list"    # a shell command; fails the flow when it exits with an error
snapshot = "listed"       # optional: keeps the command's output
```

Snapshot what a person would check, after waiting for it to appear. Commands see `RALPH_URL` and `RALPH_PORT` when the repository configures an environment.

When a flow needs data the application does not start with, add it to the seed script under `.ralph/bin/`, at an address that stays the same on every start, instead of creating it by hand. Ralph starts the application before and after the change with that same seed, so both sides show the same data. Only add to the seed; other flows rely on what is already there.

Ralph keeps `.ralph/` out of git and carries flows and the scripts in `.ralph/bin/` from one change to the next itself. Write them there, but never commit them and never `git add -f` them.
