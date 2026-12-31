# Prompt Factory 2

<img src="docs/logo.png" alt="The Prompt Factory logo: a tired cat in a tie next to a factory that says >..." width="112">

A board page for [T3 Code](https://t3.codes). It shows your threads as cards. You pick Jira tickets in a dialog, and an agent starts to work on each one.

![The board in T3 Code: the threads are cards in five lanes](docs/board.png)

It is not a separate program. It is a [custom frontend](https://t3.codes/docs/custom-frontends): the window of T3 Code, built from its source with one more page. Your threads, settings and theme stay the same.

> Prompt Factory is not an official T3 Code product. T3 Tools, Inc. does not make it and does not support it.

## Install

You need the T3 Code desktop app on Linux or macOS, Git and Node.js 26 (the version that T3 Code uses).

1. In T3 Code, turn on **Settings → Labs → Workflows**. Autopilot needs it.
2. Run `scripts/install.sh`. The first time takes about two minutes and uses 2.5 GB in `/var/tmp`.
3. In T3 Code, choose **View → Use Custom Frontend…**, paste the folder that the script shows, and choose **Trust and Use**. On Linux, the `Alt` key shows the menu.
4. The window loads again and shows the board. Later, open it with the **Board** icon at the bottom of the sidebar, next to the gear. **Back to T3 Code**, at the top left, shows your threads again.

**After each update of T3 Code, run `scripts/install.sh` again.** The page must have the same version as T3 Code. The window loads the new page by itself. If the board does not fit the new version, the script says it and changes nothing. Then choose **View → Restore Bundled Frontend** until the board has an update.

To remove it, choose **View → Restore Bundled Frontend** and run `scripts/install.sh --uninstall`.

## The tickets

**Jira tickets**, at the top right, opens the dialog with your tickets.

![The Jira dialog, with one ticket open next to the list](docs/jira.png)

**Connect Jira** in T3 Code: **Settings → Source control & issues → Issue trackers → Jira**. Then choose the Jira projects of each T3 Code project. One T3 Code project can have more than one Jira project. The dialog shows the tickets of all of them. The issues of GitHub, GitLab and Linear do not show here. T3 Code has its own **Issues** page for them.

| To | Do this |
|---|---|
| Search | Type words. They are searched in Jira. |
| Find exact tickets | Paste keys or links. You can paste many at the same time: `PAY-12 PAY-15`. |
| Filter by status | **Status**: open, closed or all tickets, and **Only** or **Hide** for each status. |
| Filter by person | **Everyone**: assigned to you, created by you, or watched by you. |
| Filter more | **More filters** has the other filters. Each filter that you set gets its own button. |
| Read a ticket | Click it. The description and the comments open next to the list. `Esc` closes them. |
| Start one or more | Check them and click **Start…**. The dialog closes, and each ticket is a card in **Working**. |

An icon marks the tickets that are on the board. Your selection stays when you close the dialog, and the **Jira tickets** button shows its number.

### The filters

| Filter | What it does |
|---|---|
| **Status**, **Assignee**, **Label**, **Project** | **Only** shows the tickets with this value. **Hide** leaves them out. **Assignee** has **Me** and **Unassigned** too. Type some letters to find a person or a label. |
| **Type**, **Priority**, **Component** | The same. They need your Jira token. |
| **Open sprints** | Only the tickets in an open sprint. It needs your Jira token. |
| **Updated**, **Created** | Only the tickets of the last 7, 30, 90 or 180 days. |

A ticket must pass all filters. In one filter, one of the **Only** values is enough. **Hide** keeps the tickets that have no value: **Hide** for one label also shows the tickets with no label. The board keeps your filters. They do not apply when you search for keys or links.

**The Jira token.** T3 Code does not read the type, the priority, the component and the sprint of a ticket, and it does not give its own Jira login to other programs. To get these filters, [make a token](https://id.atlassian.com/manage-profile/security/api-tokens) and run `scripts/install.sh --jira` while T3 Code runs. The script asks for the address of your Jira, your e-mail address and the token.

- The token stays in `~/.config/prompt-factory-2/jira.json` on this computer. Only your user can read the file. `scripts/install.sh --uninstall` deletes it.
- The page never gets the token. A T3 Code workflow, `prompt-factory-jira`, reads the tickets. It changes nothing in Jira.
- With the token, Jira does all filters in one search, so the result is always complete. Without it, the board filters the tickets that T3 Code reads. It reads up to 10 more pages itself, and **Show more** continues.
- T3 Code keeps the runs of this workflow out of its lists, and deletes the old ones. `t3 workflow list --status skipped` shows them.

## The board

A card is a thread. A lane is the state of that thread: the board does not store it, so it is always correct.

| Lane | The thread | What a drop does |
|---|---|---|
| **Working** | The agent works, waits for its background work, or the start waits for a free agent | The agent gets a message from you. |
| **Needs you** | The agent asks, needs an approval, or failed | — |
| **Ready to check** | The agent finished | — |
| **Merge request** | It has a merge request | — |
| **Done** | It is settled (the last 7 days) | The thread settles, and the ticket moves in Jira. |

- Click a card to open its thread over the board. `Esc` closes it.
- A card shows the newest open merge request of the thread. `+2` means that two more are open: click it to see them. When all are merged or closed, the card shows the newest one.
- When its pipeline failed, the card has **Fix the pipeline**. The agent of the thread reads the logs, fixes the cause on the branch, and pushes. The card goes to **Working** until the agent finishes. The agent does not change the code when the runner or the network failed: it runs the job again. The button is not there while the agent or Autopilot works.
- The start dialog has the project, the agent, the branch, the prompt, Autopilot, and the Jira status that the ticket gets.
- Each ticket gets its own thread, git worktree and card.
- **New thread** starts a task that has no ticket.
- The board asks one time for each Jira project which status **Done** gives. The status names come from Jira.

## The prompt

The pencil on the Working lane opens the default prompt. Each ticket fills the placeholders: `{{ticket}}`, `{{key}}`, `{{title}}`, `{{url}}`, `{{status}}`, `{{labels}}`, `{{description}}` and `{{comments}}`. You can change the prompt for one start in the start dialog. A prompt with no ticket in it gets the ticket at its end. The board adds the rules for the branch, the commits and the questions.

## Autopilot

Autopilot is a [T3 Code workflow](https://t3.codes/docs/workflows). For one thread it does this:

1. The agent writes the code.
2. A QA agent checks it and sends the problems back. This repeats until QA finds no problem, or for the number of rounds that you set. Then it asks you.
3. The agent opens the merge request.
4. It waits for the pipeline. When the pipeline fails, the agent reads the logs, fixes the cause and pushes. After two repairs that did not help, it asks you.

When the agent has a question, the card goes to **Needs you** and you answer on the card. With **Answer the agent's questions**, a second agent answers when it is sure. The question waits for you when it is not sure, and the card says why.

While Autopilot waits for a pipeline, the card is in **Merge request** and does not take the place of an agent. It waits at most one day. It ends when the pipeline passes, when there is no pipeline, or when the merge request is merged or closed. T3 Code reads the pipeline with the login of `glab` (GitLab) or `gh` (GitHub) on this computer. When it cannot read it, the card says so.

The **Autopilot** button has all the settings: QA rounds, the merge request, the repair of a failed pipeline, how many agents work at the same time, and the texts of the prompt, of QA and of the second agent. You can start and stop Autopilot for each card in its menu.

Autopilot works for the projects on the computer that runs T3 Code. For the projects of a linked environment, the board works without it.

## Limits

- T3 Code allows a custom frontend only in its desktop app, not on a phone or on `app.t3.codes`.
- The settings of the board are on this computer, in the T3 Code window.
- T3 Code must be open to start threads that wait. Autopilot continues when the window is closed, while the server runs.
- Do not give the folder `dist/` to other people. T3 Code is open source, but its [name and logo](https://github.com/pingdotgg/t3code/blob/main/TRADEMARK.md) are not. Each person builds it with the script.

## Development

| Path | What it is |
|---|---|
| `frontend/src/` | The new files of the web app. The board is in `components/board/`. |
| `patches/t3code.patch` | The changes in the files of T3 Code. Keep it small: each line can fail in the next version. |
| `workflows/prompt-factory.ts` | Autopilot |
| `workflows/jira.ts` | The Jira search of the filters |
| `T3_VERSION` | The version of T3 Code that the board was tested with |
| `scripts/build.sh` | Gets the source of T3 Code, adds the board, and builds `dist/` |
| `tests/` | The tests of the rules in `logic.ts` and of the Jira search |

```sh
npm test                      # the rules
scripts/build.sh --check      # the types and the build
```

To see each edit at once, run `node_modules/.bin/vp dev` in `/var/tmp/prompt-factory-2-<user id>/t3code/apps/web` after a build. Paste its address in **View → Use Custom Frontend…**. Copy your edits back to `frontend/src/` and `patches/`: the next build deletes them there.

Change `version` in the workflow when you change its steps, and keep the old version while it has runs that are not finished.

**A new version of T3 Code:** run `scripts/build.sh v<version> --check`, repair what it reports, test the board, and write the version in `T3_VERSION`.

## Two apps in one repository

| | Prompt Factory 1 | Prompt Factory 2 |
|---|---|---|
| Branch | `master` | `v2` |
| What it is | A desktop app with its own boards | A page in T3 Code |

Both can be on one computer. Do not merge one branch into the other. To take one fix to the other branch, use `git cherry-pick`.

## License of T3 Code

The build contains the web app of T3 Code: MIT License, Copyright (c) 2026 T3 Tools Inc. `dist/third-party-licenses.json` lists its other licenses.
