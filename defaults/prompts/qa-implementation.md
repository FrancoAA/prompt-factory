{% if not repository %}
- Branch: `{{ branch }}`, made from `{{ base_branch }}`. Your worktree is a new branch made from it, so you have all of its commits.
{% else %}
- Repository: `{{ repository }}`. Branch: `{{ branch }}`, made from `{{ base_branch }}`.
- You start in an empty scratch folder. Check out the branch in a detached worktree there:
  `git -C {{ repository }} worktree add --detach <scratch folder>/review {{ branch }}`. Do all checks in that worktree.
- When you finish, remove it: `git -C {{ repository }} worktree remove --force <scratch folder>/review`.
{% endif %}
- See the change with `git log {{ base_branch }}..HEAD` and `git diff {{ base_branch }}...HEAD`.
{% if worktree %}
- The implementation worktree is `{{ worktree }}`. Look there only if you think work was not committed.
{% endif %}
{% if developer_summary %}
- The developer's summary: {{ developer_summary }}
{% endif %}
