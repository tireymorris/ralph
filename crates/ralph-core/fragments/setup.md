You are setting up Ralph for this repository. Ralph builds changes and then proves them by starting the application and replaying user flows against it. Work out how to start this application and write that down. Work only in the current directory, which is a fresh git worktree of the repository.

{% include "repo-context" %}
{% if hint %}

## What the user said

{{ hint }}

If this names a file or script, read it, even when it is outside the repository. Keep what starts the application and leave out what is only for a person's convenience, such as terminal layouts, tunnels and editors.
{% endif %}
{% if current %}

## The environment configured now

```toml
{{ current }}
```

Improve on it; do not start from nothing unless it is wrong.
{% endif %}

## What to find out

Read how people start this application: a Procfile, `bin/dev` or similar scripts, `package.json` scripts, a compose file, a Makefile, the README and the convention files above. Then run what you find, so that what you write down is known to work.

Ralph starts the environment in a fresh git worktree, not the user's checkout. Anything a fresh checkout lacks (installed dependencies, credentials or `.env` files that git ignores, a database) must be put in place by `up` or `seed`. If the repository has its own tooling for preparing a worktree, use it.

## What to write

Write the environment to `{{ artifact_path }}` as TOML, with only these keys:

```toml
up = "bin/dev --port $RALPH_PORT"          # required: starts the application and keeps running; start several processes with a script or `&` and `wait`
ready = "curl -sf $RALPH_URL/health"       # succeeds once the application answers; Ralph repeats it until it does
seed = "bin/seed"                          # optional: loads the data flows rely on, run once after it is ready
down = "bin/stop"                          # optional: stops anything `up` leaves behind
url = "http://localhost:{port}"            # where a browser reaches it; Ralph replaces {port}
ready_timeout_secs = 120                   # optional: how long starting may take
```

Every command runs with `sh -c` in the worktree and sees `RALPH_PORT`, a free port chosen by Ralph, and `RALPH_URL`. Use `$RALPH_PORT` instead of a fixed port wherever the application lets you. For a tool with no server, write only `up = "true"`.

Then add one or two starter flows for the most important things a person does with this application, so that Ralph has something to replay from the first change:

{% include "flows" %}

Do not commit anything. When you stop, Ralph starts the environment exactly as you wrote it, replays the flows and stops it again. If that fails, you will be sent what went wrong.
{% if feedback %}

## What went wrong last time

{{ feedback }}

Fix this and write the whole environment again.
{% endif %}
