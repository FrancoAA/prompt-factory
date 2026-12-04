# Handoff

A desktop app (Rust + Tauri 2) that shows your assigned Jira tickets as a kanban board and hands them to agents in T3 Code.

- Drag a ticket to **In Progress**. Choose the harness and model. The app starts a T3 Code thread. By default the agent finds the repository itself (see below).
- When the agent finishes, the app moves the ticket to **QA** and starts a second agent that checks the first agent's branch.
- When QA passes, the ticket goes to **Done** and gets a Jira comment with the QA summary and thread links.
- When QA fails, the ticket goes back to **In Progress** and the findings go to the first agent. After the set number of rounds (default 2), the app stops and asks you.
- When an agent asks a question, the card turns amber and goes to the top of its column. You answer it in the ticket panel or in T3 Code.

## When a ticket waits for you

A ticket waits for you when its agent asks a question or an approval, when QA failed after the last round, when a run failed, or when the agent finished and automatic QA is off. Then:

- The card is amber and moves to the top of its column. It shows how long it waits.
- The top bar shows **N need you**. A click opens the ticket that waits longest.
- A toast stays until you click it. The click opens the ticket.
- When the Handoff window is not in focus, you also get a desktop notification (`notify-send`). Click **Open ticket** in it to open the ticket. The window title shows the count, for example `(2) Handoff`.

## Keyboard

| Key | What it does |
|---|---|
| `/` | Search. `Esc` clears the search |
| `J` `K` or arrows | Next or previous card. `H` `L` or left and right: the next column |
| `Enter` | Open the card |
| `S` | Start an agent on the card |
| `Esc` | Close the menu, the dialog or the panel |
| `Ctrl+B` | Hide or show the sidebar |
| `Ctrl+Enter` | Post the comment (Comments tab) |
| Left and right arrows | On the panel's left edge: make the panel wider or narrower. `Enter` gives the default width |

The ⋯ menu in the ticket panel has **Move to** for each column, so you can move a ticket without a drag.

## Run

Requirements: Rust (stable), the Tauri Linux libraries (`webkit2gtk-4.1`, `gtk3`, `libsoup3`), and T3 Code running on the same machine.

```sh
cargo run            # development
cargo build --release --features custom-protocol && ./target/release/handoff
```

To install for your user (no root): `scripts/install.sh`. It builds the release app and puts it in `~/.local/bin/handoff`, with an app launcher entry and an icon. Run it again to update; `scripts/install.sh --uninstall` removes it.

To make `.deb` / AppImage packages: `cargo install tauri-cli` and then `cargo tauri build`.

## Connect Jira

- **Jira Cloud:** site URL, your Atlassian email, and an [API token](https://id.atlassian.com/manage-profile/security/api-tokens). The app uses REST v3.
- **Jira Data Center / Server:** site URL and a personal access token. Leave the email empty. The app uses REST v2 with a Bearer token.

The app reads who you are from the token (`/myself`). The board query defaults to `assignee = currentUser() AND (statusCategory != Done OR updated >= -14d)`. You can change it in Settings → Jira.

The token is kept in the system keyring (Secret Service). If no keyring is available, the app writes it to `~/.config/handoff/jira-token` with mode 0600.

## Columns

Each Jira status maps to a column. **Automatic** uses the status category, and statuses named like *QA*, *Review*, *Testing* or *Verify* go to QA. You can override each status in Settings → Columns.

If the workflow has no QA status, the ticket stays In Progress in Jira and gets the label `agent-qa` (configurable). The board shows it in QA.

## Filter tickets

The filter bar above the board narrows the tickets. Handoff saves the filter and uses it again the next time.

| Filter | Where it applies |
|---|---|
| **Updated** (7, 30, 90 days, 6 months) | In Jira: adds `updated >= -Nd` to the board query, so old tickets do not load |
| **Open sprints** | In Jira: adds `sprint in openSprints()`. Needs Jira Software |
| **Status, Type, Priority, Label, Component** | On the board, from the values of the loaded tickets |

A ticket with an agent run always stays loaded, so **Needs you** still shows it. To change the base query, edit the JQL in Settings → Jira.

## Linked environments (other machines)

Agents can work on another machine that runs T3 Code, for example a work machine. Handoff uses T3 Code's linked environments:

1. In T3 Code on **this** machine, turn on Settings → Labs → **Linked environments**.
2. On the other machine, run `t3 pair`. Copy the address and the pairing code.
3. In Handoff, open Settings → Environments, paste them, and click **Link**. Use **Full access** so the agents there can change code and run tests.

The start dialog then starts with a **Runs on** field. Choose the machine first: the harness lists below it show the harnesses of that machine.

- **Harnesses of a linked machine.** The T3 CLI cannot list them, so the first time you choose a machine, a short agent on this machine asks T3 Code (`orchestrator_capabilities`) and returns the list. This takes about half a minute. Handoff keeps the list in `~/.local/share/handoff/environment-harnesses.json` and shows when it read it. Click **Read again** after you add or change harnesses on that machine. Each read makes a thread "Handoff · read harnesses on …" in *No project*.
- **Other.** Type any provider instance id and model id, for a harness or model that is not in the list. On a linked machine, leave both empty to use that machine's default harness and model.
- Handoff keeps the harnesses you chose last for each machine.

When you choose a linked environment, a coordinator thread starts on this machine. It finds the repository with `t3_project_list` there, starts the agent there with `t3_thread_launch` on a new worktree, waits for its result, and copies it back. Answers, QA findings and the push for the merge request go through the same coordinator. QA also runs there, on a worktree made from the agent's branch. The ticket panel links to the thread there (**Agent thread**, **QA thread**) and to the **Coordinator**.

## GitLab

Connect GitLab in Settings → GitLab with its URL and a personal access token with the `api` scope. Handoff keeps the token in the system keyring.

When **Open a merge request when QA passes** is on (Settings → Automation), or when you click **Open merge request** in the ticket panel:

1. The implementation agent pushes its branch (`git push -u origin <branch>`) and reports the remote URL.
2. Handoff finds the GitLab project from the remote URL, and opens a merge request to the base branch. The title is `KEY: summary`. The description has the ticket link and the agent and QA summaries. If an open MR for the branch exists, Handoff uses it.
3. Handoff adds the MR link to the Jira ticket as a comment.

Every 60 seconds Handoff reads each open MR: its state, pipeline and approvals. Cards and the panel show them, for example `!13 · Pipeline passed · 1 of 2 approvals`.

## Which repository

There is no mapping from Jira projects to repositories. The start dialog has a **Repository** field:

- **Agent finds it** (default). The thread starts in T3 Code's *No project*, so it gets an empty scratch folder. The agent calls `t3_project_list`, compares the repositories with the Jira project and the ticket, and makes a git worktree for its branch inside its scratch folder. The main checkout does not change. If no repository is a clear match, the agent asks you. It reports the repository, worktree, branch and base branch in its result. The QA agent also starts in *No project* and checks the branch out in a detached worktree, which it removes at the end.
- **A T3 Code project.** T3 Code makes the worktree from the base branch you choose, as before.

*No project* must exist in T3 Code. If it does not, start one thread with no project in T3 Code one time.

## Look

Handoff uses the T3 Code style: the same sidebar shell, controls, type and icons. It reads your current T3 Code theme from `~/.t3/userdata` and makes its colours from it in the same way T3 Code does. When you change the theme in T3 Code, Handoff changes when its window gets focus. If it cannot read the theme, it uses the stock T3 Code theme. `DESIGN.md` records the design rules.

The sidebar shows **Needs you** (questions, approvals, QA failures), **Agents at work** and your Jira **Projects**. Press `/` to search.

## The ticket panel

Drag the left edge of the panel to make it wider or narrower. Double-click the edge for the default width (520 px). Handoff keeps your width. When the board has space for four columns beside the panel, the panel docks beside the board, so the board stays in view. Else it opens over the board, under the filter bar. To give the board more space, hide the sidebar with the button at the left of the top bar, or with `Ctrl+B`.

The top of the panel shows one card with the current state and the next step:

| State | Card | Action |
|---|---|---|
| Not started | — | Start agent |
| Agent or QA works | Harness and repository | Open in T3 Code |
| Question from the agent | The full question | Answer in the box at the bottom |
| Approval needed | — | Open in T3 Code |
| Implementation done, QA off | — | Start QA |
| QA passed | Branch, or the merge request | Open merge request (with GitLab) |
| QA failed after the last round | The open findings, as a list | Send findings back, Run QA again, Copy branch, Open worktree |
| Error | One sentence; the raw error under **Details** | Ask for the result again, Start over |

The links to Jira and to the T3 Code threads are under the title. Click the ticket key to copy it. Actions you use less often (Run QA again, Start over with a new agent, Move to, Forget this run) are in the **⋯** menu.

The message box at the bottom shows in full only when the agent waits for your answer. In the other states, click **Message the agent…** to send it more work.

The panel has three tabs:

- **Agent**: the steps of the agent run.
- **Ticket**: the Jira fields, the description with its images, and the attachments. Click an image to see it large (left and right arrow keys move between images). Other files open in their own app. Files that can run code (for example `.sh`, `.desktop`, `.exe`) are not opened: Handoff opens their folder.
- **Comments**: all Jira comments, oldest first, with their images. For each comment:
  - **Reply**: the box at the bottom answers that comment and mentions its author, so Jira tells them.
  - **Send to agent**: the implementation agent gets the comment as more work, on the same branch. Not while an agent works.
  - **Start agent with this**: when no agent runs yet, the start dialog opens with the comment added to the instructions.
  - Copy, Open in Jira, and Delete (your own comments only). To edit a comment, open it in Jira: Handoff shows comments as plain text, so an edit here would lose their formatting.

  Write a new comment in the box at the bottom. `Ctrl+Enter` posts it.

Handoff reads the comments and attachments when you open a ticket, and again after one minute. **Refresh** on the Comments tab reads them now. Jira needs your credentials for each file, so the backend downloads the files (only from your Jira site) and keeps recent images in memory. Files you open are kept in `~/.cache/handoff/attachments`.

## Prompt templates

**Settings → Prompts** has the templates of the messages to the agents:

- **Implementation agent**: its first message. The start dialog shows the result, and you can still change it there for one ticket.
- **QA agent**: its message. QA starts by itself, so this is exactly what the QA agent gets.

A template is plain text with placeholders, such as `{{ticket}}` (the whole ticket), `{{key}}`, `{{summary}}`, `{{description}}`, `{{comments}}` or `{{labels}}`. The QA template also has `{{implementation}}` (where the change is and how to see it), `{{previous_findings}}` (from round 2), `{{round}}`, `{{branch}}`, `{{base_branch}}` and `{{developer_summary}}`. Click a placeholder to insert it, and hold the pointer on it to read what it gives. An unknown placeholder stays as text.

Handoff adds the rules that the workflow needs after the template: for the implementation agent, the branch, worktree, commit and report rules; for QA, the report rules. You cannot change these. **Preview** shows the message for a real ticket, with the fixed part after it. If a template leaves out the ticket (no `{{ticket}}` or `{{description}}`), or the QA template leaves out `{{implementation}}` or `{{previous_findings}}`, Handoff adds that part at the end, and the page tells you.

**Reset to default** puts back Handoff's template. A template that is the same as the default is saved as "default", so a better default in a later version reaches you.

## About

**Settings → About** shows the version, the build time, the build type (release or debug), the git commit of the build, the Tauri version, and the data and cache folders. **Copy build information** copies all of it in one line for a bug report.

## How it talks to T3 Code

T3 Code's MCP endpoint accepts only credentials that T3 Code gives to its own agents. So this app uses the `t3` CLI, which talks to the same running server:

| Need | Command |
|---|---|
| Start an agent | `t3 thread start --provider --model --option [--worktree <base> --branch <new>] --output-schema <file> --wait --json <project> -` |
| Answer, send findings | `t3 thread send --output-schema <file> --wait --json <thread> -` |
| Thread state | `t3 thread show --json` |
| Find a new thread's link | `t3 thread list --project <id> --json` |

Every agent turn must return JSON that matches a schema (`src/prompts.rs`):

- Implementation: `{ result: "done" | "needs_input", summary, question, repository, worktree, branch, base_branch }`
- QA: `{ verdict: "pass" | "fail", summary, findings[] }`

The CLI has no `project list`, so the app reads projects from T3 Code's state database (`~/.t3/userdata/statev2.sqlite`) in read-only mode. Harnesses and models come from `~/.t3/userdata/model-manifest.json` and `settings.json`.

## Restarts

Runs are saved in `~/.local/share/handoff/runs.json`. If the app stops while an agent works, the agent continues in T3 Code. When the app starts again, it checks each thread. When a thread is done, the app asks that agent for its result in the required format and continues the workflow. If you answer an agent inside T3 Code, the app sees the new run and follows it.

## Code

| File | What it does |
|---|---|
| `src/main.rs` | Tauri commands |
| `src/engine.rs` | Workflow state machine, Jira column logic, background watcher and sync |
| `src/jira.rs` | Jira REST client (Cloud and Data Center), ADF to text, comments and attachments |
| `src/files.rs` | Jira attachments: the `jira-file://` address for images, the image cache, local copies to open |
| `src/t3.rs` | T3 Code CLI client, projects, harnesses, branches, linked environments |
| `src/gitlab.rs` | GitLab REST client: projects, merge requests, pipelines, approvals |
| `src/prompts.rs` | Agent instructions, prompt templates and placeholders, output schemas |
| `src/config.rs` | Settings file and token storage |
| `ui/` | Board UI (plain HTML/CSS/JS, no build step) |
| `mockups/` | The first design mockups |

## Limits

- The app cannot stop an agent. The T3 CLI has no interrupt command. Stop it in T3 Code.
- An approval request from an agent (not a question) must be answered in T3 Code. The card shows "Waits for approval in T3 Code".
- QA checks the committed branch, so the implementation agent must commit its work. The instructions tell it to.
- In *Agent finds it* mode, the agent's worktree stays in its scratch folder after the work. Remove it with `git worktree remove` when you merged or dropped the branch.
- Linked environments: a pending approval in the agent thread there must be answered in T3 Code on that machine. With **Full access** the agents there do not ask for approvals.
- Linked environments: the coordinator thread is an extra agent on this machine. It waits most of the time. Its harness is in Settings → Agents → **Coordinator** (default: Claude Sonnet 5.5, low effort). The harnesses you choose in the start dialog run on the linked machine.
- GitLab: Handoff opens merge requests only for repositories whose `origin` is on the connected GitLab. For other remotes, the panel shows an error and the branch stays pushed.
