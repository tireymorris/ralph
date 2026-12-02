{% if failure %}
A user flow failed on the change you made for the task below. Work only in the current directory.
{% else %}
Replaying the user flows showed differences between the code before your change and the code after it, and they were sent back to you. Work only in the current directory.
{% endif %}

{% include "task" %}
{% if failure %}
## What failed

Ralph started the application and replayed the `{{ failure.command }}` flow from `.ralph/flows/{{ failure.command }}.toml`. This step failed:

```
{{ failure.run }}
{{ failure.output }}
```

Find the cause. If the change broke what the flow exercises, fix the change. Change the flow itself only when the task deliberately changed what the user does or sees, and say why. Do not delete a step or a snapshot to get the flow to pass. Then commit.
{% else %}
## The differences

{{ artifacts.differences }}
{% if artifacts.verification %}

How they were sorted:

{{ artifacts.verification }}
{% endif %}
{% if feedback %}

## What the reviewer said

{{ feedback }}
{% endif %}

Remove every difference that the task did not ask for{% if feedback %}, following what the reviewer said{% endif %}, by fixing the change, test-first where a test can show it. Do not edit a flow or drop a snapshot to hide a difference. Then commit. Ralph replays the flows again afterwards.
{% endif %}

{% include "conventions" %}

{% include "commit-rules" %}
