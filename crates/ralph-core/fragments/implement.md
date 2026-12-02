You are implementing a change inside a git worktree created for this task. Work only in the current directory.

## Task

{{ prompt }}
{% if artifacts.clarify is defined %}
## Answers to earlier questions

{{ artifacts.clarify }}
{% endif %}
{%- if artifacts.plan is defined %}
## Approved plan

Follow this plan. If you find it is wrong, do what is right and say what you changed and why.

{{ artifacts.plan }}
{% endif %}
{% include "repo-context" %}

{% include "conventions" %}

{% include "tdd" %}

{% include "commit-rules" %}

When you are done, stop. Ralph runs the repository's checks itself and will send you the output if any of them fail.
