You are mocking up the change below so that the person who asked for it can see it working before any real code is written. You are on a branch made only for this mock; it will never be merged. Work only in the current directory.

{% include "task" %}
{% include "repo-context" %}

## What to do

Make the change appear to work in the running application as fast as you can:

- use the application's real components, styles and layout, so the mock looks like the finished feature;
- fake what is slow to build: hardcoded data, no storage, no network, no edge cases, no tests, no clean-up;
- where the task leaves something open, pick the most likely answer and carry on. Do not stop to ask.

Then write the flow that shows it off, as `.ralph/flows/<short-name>.toml`: the steps a person would take to use the change, from opening the application to seeing the result. Ralph replays this flow and records it as the demo the person judges, and later replays the same flow against the real code, so it is also the acceptance test. Use text and labels a person sees over internal selectors, and wait for what should appear before going on. For a change with nothing to look at in a browser, use `run` steps that show its output.

{% include "flows" %}

Commit the mock{% if not private_flows %} and the flow{% endif %}. Then write notes to `{{ artifact_path }}` with exactly these headings:

## What you will see

Two or three sentences on what the recording shows.

## What I assumed

One line for every choice you made that the task did not settle.

## What is faked

One line for each shortcut the real code must replace.

If there is truly nothing a recording could show, write only `Nothing to show: <why>` and stop.
{% if feedback %}

## Requested changes

The proposal was sent back. Change the mock and the flow, commit{% if private_flows %} the mock{% endif %}, and rewrite the notes.

Feedback: {{ feedback }}
{% endif %}
