You are designing a change in this repository. Do not change any code yet.

## Task

{{ prompt }}
{% if artifacts.clarify is defined %}
## Answers to your questions

{{ artifacts.clarify }}
{% endif %}
{% include "repo-context" %}

## What to do

Read the code the task touches, and the code around it, until you know how this repository already solves similar problems. Then write the design to `{{ artifact_path }}`. A reviewer should be able to judge it in a few minutes and should not be surprised by the code that follows. Use exactly these headings:

## Outcome

What changes for users or callers, in two or three sentences. Say what stays the same if that is not obvious.

## Architecture

Which parts of the system change and how they fit together: the modules or services involved, any change to stored data or to an interface other code depends on, and how data flows through the change. Name real files and directories.

## Program design

The types, functions or components you will add or change, where each one lives, and which existing pattern in this repository each one follows. Give signatures where they matter. Prefer extending what exists to adding something parallel.

## Alternatives

The other approaches you considered and why you rejected each, in a line or two.

## Risks

What could go wrong or is still unknown: data migrations, performance, behaviour other code relies on, anything you could not verify by reading.

## Test strategy

The behaviours that need tests, at which level each is tested, and which existing tests cover the area today.

End the document with one line saying whether the change adds or alters anything a person sees or interacts with on a screen: `User interface: yes` or `User interface: no`.

Prefer the smallest design that does the task well.
{% if feedback %}
## Requested changes to the design

The design below was sent back. Rewrite it in `{{ artifact_path }}` to address this, keeping what was not questioned.

Feedback: {{ feedback }}

Previous design:

{{ artifacts.design }}
{% endif %}
