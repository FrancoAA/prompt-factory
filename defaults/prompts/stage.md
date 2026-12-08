{{ prompt }}
{% if not prompt_names_ticket %}

Card: {{ key }} — {{ summary }} ({{ url }})
{% endif %}
{% if has_mr %}

## The merge request
- !{{ mr.iid }}: {{ mr.title }} ({{ mr.url }})
- Project: {{ mr.project }}
{% if mr.author %}
- Author: {{ mr.author }}
{% endif %}
{% if mr.source_branch %}
- From `{{ mr.source_branch }}` into `{{ mr.target_branch }}`
{% endif %}
- State: {{ mr.state }}{{ (", pipeline " ~ mr.pipeline) if mr.pipeline else "" }}
{% endif %}

## Where you work
{% if workspace == "none" %}
Work without a repository. Do not create or change files.
{% elif workspace == "repository" %}
You are in the repository of the T3 Code project "{{ project }}". Read the code, and run commands that change nothing. Do not change files, commit or push.
{% elif workspace == "branch" %}
You work on the new branch `{{ branch }}` in its own worktree of "{{ project }}". Commit your changes on it. Do not push and do not open a merge request.
{% elif workspace == "mergeRequest" %}
{% if not project %}
No T3 Code project has the repository `{{ mr.project }}`. Clone it in your folder, then get the code of merge request !{{ mr.iid }}:

```
git clone {{ mr.clone_url }} mr-{{ mr.iid }}
cd mr-{{ mr.iid }}
git fetch origin refs/merge-requests/{{ mr.iid }}/head
git checkout -B mr-{{ mr.iid }} FETCH_HEAD
```

If the HTTPS clone asks for a password, use the SSH URL that your other clones of this GitLab use.

{% else %}
You work in a new worktree of "{{ project }}" on the branch `{{ branch }}`. It starts on the default branch. First get the code of merge request !{{ mr.iid }}:

```
git fetch origin refs/merge-requests/{{ mr.iid }}/head
git reset --hard FETCH_HEAD
```

{% endif %}
The merge request goes from `{{ mr.source_branch }}` into `{{ mr.target }}`. Its change: `git fetch origin {{ mr.target }}`, then `git diff origin/{{ mr.target }}...HEAD`. Push only when the prompt asks you to, with `git push origin HEAD:{{ mr.source_branch }}`.
{% else %}
Work in the worktree of the ticket's implementation agent:
{% for w in work %}
- {{ w.label }}: {{ w.value }}
{% endfor %}
{% endif %}
{% if earlier %}

## Earlier stages on this card
{% for e in earlier %}
- {{ e.name }}{{ (" (" ~ e.outcome ~ ")") if e.outcome else "" }}: {{ e.summary }}
{% if e.fields %}
  Fields: {{ e.fields }}
{% endif %}
{% endfor %}
{% endif %}
{% if answers %}

{{ answers }}
{% endif %}

## Report
When you finish, give what you did and the result in `summary`, and choose `outcome`:
{% for o in outcomes %}
- `{{ o.name }}`{{ (": " ~ o.when) if o.when else "" }}
{% endfor %}
{% if has_fields %}
Also fill each field of the output schema. Its description says what goes in it.
{% endif %}
