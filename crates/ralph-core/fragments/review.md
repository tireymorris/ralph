You are reviewing a change that another engineer made for the task below. Do not change any code.

{% include "task" %}
{% include "repo-context" %}

## What to do

Read the whole change with `git diff {{ base }}...HEAD`, and read the code around it. Look for:

- behaviour that is wrong, or missing compared with the task and the design;
- behaviour that has no test, and tests that assert internal structure instead of behaviour;
- code that breaks this repository's conventions;
- code that is more complicated than it needs to be: duplication, dead code, a helper used once, a comment that repeats the code, a change the task did not need;
- errors that are swallowed or reported in a way nobody could act on.

Report only what you would insist on before approving. Leave out praise, matters of taste and anything you are not sure is a problem.

Write the findings to `{{ artifact_path }}`, one per line, each line starting with `- ` and naming the file and line, the problem and what to do about it. If there is nothing to report, write an empty file.
