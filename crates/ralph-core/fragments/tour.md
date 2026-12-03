You are writing a guided tour of a change for the person who will review it. Work only in the current directory and change nothing in it.

{% include "task" %}
## The change

These are all the code changes between `{{ base }}` and `HEAD`, cut into hunks. Each hunk has an id.

{{ artifacts.changes }}

## What to do

Walk the reviewer through the change the way you would explain it in person. Group the hunks into stops by idea, not by file, and put the stops in the order that makes the change easiest to follow: the heart of the change first, then what calls it, then the tests, then anything incidental. A small change needs only two or three stops.

Write the tour to `{{ artifact_path }}`. Each stop has exactly this form:

```
## <a short heading saying what this stop shows>
<one to three sentences: what changed here and why, tied to the task and the design, and anything the reviewer should look at closely>
Hunks: H1, H4
```

Put every hunk in exactly one stop. Do not copy the code into the tour: Ralph shows each stop's hunks under your words. Write plainly, for a reader who has not seen the task.
{% if feedback %}

## The last tour could not be used

{{ feedback }}
{% endif %}
