Write a Prompt Factory board file for the user. Do not change files, and do not run commands: write the file only.

# The user's description

{{ description }}

# What Prompt Factory knows

{% if not jira %}
Jira is not connected: write `"jql": ""`, and leave `statuses` and `noLane` empty.
{% elif statuses %}
Jira is connected. The statuses of {{ projects }} (use only these names, in lower case):
{% for s in statuses %}
- {{ s.name }} (category: {{ s.category }})
{% endfor %}
{% else %}
Jira is connected, but Prompt Factory could not read the statuses of {{ projects }}. Leave `statuses` and `noLane` empty, and say so in `assumptions`.
{% endif %}

{% if gitlab %}
GitLab is connected: sources and merge request effects work.
{% else %}
GitLab is not connected. Add a GitLab source only when the user asks for merge requests, and say in `assumptions` that GitLab must be connected.
{% endif %}

The user's boards now: {{ boards | join(", ") }}. Give the new board a different name.
{% if actions %}

The user's custom actions. A lane step can use one by its id; then copy it into the file's `actions` unchanged:
{% for a in actions %}
- `{{ a.id }}`: {{ a.name }} ({{ a.kind }})
{% endfor %}
{% endif %}

# Your answer

- `board`: the whole board file as JSON text (`{"promptFactory": "board", "version": 1, "board": {...}, "actions": [...]}`).
- `summary`: two or three sentences for the user: the lanes and what happens in them.
- `assumptions`: each choice that the description did not make for you, in one short sentence. Empty when there is none.
The user reads `summary` and `assumptions` in the app: use the names that the app shows (lane, stage and status names; "no lane"), never the field names of the file.

# The board guide

{{ guide }}
