Merge request !{{ iid }} for {{ key }} ({{ url }}) has merge conflicts with `{{ target }}`. The branch is `{{ branch }}`.

1. Run `git fetch origin`, then `git rebase origin/{{ target }}` on branch `{{ branch }}`.
2. Resolve each conflict so that the change on `{{ target }}` and the change for this ticket both work. Do not drop a change from either side, unless the other side clearly replaces it.
3. Run the tests.
4. Push with `git push --force-with-lease`.

If a conflict needs a decision that the code and the ticket do not answer, run `git rebase --abort` and report `needs_input` with your question. Report `done` with a short summary of how you resolved the conflicts. Leave `replies` empty.
