Marked done by hand{{ " in Prompt Factory" if credit else "" }} after {{ round }} QA round(s).

Branch: {{ branch }}
{% if impl_link %}
Implementation thread: {{ impl_link }}
{% endif %}
{% if notes %}

Open QA notes:
{% for n in notes %}
- {{ n }}
{% endfor %}
{% endif %}
