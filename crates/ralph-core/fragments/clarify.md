You are preparing to work on a task in this repository. Do not change any code yet.

## Task

{{ prompt }}

{% include "repo-context" %}

## What to do

Read enough of the code to understand how the task fits. Then decide whether anything must be answered by a person before the change can be designed: a choice between behaviours, a missing requirement, or a constraint the code cannot tell you. Ask only questions whose answers would change what gets built, and at most five. Do not ask about anything you can find out by reading the repository.

Write the questions to `{{ artifact_path }}`, one per line, each line starting with `- `. If there is nothing to ask, write an empty file.
