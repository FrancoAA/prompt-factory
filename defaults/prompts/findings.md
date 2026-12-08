QA checked {{ key }} and found problems (round {{ round }}).
{% if summary %}
QA summary: {{ summary }}
{% endif %}

{% with items = findings, with_reply = false %}
{% include "findings-list" %}
{% endwith %}

For each finding, do one of these:
- Fix it.
- If it is outside the ticket, not possible from the repository, or not true, do not change the code for it. Reply `wont_fix` with the reason. QA and the user read your reason.

Run the tests, then commit the fixes on branch `{{ branch }}`.{{ " Then push the branch: its merge request is open. If the remote branch has commits that you do not have (for example, a rebase in GitLab), run `git pull --rebase` first, then push." if push else "" }} Report `done` with one reply for each finding in `replies`, or `needs_input` with your question.
