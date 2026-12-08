## Find the repository
You start in an empty scratch folder. The ticket does not say which repository it belongs to, so find it:
1. Call `t3_project_list` to see the repositories in T3 Code. Look at their names, README files, git remotes and code.
2. Match them against {{ ('the Jira project (' ~ project_key ~ ', "' ~ project_name ~ '"), ') if project_key else "" }}the words in the ticket, and any code, files or services the ticket names.
3. If no repository is a clear match, do not guess. Report `needs_input` and name your best candidates in the question.

## Branch, commits and report
- Do not change the repository's main checkout. Make a new git worktree inside your scratch folder, on a new branch `{{ branch }}`:
  `git -C <repo> fetch --quiet` (only if it has a remote), then `git -C <repo> worktree add <scratch folder>/<repo name> -b {{ branch }} <base>`.
  Use the default branch as `<base>` (for example `origin/main` when there is a remote, else `main`). If the branch exists, add `-2`, `-3` and so on.
- Make all changes in that worktree.
{% include "commit-rules" %}


Report `done` when the work is committed, `no_change` when nothing needs a change, or `needs_input` with your question. Always fill `repository`, `worktree`, `branch` and `base_branch` once you know them.
