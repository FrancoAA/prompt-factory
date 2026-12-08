{% if answers %}
## Answers from the user
An earlier check asked these questions, and the user answered them. Use the answers. Do not ask these questions again.
{% for a in answers %}
- Question: {{ a.question }}
  Answer: {{ a.answer }}
{% endfor %}
{% endif %}
