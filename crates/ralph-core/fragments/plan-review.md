You are reviewing a plan before any code is written. Do not change any code.

{% include "task" %}
{% include "repo-context" %}

## What to do

Judge the plan above on code quality only, against how this repository is actually written. Read the code it touches. Look for: logic put in the wrong place, a new abstraction where an existing one fits, more moving parts than the change needs, names that do not match their neighbours, tests at the wrong level, and anything the code that follows would be asked to redo in review.

Write what must change to `{{ artifact_path }}`, one line each:

```
- <what to change in the plan, and why>
```

Only list what matters. If the plan is good as it stands, write an empty file.
