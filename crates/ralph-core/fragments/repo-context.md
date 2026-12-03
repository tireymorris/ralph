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
{% endif %}
{%- if profile.tests is defined and profile.tests %}

Tests. Run only the test files you are working on, never the whole suite; Ralph runs the tests for everything a change touches after each step:
{% for runner in profile.tests %}
- {{ runner.name }}: `{{ runner.run }}`
{%- endfor %}
{% elif not profile.commands %}
No check commands are configured; find the project's test command before you start.
{% endif %}
