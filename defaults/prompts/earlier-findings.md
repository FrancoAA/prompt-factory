{% if items %}
## Earlier findings
Other agents looked at this ticket before you. Use their results, but check them in the code.
{% for f in items %}

### {{ f.name }} ({{ f.date }})
{{ f.detail }}
{% endfor %}
{% endif %}
