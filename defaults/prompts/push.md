{% if remote %}
Send this message to the developer thread there with the output schema below, wait for it, and copy its output into your report.

Output schema:
```json
{{ schema }}
```

Message:
-----
{% endif %}
{% if qa == "passed" %}
{% set why = "QA passed for " ~ key ~ "." %}
{% elif qa == "draft" %}
{% set why = "Prompt Factory opens a draft merge request for " ~ key ~ " before QA." %}
{% else %}
{% set why = "Prompt Factory opens a merge request for " ~ key ~ "." %}
{% endif %}
{{ why }}{{ (" The repository is `" ~ repository ~ "`.") if repository else "" }} Push the branch `{{ branch }}` to the repository's remote: `git push -u origin {{ branch }}`. Do not open a merge request; Prompt Factory opens it. Do not change the code. Report `pushed` with the output of `git remote get-url origin` and the branch, or `failed` with the error.
{% if remote %}
-----
{% endif %}
