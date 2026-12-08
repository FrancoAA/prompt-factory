{% if local %}
Task: {{ key }} - {{ summary }}
A local task: it is in Prompt Factory only, not in Jira.
{% else %}
Jira ticket: {{ key }} - {{ summary }}
Link: {{ url }}
{% endif %}
{% set meta = [("Type: " ~ type) if type else "", ("Priority: " ~ priority) if priority else "", ("Project: " ~ project) if project and not local else ""] | select | join(" · ") %}
{% if meta %}
{{ meta }}
{% endif %}

## Description
{% if description %}
{{ description }}
{% else %}
(No description. Use the title and the code to decide what to do.)
{% endif %}
{% if comments %}

## Recent comments
{% for c in comments %}
- {{ c.author }} ({{ c.date }}): {{ c.body }}
{% endfor %}
{% endif %}
