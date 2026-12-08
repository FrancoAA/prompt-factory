{{ prompt }}
{% if not prompt_names_ticket %}

Jira ticket: {{ key }} — {{ summary }} ({{ url }})
{% endif %}
{% if work %}

## Where the ticket's work is
{% for w in work %}
- {{ w.label }}: {{ w.value }}
{% endfor %}
Work in that worktree (or on that branch) when the task is about the code.
{% endif %}
{% if answers %}

{{ answers }}
{% endif %}
{% if readiness %}

{% include "readiness" %}

{% endif %}

## Report
When you finish, return what you did and the result in `summary`.
