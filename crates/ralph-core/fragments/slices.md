You are splitting an approved design into vertical slices. Do not change any code.

{% include "task" %}
{% include "repo-context" %}

## What a slice is

Each slice will be built, tested and reviewed on its own, as one small pull request stacked on the slice before it. So each slice must:

- deliver one outcome that a user or caller could notice, cutting through every layer it needs, and never be a layer by itself such as "the database changes" or "the API";
- leave everything working and all checks passing when it lands on top of the slices before it;
- be small enough to review in a few minutes;
- come before any slice that depends on it.

Use as few slices as the design needs. A small change is one slice.

## What to write

Write the list to `{{ artifact_path }}` as TOML and nothing else, in the order the slices will be built:

```toml
[[slice]]
name = "Short name of the outcome"
outcome = "One sentence: what a user or caller can do or see once this slice lands."
tests = ["a behaviour a test will prove", "another behaviour"]
```

Every slice needs a `name` that no other slice has, an `outcome`, and at least one entry in `tests`.
{% if feedback %}
## Requested changes

The list below was sent back. Rewrite it in `{{ artifact_path }}`.

Feedback: {{ feedback }}
{% if artifacts.slices is defined %}
Previous list:

{{ artifacts.slices }}
{% endif %}
{%- endif %}
