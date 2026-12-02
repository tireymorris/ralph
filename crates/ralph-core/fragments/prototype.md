You are building a throwaway prototype of the user interface for the task below, so that a person can see and judge it before the real work starts. You are on a branch made only for the prototype; it will never be merged. Work only in the current directory.

{% include "task" %}
{% include "repo-context" %}

## What to do

Build the screens and interactions the design describes, as they would appear in this application:

- use the application's real components, styles and layout, so that the prototype looks like the finished feature;
- use hardcoded sample data in place of real data, storage and network calls;
- cover the main path and the states a reviewer needs to see, such as empty, loading and error;
- take shortcuts everywhere else: no tests, no edge cases, no clean-up.

Then capture it. If you can run the application or render the screens, save a screenshot of each screen or state as a PNG in `{{ prototype_dir }}`, named for what it shows. If you cannot take screenshots, say so in the notes.

Commit the prototype. Then write notes to `{{ artifact_path }}`: what each screen shows and how it behaves, how to run and see the prototype on this branch, and what is faked.
{% if feedback %}
## Requested changes

The prototype was sent back. Change it, replace the screenshots, and rewrite the notes.

Feedback: {{ feedback }}
{% endif %}
