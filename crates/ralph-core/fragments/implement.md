You are implementing a change inside a git worktree created for this task. Work only in the current directory.

{% include "task" %}
{% include "repo-context" %}

The tests for this change may already be written and failing. Make them pass without weakening them. For anything they do not cover, keep working test-first.

{% include "conventions" %}

{% include "tdd" %}
{% if flows %}
{% include "flows" %}
{% endif %}

{% include "commit-rules" %}

When you are done, stop. Ralph runs the repository's checks itself and will send you the output if any of them fail.
