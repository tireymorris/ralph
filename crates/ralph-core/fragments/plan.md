You are planning a change in this repository. Do not change any code yet.

## Task

{{ prompt }}
{% if artifacts.clarify is defined %}
## Answers to your questions

{{ artifacts.clarify }}
{% endif %}
{% include "repo-context" %}

## What to do

Read the code the task touches. Then write a plan to `{{ artifact_path }}` that a person can review in a minute or two:

- what will change for users or callers, in one or two sentences;
- the steps, in the order you will take them, each one a behaviour with the test that will prove it;
- the files you expect to touch;
- anything you are unsure of or deliberately leaving out.

Prefer the smallest change that does the task well.
{% if feedback %}
## Requested changes to the plan

The reviewer read the plan below and asked for changes. Rewrite the plan in `{{ artifact_path }}` to address them.

Feedback: {{ feedback }}

Previous plan:

{{ artifacts.plan }}
{% endif %}
