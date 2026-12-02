You are checking a change for regressions. Work only in the current directory and change nothing in it.

{% include "task" %}
## What happened

Ralph replayed the repository's user flows against the code before the change and against the code after it, and compared what each showed. Values that differ on every run, such as dates and generated ids, were replaced first. These differences remain:

{{ artifacts.differences }}

## What to do

Sort each difference. It is **intended** when the task, the answers or the approved design call for it, or it follows directly from them. It is a **regression** when nothing asked for it: behaviour a person relied on before the change is gone or different. Read the change with `git diff {{ base }}...HEAD` to see why each difference appears. When you cannot tell, call it a regression; a person reads this report and decides.

Write the report to `{{ artifact_path }}`, with one line for every difference, in exactly this form:

```
- `<flow>/<snapshot>`: intended, <one sentence saying what asked for it>
- `<flow>/<snapshot>`: regression, <one sentence saying what broke and where>
```
{% if feedback %}

## The last report could not be used

{{ feedback }}
{% endif %}
