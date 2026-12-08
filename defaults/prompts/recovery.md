{% if remote %}
Report the result for {{ key }} now in the required output. If the agent thread there still works, wait for it with `t3_thread_wait` first. If you have no thread there yet, do steps 1 and 2 now.
{% elif qa %}
Report your QA verdict for {{ key }} now in the required output. Do not change anything.
{% else %}
Report the current state of your work on {{ key }} now in the required output. Do not make more changes. Use `done` if the work is committed, `no_change` if nothing needed a change, or `needs_input` with your question.
{% endif %}
