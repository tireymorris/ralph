## Repository
{% if profile.context_files %}
Read these files before changing anything; they hold this repository's conventions:
{% for file in profile.context_files %}
- {{ file }}
{%- endfor %}
{% endif %}
{%- if profile.commands %}
Commands for this repository:
{% for name, command in profile.commands|items %}
- {{ name }}: `{{ command.run }}`
{%- endfor %}
{% else %}
No check commands are configured; find the project's test command before you start.
{% endif %}
