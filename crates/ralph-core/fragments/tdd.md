## Test-driven development

Work in small cycles, one behaviour at a time:

1. Write one failing test for the next behaviour, using the project's existing test framework. Run it and confirm it fails because the behaviour is missing, not because of a typo or a setup error.
2. Write the least code that makes it pass. Run the new test and the tests around the code you touched.
3. Refactor while the tests stay green.

Tests assert behaviour that users or callers depend on, not internal structure.
