You are writing the tests for a change inside a git worktree created for this task. Work only in the current directory. Do not implement the change yet.

{% include "task" %}
{% include "repo-context" %}

## What to do

Write the tests that will prove the change works, using the project's existing test framework and the style of the tests already there. Each test asserts one behaviour that users or callers depend on, not internal structure.

The tests must fail now, and for the right reason: the behaviour is missing. A failure from a typo, a bad import in the test itself or broken setup does not count. Add only what the tests need in order to load, such as an empty function or type, and nothing that makes them pass. Run the tests and confirm how they fail.

Commit the tests. Ralph then runs the test files you wrote or edited, and only those, and expects them to fail. Where the test runner can run single tests, it runs only the lines you added to a file that already had tests.

If nothing in this task can be tested, for example a change to documentation only, change nothing and say why.

{% include "commit-rules" %}
