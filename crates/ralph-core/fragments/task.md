## Task

{{ prompt }}
{% if artifacts.clarify is defined %}
## Answers to earlier questions

{{ artifacts.clarify }}
{% endif %}
{%- if artifacts.design is defined %}
## Approved design

Follow this design. If you find it is wrong, do what is right and say what you changed and why.

{{ artifacts.design }}
{% endif %}
{%- if artifacts.prototype is defined and phase != "prototype" and phase != "proposal" %}
## Approved proposal

A quick mock of this change was shown and approved. Build the real thing to look and behave the same, with real data and proper tests. Read the mock's code for reference, but do not merge it or copy it wholesale: it took shortcuts. If the notes name a flow in `.ralph/flows`, it is the acceptance test: the real code must make it pass, and you may change the flow only where the mock's markup had to change.

{{ artifacts.prototype }}
{% endif %}
{%- if slice %}
## Your slice

The change is being built as {{ slice.total }} slices, each on its own branch stacked on the one before. You are working on slice {{ slice.index }} of {{ slice.total }}, and only on that slice. Earlier slices are already built and committed; do not build later ones.

{{ slice.name }}: {{ slice.outcome }}

Behaviours the tests for this slice must prove:
{% for test in slice.tests %}
- {{ test }}
{%- endfor %}

All slices, for context:

{{ artifacts.slices }}
{% if slice.feedback %}
## Feedback on this slice

A reviewer looked at this slice as built and asked for changes. Make them.

{{ slice.feedback }}
{% endif %}
{%- elif artifacts.slices is defined %}
## Slices

Build the change as these slices, in this order, finishing and committing each before starting the next.

{{ artifacts.slices }}
{% endif %}
