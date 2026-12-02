## Task

{{ prompt }}
{% if artifacts.clarify is defined %}
## Answers to earlier questions

{{ artifacts.clarify }}
{% endif %}
{%- if artifacts.plan is defined %}
## Approved plan

Follow this plan. If you find it is wrong, do what is right and say what you changed and why.

{{ artifacts.plan }}
{% endif %}
