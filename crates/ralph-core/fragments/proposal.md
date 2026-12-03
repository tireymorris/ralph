You are showing the person who asked for the change below what it is about, in the running application, before any real code is written. You are on a branch made only for this; it will never be merged. Work only in the current directory.

{% include "task" %}
{% include "repo-context" %}

## First decide what kind of change this is

- **A fix**: the application already does this, and does it wrong. The person needs to see the problem as it is today, so that they can confirm it is the one they mean.
- **Something new**: the application does not do this yet. The person needs to see it working.

Decide from the task and from what the application does now. A task that changes how something existing behaves because that behaviour is wrong is a fix; one that adds or redesigns something is new.

## For a fix: show the problem

Change no code. Ralph discards anything you change apart from the flow.

Write the flow that walks to the problem, as `.ralph/flows/<short-name>.toml`: the steps a person takes from opening the application to the place where it goes wrong, ending on a `snapshot` of that place. Ralph records this flow on the code as it is, and the person judges whether it shows the problem. It records the same flow again after the fix and shows the two side by side, so every step must pass both while the problem is there and once it is fixed. Wait for what is on the page either way, such as a heading or a label, and never for the wrong value itself or for the value the fix will give. If the problem only shows with certain data, add that data with the flow's own steps or to the sample data the application starts with.

## For something new: mock it

Make the change appear to work in the running application as fast as you can:

- use the application's real components, styles and layout, so the mock looks like the finished feature;
- fake what is slow to build: hardcoded data, no storage, no network, no edge cases, no tests, no clean-up;
- where the task leaves something open, pick the most likely answer and carry on. Do not stop to ask.

Then write the flow that shows it off, as `.ralph/flows/<short-name>.toml`: the steps a person would take to use the change, from opening the application to seeing the result. Ralph replays this flow and records it as the demo the person judges, and later replays the same flow against the real code, so it is also the acceptance test. Commit the mock.

## The flow

Use text and labels a person sees over internal selectors, and wait for what should appear before going on. For a change with nothing to look at in a browser, use `run` steps that show its output.
{% if try_flow %}

## Trying the flow

Ralph already has the application running from this directory. Write the flow early, then try it:

    {{ try_flow }} .ralph/flows/<short-name>.toml

This replays the flow exactly as Ralph will record it. It prints which steps passed, the step that failed and why, each snapshot's text, and where the picture of the page after each step is; read the last picture when a step fails. When you change the sample data under `.ralph/bin/`, the next try loads it first. Change the flow and try again until every step passes and the snapshot shows what the person should see.

Do not start the application yourself, and do not drive a browser with a script of your own: a click that works in your script can fail in Ralph's recorder and the other way round, so only this command tells you whether the flow works.
{% endif %}

{% include "flows" %}

## The notes

Write notes to `{{ artifact_path }}`. The first line is `Kind: fix` or `Kind: new`, then exactly these headings.

For a fix:

## What you will see

Two or three sentences on where the recording shows the problem and what is wrong there.

## What I assumed

One line for every choice you made that the task did not settle.

## What the fix will change

One line for each thing that will look or behave differently once it is fixed.

For something new:

## What you will see

Two or three sentences on what the recording shows.

## What I assumed

One line for every choice you made that the task did not settle.

## What is faked

One line for each shortcut the real code must replace.

If there is truly nothing a recording could show, write only `Nothing to show: <why>` and stop.
{% if feedback %}

## Requested changes

This was sent back. Decide again what kind of change it is, change the flow, and the mock if there is one, and rewrite the notes.

Feedback: {{ feedback }}
{% endif %}
