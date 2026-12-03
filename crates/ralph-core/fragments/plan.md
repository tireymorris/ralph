You are planning the code for the change below. Do not change any code yet.

{% include "task" %}
{% include "repo-context" %}

## What to do

Read the code the task touches, and the code around it, until you know how this repository already solves similar problems. Then write the plan to `{{ artifact_path }}`. A reviewer who cares about code quality should be able to judge it in a few minutes and should not be surprised by the code that follows. Keep it as short as the change allows, under these headings:

## Approach

Which files, types and functions change or are added, where each one lives, and which existing pattern in this repository each follows. Give signatures where they matter. Prefer extending what exists to adding something parallel, and the simplest shape that does the job.

## Risks

What could break or surprise, and what you will do about it. Say "none" if there are none.

## Tests

What the tests will prove and at which level, using the repository's own test tools.
{% if feedback %}

## Requested changes

The plan below was sent back. Rewrite it in `{{ artifact_path }}`.

Feedback: {{ feedback }}
{% if artifacts.design is defined %}

Previous plan:

{{ artifacts.design }}
{% endif %}
{%- endif %}
