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
{%- if artifacts.slices is defined %}
## Slices

Build the change as these slices, in this order, finishing and committing each before starting the next.

{{ artifacts.slices }}
{% endif %}
