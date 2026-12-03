Find the existing tests that exercise the code a change touched, so that Ralph can run them. You are not the one who made the change, and you change nothing: do not edit, create or delete any file in the repository.

{% include "task" %}
## What the change touched

{% for file in changed %}
- {{ file }}
{%- endfor %}

See exactly what changed with `git diff {{ base }}`.

## What to find

Ralph already runs the test files the change itself wrote or edited. Find the other tests, already in the repository, that would fail if this change broke something:

- Start from what changed, not from file names: the functions, classes, components, routes, templates, queries and configuration in the diff.
- Follow each one outwards to what calls it, renders it, inherits from it or reads what it writes, and then to the tests that reach those callers.
- Look at every level the repository tests at: tests of the unit itself, tests that go through it from further out (a request, an integration, a job, a command) and tests that drive the whole application (a browser or end-to-end test).
- Include a slow test only when it really goes through the changed behaviour. Leave out a test that merely loads the same file, shares a helper, or sits in the same folder.

Search the code to do this: read the tests you pick far enough to be sure they reach the changed code. Do not run the tests.

These are the test files Ralph can run:
{% for runner in profile.tests %}
- {{ runner.name }}: files matching {{ runner.files|join(", ") }}
{%- endfor %}

## What to write

Write to `{{ artifact_path }}` a list with one test file on each line, the ones most likely to catch a mistake first, and at most {{ limit }}:

```
- path/from/the/top/of/the/repository_test.ext: what in this change it exercises, in a few words
```

Write whole files, not single tests in them, and only files that exist. If no existing test reaches the change, write a single sentence saying so and no list.
