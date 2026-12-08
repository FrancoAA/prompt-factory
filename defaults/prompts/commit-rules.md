- Commit all your work on this branch. Start the commit message with "{{ key }}: ". Do not push. Do not open a pull request.
- Commit tests together with the code change that they test. Do not make a branch that has only tests, unless the ticket asks only for tests.
- If the code already does what the ticket asks (for example, another commit fixed it), commit nothing, not even a test that proves it. Report `no_change`, and put the evidence in `summary`: the commit, or the file and line. The user decides what to do next.
{% if not attribution %}
- Do not add attribution to commit messages or pull request text: no `Co-Authored-By` trailers, no "Generated with" lines and no agent or tool names. This rule also applies to all later commits in this thread.
{% endif %}
