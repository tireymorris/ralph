Ralph could not {{ step }} for this change. Fix how that is done so that it works. Work only in the current directory, which is this change's git worktree.

{% include "repo-context" %}

## How Ralph starts it

```toml
{{ environment }}
```

`prepare` runs once in a worktree before anything else and `cleanup` when Ralph is finished with it; `up`, `ready`, `seed` and `down` run each time the application is started there. Every command runs with `sh -c` in the worktree, and the last four see `RALPH_PORT`, a free port chosen by Ralph, and `RALPH_URL`. Ralph does this before the change and after it, each in its own worktree, sometimes at the same time.

## What went wrong


```
{{ problem }}
```

## What to do

Find the cause and fix it in the scripts under `.ralph/bin/`. Ralph copies that folder into every worktree it starts the application in, and keeps your fix for later changes. You cannot change the commands above, only what the scripts they call do.

- Make the fix hold next time too: if the cause is something left behind by an earlier run, such as a port, a file or a database that already exists, make the scripts cope with it instead of clearing it once by hand.
- Do not delete or drop anything this change did not create. If only that would fix it, stop and say so.
- Do not change the application's own code to make it start, and do not commit anything.
- Run it yourself the way Ralph does to see that it works, then stop what you started.

Say in a sentence or two what was wrong and what you changed.
