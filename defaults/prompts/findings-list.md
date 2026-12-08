{% for f in items %}
{{ loop.index }}. {{ f.text }}
{% if f.requirement %}
   Ticket requirement: {{ f.requirement }}
{% endif %}
{% if f.evidence %}
   Evidence: {{ f.evidence }}
{% endif %}
{% if with_reply and f.dismissed %}
   The user dismissed this finding: {{ f.dismissed }}. Do not report it again.
{% elif with_reply and f.reply %}
   Developer: {{ f.reply }}
{% endif %}
{% endfor %}
