{% if round > 1 and findings %}
## This is QA round {{ round }}
The last round found these problems. The developer's reply, or the user's decision, is under each one.
{% with items = findings, with_reply = true %}
{% include "findings-list" %}
{% endwith %}

Do not do a full review again. In this round, these two checks replace the full list of checks below. Do them in this order:
1. Each finding above that the user did not dismiss. Is it fixed? Accept a "won't fix" reason, unless you have new evidence that the ticket needs the change. Then report the finding again with that evidence.
2. {{ ("The new commits (`git diff " ~ last_reviewed ~ "..HEAD`)") if last_reviewed else "The commits since the last round" }}: do they break anything?
A new blocker in {{ ("code that did not change since `" ~ last_reviewed ~ "`") if last_reviewed else "code that did not change since the last round" }} is allowed only for a crash, a freeze, data loss or a security hole. Report anything else that you see there as minor.
For each finding, set `repeat_of` to the number above that it repeats, or 0 for a new one.
{% endif %}
