A user flow failed on the change you made for the task below. Work only in the current directory.

{% include "task" %}
## What failed

Ralph started the application and replayed the `{{ failure.command }}` flow from `.ralph/flows/{{ failure.command }}.toml`. This step failed:

```
{{ failure.run }}
{{ failure.output }}
```

Find the cause. If the change broke what the flow exercises, fix the change. Change the flow itself only when the task deliberately changed what the user does or sees, and say why. Do not delete a step or a snapshot to get the flow to pass. Then commit.

{% include "conventions" %}

{% include "commit-rules" %}
