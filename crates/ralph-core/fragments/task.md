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
