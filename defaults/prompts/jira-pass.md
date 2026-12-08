QA passed ({{ "Prompt Factory, " if credit else "" }}round {{ round }}).

{{ qa_summary }}

Branch: {{ branch }}
{% if impl_link %}
Implementation thread: {{ impl_link }}
{% endif %}
{% if qa_link %}
QA thread: {{ qa_link }}
{% endif %}
