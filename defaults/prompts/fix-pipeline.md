The pipeline of merge request !{{ iid }} for {{ key }} failed ({{ url }}). The branch is `{{ branch }}`.
{% if not jobs %}
Prompt Factory could not read the failed jobs. Find them in GitLab, or run the project's checks (lint, types, tests, build) to find the failure.
{% else %}

## Failed jobs
{% for j in jobs %}
- {{ j.name }} (stage {{ j.stage }}): {{ j.url }}
{% if j.log %}
  The end of its log:
```
{{ j.log }}
```
{% endif %}
{% endfor %}
{% endif %}

Find the cause and fix it on branch `{{ branch }}`. Change only what makes the pipeline fail. If a job fails for a cause outside the code (the runner, the network, a service that was down), do not change the code: report `done` and say so in `summary`.
Run the same checks on your machine. Commit the fix, then push the branch. If the remote branch has commits that you do not have, run `git pull --rebase` first. Report `done` with a short summary, or `needs_input` with your question. Leave `replies` empty.
