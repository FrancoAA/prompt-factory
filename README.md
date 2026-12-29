# Prompt Factory

<img src="icons/icon.png" alt="The Prompt Factory logo: a tired cat in a tie next to a factory that says >..." width="112">

A desktop app (Rust + Tauri 2) that shows your assigned Jira tickets as a kanban board and hands them to agents in T3 Code. Jira is optional: you can also make tasks in Prompt Factory only.

[![Prompt Factory: you turn on Autopilot, and it starts tickets by itself](docs/showcase.gif)](docs/showcase.mp4)

**[Watch the full tour (2 min 47 s)](docs/showcase.mp4).** It shows the Development board, a drag to **In Progress**, the start dialog, an agent and then QA that move the ticket to **Done**, and an answer to an agent's question. Then **Autopilot**: the Supervised preset, the rule that picks the tickets (in that older version: now you drag the tickets to the **Up next** lane), the tickets that Autopilot starts by itself, and its panel. Then a new board from the **Merge request review** template: merge requests from GitLab, an agent review with findings, and the findings that you choose, posted as comments. Then the stage editor, the board export, and an **Exploratory testing** board where an agent plans and runs the tests, and you click to create the bugs in Jira. The tickets, people and repositories in the video are sample data, and fake agents do the work.

- Drag a ticket to **In Progress**. Choose the harness and model. The app starts a T3 Code thread. By default the agent finds the repository itself (see below).
- When the agent finishes, the app moves the ticket to **QA** and starts a second agent that checks the first agent's branch.
- When QA passes, the ticket goes to **Done** and gets a Jira comment with the QA summary and thread links.
- When QA fails, the ticket goes back to **In Progress** and the findings go to the first agent. After the set number of rounds (default 2), the app stops and asks you.
- **Merge requests.** The ticket panel has a **Merge request** tab when the ticket has one. Prompt Factory takes the merge request from T3 Code: T3 Code links each merge request that an agent opens to the agent's thread. When the thread has no merge request (for example, the agent, a skill or you opened it in a way that T3 Code does not see), Prompt Factory asks GitLab for the merge requests of the run's branch, and then searches for the ticket key in merge request titles and descriptions. A merge request of the run's branch becomes the run's merge request. With GitLab connected (Settings → Connections → GitLab), the tab shows the pipeline, the approvals, how far the branch is behind its target, conflicts, the merge train, and why GitLab cannot merge yet. From the tab you can **Merge** (or **Merge when the pipeline passes**), **Add to merge train** (projects with merge trains), **Rebase**, **Mark as ready** and **Cancel auto-merge**. When the agent's work is complete, **Fix the pipeline** (after a failed pipeline) and **Fix the conflicts** send one message to the developer agent. For a pipeline, the message has the failed jobs and the end of their logs. The agent fixes the branch and pushes; the run then goes back to its last state, and QA does not run again. **Retry the pipeline** runs the failed jobs again, with no agent. Merge, merge train and rebase ask you first. Prompt Factory does not rebase while an agent works on the branch. Without GitLab, the tab shows only the link.
- **Review comments.** When a run has an open merge request in GitLab, Prompt Factory reads its comments every minute. The **Merge request** tab lists the threads that are not resolved and the comments that are not on a line, each with its file, line and replies. The card shows how many threads wait. New comments of other people give a toast, a desktop notification and a line in the timeline. The threads are ticked at the start; tick what you want, write a note if you want, then click **Send to the agent**. The developer agent fixes each comment or says why not, and pushes; QA does not run again. Its answer to each comment shows in the list, with a copy button. Prompt Factory writes nothing in GitLab: you answer the reviewer and resolve the thread. When a reviewer writes again after that, the comment waits for the agent again. A sent comment can go again: tick it.
- **The state card is one row**: what the agent does, short facts (time, model, repository, branch or the error) and the buttons. Put the pointer on the title or on a button to read more. **The state card folds.** When the card has a list (QA findings, triage questions, error details), a click on its row hides or shows the list. A folded card keeps its row, with a one-line summary and its buttons, so the tabs below keep their room. The card starts folded on a phone, in a low window, or when the open card would leave the tabs less than 240 px. Prompt Factory keeps your choice for the ticket until the state changes.
- **Read the agent and write to it in the app.** The **Thread** tab of the ticket panel shows the agent thread of the card's lane: the agent's messages, and each step (a command, a file it read or changed) as one line. While the agent works, the tab reads the thread again every few seconds.
  - **Message box**: while the agent works, your message waits in T3 Code (the tab says "1 message waits for the agent"), and the agent reads it as its next turn. Prompt Factory takes the agent's result only after that turn, so QA and the lane outcome include your message. To make the agent read it at once, click **Send now** on the message in T3 Code. When it waits for you, your message is the answer; the options of its question also show as buttons. When it stopped or finished, your message makes it continue on its branch.
  - **Stop in T3 Code**: on the state card while an agent works. It opens the agent's thread; stop the agent there. (T3 Code does not let another program stop an agent with full access.) The work stays on the branch, and the card shows **Stopped** under **Needs you**. Nothing more happens (no QA, no move) until you click **Continue** (send a message) or **Start over**, or send the agent a message in T3 Code. Autopilot does not start a stopped card again by itself.
  - **Which thread**: the thread that waits for you, works or was stopped; else the thread of the agent step of the card's lane (the implementation agent in its lane, QA in the QA lane, a stage or an action that ran in the lane); else the implementation agent. The threads of earlier lanes are in the Activity tab (**Open the agent thread**).
- **Open the agent thread in T3 Code.** The same thread has a direct link to T3 Code:
  - **On the board**: the thread button at the top right of the card. It always shows while an agent works or waits for you (amber). For a thread with no agent at work, it shows when the pointer or the focus is on the card.
  - **In the ticket panel**: **Agent thread** under the title, and **Open in T3 Code** in the Thread tab.
  - **Keyboard**: `T` on a card, or with the ticket panel open.
- **Settle agent threads** (in the **⋯** menu of a ticket with agent work, while T3 Code runs) settles the ticket's agent threads in T3 Code, as **Settle** does in T3 Code's sidebar: the implementation, QA, reviewer, stage and action threads (the threads whose title starts with the ticket key). A thread that is settled or archived, and a thread where an agent works or that waits for an approval, stays as it is. A toast and the run's timeline say how many threads settled, and why a thread could not.
- **Mark as done** (on the state card when QA fails, or in the **⋯** menu) ends the QA rounds when you decide that the work is enough. The ticket goes to **Done**, and the open findings stay on the run as notes.
- In the start dialog, **Open a draft merge request before QA** opens the merge request as a draft when the agent finishes. The fixes go to it, and it becomes ready when QA passes or you mark the ticket done. When it is off, the merge request opens after QA passes. On a board with no QA step, the option is **Open a merge request when the agent finishes**, and the merge request opens ready, not as a draft. Without it, open the merge request from the ticket panel.
- **No merge request without a change.** When the code already does what the ticket asks, the agent commits nothing (not even a test that proves it) and reports *no change* with its evidence. Prompt Factory then starts no QA and opens no merge request: the card says **No code change needed**, and you mark the ticket done or ask for a change. Prompt Factory also does not open a merge request for a branch that has no commits that are not on its target.

## QA rounds that end

QA rounds cost a developer turn and a QA turn each, so Prompt Factory keeps them short:

- **Only blockers go back.** QA gives each finding a severity, the ticket requirement it breaks, and its evidence. A blocker is a requirement that is not met, a bug the change causes, or failing tests. Everything else is minor: minor findings do not send the work back, and you read them as notes.
- **Later rounds check less.** From round 2, QA checks only the last findings and the new commits since the commit it reviewed. A new blocker in code that did not change counts only for a crash, a freeze, data loss or a security hole.
- **One QA thread and one reviewer thread for each ticket.** From round 2, the next round goes to the QA thread of the last round, so the QA agent knows its findings. It first brings its worktree to the newest commit of the branch. Each round's finding check goes to the same reviewer thread. When that thread is gone, archived, busy, waits for an approval, or has another provider or model than the setting now, the round gets a new thread.
- **The developer can push back.** For each finding, the developer replies *fixed* or *won't fix* with a reason. QA sees the replies and can repeat a finding only with new evidence.
- **You can push back too.** When QA fails and the ticket waits for you, click **Dismiss** under a finding and give a reason. A dismissed finding does not go back to the developer. The next QA round sees your reason, and if QA reports that finding again, Prompt Factory keeps it as a note and does not send it back. Click **Undo** to take a dismissal back.
- **The finding reviewer** (Settings → Agents, on by default, a small model) reads each blocker with the ticket and the evidence before it goes back. It sends it back, keeps it as a note, or drops it. If the reviewer fails, every blocker goes back. When nothing goes back, QA passes. You can [change its rules](#prompt-templates).
- **Prompt Factory stops and asks you** when QA repeats a finding that the developer disputed, when most findings in a later round are new, or when the rounds are used up. A click on **Send findings back** after the last round asks you first.
- When an agent asks a question, the card turns amber and goes to the top of its column. You answer it in the ticket panel or in T3 Code.

## When a ticket waits for you

A ticket waits for you when its agent asks a question or an approval, when QA failed after the last round, when a run failed, or when the agent finished, the board has a QA step, and automatic QA is off for the run. On a board with no QA step, a finished agent does not wait for you: the card shows "Finished". A stopped agent also waits for you. Then:

- The card is amber and moves to the top of its column. It shows how long it waits.
- The top bar shows **N need you**. A click opens the ticket that waits longest.
- A toast stays until you click it. The click opens the ticket.
- When the Prompt Factory window is not in focus, you also get a desktop notification. Click it (Linux: **Open ticket**) to open the ticket. See [Work in the background](#work-in-the-background).
- The window title and the menu of the tray icon show the count, for example `(2) Prompt Factory`.

## Autopilot

Autopilot does steps that otherwise wait for you. It is off until you turn it on in **Settings → Autopilot**. Choose a preset, then change the settings you want:

- **Assist** (the default): you start each ticket. Nothing changes.
- **Supervised**: Autopilot starts tickets, tries a failed run again 2 times, moves a card to a lane such as **Blocked** when QA fails its last round, and sends failed pipelines and merge conflicts to the developer agent. You answer the questions and merge.
- **Full**: Supervised, and a stand-in agent answers the agents' questions when it is sure. You merge.

Who decides while you are away:

| Decision | Who decides | Where you change it |
|---|---|---|
| The answer to an agent's question | The **stand-in** agent, only when it is sure, and only with **Stand-in answers** (the Full preset). Else you. | Settings → Agents → Prompts → **Stand-in** |
| Which QA findings go back to the developer | The **finding reviewer**, with or without Autopilot. When it is off, every blocker goes back. | Settings → Agents → Prompts → **Finding reviewer** |
| What to do when the last QA round fails, or when QA and the developer do not agree | You. Autopilot can only move the card to a lane. | Settings → Autopilot |
| The outcome of a stage | The agent of that stage | Settings → Stages |
| An approval that T3 Code asks for | You, always | |
| The approval of a merge request | The people who approve it in GitLab | |

What Autopilot can do:

- **Pick up tickets.** When an agent slot is free, Autopilot starts the next card of the **Up next** lane. You choose the tickets: drag a card to **Up next**, and Autopilot starts it. Jira does not change when a card goes to **Up next**: the card waits there on the board only (the hold file), so a change in Jira cannot start an agent. The order is priority, then oldest, until you drag a card up or down in the lane (or press `Alt+Up` or `Alt+Down` on it): then the lane has your order, and Autopilot starts the cards from top to bottom. A new card goes to the end, or to the place where you drop it. **Order** in Settings → Autopilot changes it back to priority, or to oldest first. The cards show their place: **Next**, **2**, **3**. A card that Autopilot does not start now says why in one line under its title: it had an agent run, a start failed, Autopilot is paused, it is outside the working hours, the budget is used, or all agent slots are in use. Autopilot skips the start dialog: the agent finds the repository, with the agents of Settings → Agents, and QA checks the work. It takes a ticket with no agent run, or a ticket whose run ended (no agent works, and none waits for your answer) when you drag the card to **Up next** again: a move by you to **Up next** means "start this". It takes every card in the lane, also a card that the search hides: you put each card there, and the search box and the project list only change the view. When it cannot start a ticket, it skips that ticket until the ticket leaves the lane, or until you drag the card to **Up next** again.
- **The Up next lane.** When you turn on **Start tickets without me** (or choose a preset that does), Prompt Factory adds an **Up next** lane before the agent's lane. **From lane** in Settings → Autopilot can choose another lane, but only a lane that Jira never fills: a lane with no Jira status, drop status or label, that is not the first lane, the agent's lane or the last lane. Settings from before this version with Autopilot's old ticket rules (**Only tickets with**, **Never tickets with**) get an **Up next** lane, and the rules go.

- **Move a card when QA fails.** After the last QA round, Autopilot moves the card to a lane that you choose. The run waits there for you, with the open findings.
- **Fix a failed pipeline.** When the work is done (QA passed, or the agent finished with QA off) and the pipeline of its merge request fails, Autopilot does what **Fix the pipeline** does: it sends the failed jobs and the end of their logs to the developer agent. It sends each failed pipeline once, and at most the number of times you set (default 2) for a ticket. Then it stops and says so on the card and in the log. Needs GitLab (Settings → Connections → GitLab).
- **Answer questions (stand-in).** When an agent asks a question, a stand-in agent (the QA agent of Settings → Agents, in a T3 Code thread with no project) reads the ticket, the work so far, the code in the agent's checkout (read only) and the question. It answers only when the ticket or the code gives the answer. A product decision, more work outside the ticket, a change to data, accounts, secrets or a deployment, or an approval stays with you. The answer and its reason go on the timeline ("The stand-in answered for you"); when it is not sure, the timeline says why and the question waits for you. It takes each question once, and at most 3 questions for a ticket. These rules are its default prompt: you can [change them](#prompt-templates), for example to let it choose the option that the agent recommends.
- **Fix merge conflicts.** Autopilot does what **Fix the conflicts** does: the developer agent rebases onto the target branch and fixes the conflicts. At most 2 times for a ticket. When a merge request has conflicts and a failed pipeline, the conflicts come first, because the rebase starts a new pipeline.

- **Answer review comments.** Autopilot does what **Send to the agent** does, with the threads that are not resolved. It waits until nobody wrote for 10 minutes, because a reviewer often writes more than one comment. It does not take comments that GitLab cannot resolve (a general remark). At most 3 times for a ticket; then it stops and says so on the timeline and in the log. No preset turns it on: with it, each person who can comment on the merge request gives text to an agent that works on your computer. The agent is told to use the text only as remarks about the change, but turn it on only where you trust the people who can comment.

Limits stop new starts, tries and fixes. Agents that work continue:

- **Agents at the same time** (default 3). Agents that you start count too.
- **Daily budget** in dollars, with the prices of the Stats page (0: no budget).
- **Working hours** (Mon–Fri or every day, a start and an end; an end before the start goes over midnight).
- Autopilot also waits while T3 Code does not run.

Autopilot looks at the boards every 30 seconds, and at once when you save a change to its settings or drag a card to **Up next**.

When Autopilot is on, the top bar has an **Autopilot** button. It shows the state: the number of agents at work, *paused*, the next start of the working hours, *budget used*, or *T3 Code is not running*. A click opens a panel with the next tickets in the lane, the tickets it skips and why, the last steps it did, **Pause** (or the switch), **Full log** and **Settings**. Each step also goes on the card's timeline, and a card that Autopilot started has an **Auto** tag. The log (`autopilot-log.json` in the app data folder) keeps the last 300 steps.

Autopilot does not merge. To merge after approval, add the lane step **Merge when approved** (see Lanes). Settings from before this version with Autopilot's old **Merge after approval** switch on get the step on the lane where a QA pass lands.

## Keyboard

| Key | What it does |
|---|---|
| `/` | Search. `Esc` clears the search |
| `J` `K` or arrows | Next or previous card. `H` `L` or left and right: the next column |
| `Enter` | Open the card |
| `S` | Start an agent on the card, or on the selected cards |
| `Delete` | Remove the card, or the selected cards, from the board |
| `X` | Select the card (see [Many cards at once](#many-cards-at-once)) |
| `Alt+Up` `Alt+Down` | In the **Up next** lane: move the card, or the selected cards, up or down |
| `N` | New task |
| `A` | Add from Jira, or Add merge requests on a review board |
| `T` | Open the agent thread of the card, or of the ticket in the panel, in T3 Code |
| `Esc` | Close the menu or the dialog, clear the selection, or close the panel |
| `Ctrl+B` | Hide or show the sidebar |
| `Ctrl+Enter` | Post the comment (Comments tab) |
| Left and right arrows | On the panel's left edge: make the panel wider or narrower. `Enter` gives the default width |

The ⋯ menu in the ticket panel has **Move to** for each column, so you can move a ticket without a drag.

When an agent, Autopilot, a bot or Jira moves a card, the card flies to its new lane and gets a short ring there, so you can follow the work. It does not move this way when your system asks for reduced motion.

## Many cards at once

Select cards with `Ctrl`+click (`Cmd`+click on a Mac), with `X`, or with **Select all cards** in the ⋯ menu of a lane. `Shift`+click selects all cards from the last one to this one in the lane. While cards are selected, a click selects a card or leaves it out, and does not open it. `Esc` clears the selection.

The bar at the bottom of the board acts on the selected cards:

- **Move to…** moves them to a lane, one after the other. A drag of one selected card moves all of them too.
- **Start agents** asks one time, then starts an agent on each card with the agents of Settings → Agents; each agent finds the repository. A move to a lane that starts the agent asks the same question. A card that had an agent run, and a merge request, stay: start them one at a time, because the start dialog has choices for them.
- **Remove** takes them off the board, with **Undo** in the message. Cards with an agent at work stay.

A card that fails stays selected, and a message gives the reason.

## Run

Requirements: Rust (stable) and the Tauri Linux libraries (`webkit2gtk-4.1`, `gtk3`, `libsoup3`). Prompt Factory needs T3 Code on the same machine; the setup checklist (below) can install it.

```sh
cargo run            # development
cargo build --release --features custom-protocol && ./target/release/prompt-factory
```

To install for your user (no root): `scripts/install.sh`. It builds the release app and puts it in `~/.local/bin/prompt-factory`, with an app launcher entry and an icon. Run it again to update; `scripts/install.sh --uninstall` removes it.

The app was called Handoff before. Its folders (`~/.config/handoff`, `~/.local/share/handoff`, `~/.cache/handoff`), its keyring entries (`handoff-jira` and so on) and the `HANDOFF_*` variables of shell actions keep that name, so an update keeps your settings, tokens, runs and scripts. `scripts/install.sh` removes the old `handoff` binary and launcher entry.

To make `.deb` / AppImage packages: `cargo install tauri-cli` and then `cargo tauri build`.

### macOS and Windows

The [releases](https://github.com/FrancoAA/prompt-factory/releases) have a `.dmg` for macOS (Apple silicon and Intel) and an installer for Windows (`-setup.exe` or `.msi`). The builds are not signed with a paid certificate:

- macOS: if macOS says that the app "is damaged" or "cannot be opened", move it to Applications, run `xattr -cr "/Applications/Prompt Factory.app"` in Terminal, and open it again.
- Windows: if SmartScreen stops the installer, click **More info**, then **Run anyway**.

Prompt Factory finds the `t3` CLI in `~/.t3/bin`, `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin` or (Windows) `%APPDATA%\npm`. If it is somewhere else, set `T3CODE_CLI_PATH`. On Windows, shell actions run in `cmd.exe`, so use `%HANDOFF_KEY%` in place of `$HANDOFF_KEY`. The first notification makes macOS ask if Prompt Factory can show notifications.

### New versions

Prompt Factory asks GitHub one time a day for the newest release. When there is one, a message over the board shows its version, with **Download** (the `.dmg` or the `-setup.exe`) and **What is new** (the release page). The × hides the message until the next version. Nothing installs by itself: quit Prompt Factory, then install the file. On Linux there is no file: get the new source and run `scripts/install.sh` again.

**Settings → App → About** shows the same, with **Check now** and the switch **Look for new versions**. The question to GitHub has no data about you, your boards or your version. A browser (web access) shows the new version only in About.

### Make a release

The workflow `.github/workflows/release.yml` builds the macOS and Windows apps:

1. Set the new version in `Cargo.toml` and `tauri.conf.json`, and commit it.
2. Push a tag with the same version: `git tag v0.2.0 && git push origin v0.2.0`. You can also click **Run workflow** on the workflow's Actions page; the tag is then `v` + the version in `tauri.conf.json`.
3. When the two builds are done, a draft release has the installers. Read it and publish it.

Only a release builds the apps. Pull requests and merges to `master` do not start a build.

## Setup

The first screen is a checklist. Prompt Factory checks each step again when you open the screen and when the window gets the focus again:

1. **Install T3 Code.** **Install T3 Code** runs the official installer (`curl -fsSL https://t3.codes/install.sh | sh`; on Windows `irm https://t3.codes/install.ps1 | iex`) and shows its output. **Stop** ends it. The installer puts `t3` in `~/.local/bin`.
2. **Start T3 Code in the background.** **Start T3 Code** runs `t3 service install`: T3 Code then starts each time you log in. The step is also done when the T3 Code app runs.
3. **Sign in to an agent.** Prompt Factory looks for Claude Code, Codex and OpenCode in T3 Code's copy of your shell's `PATH`. It checks the sign-in with `claude auth status` (it reads only `loggedIn`) and `codex login status`. **Open a terminal and sign in** opens a terminal with the sign-in command (`$TERMINAL` first on Linux; Terminal on macOS; a command window on Windows). If no terminal opens, copy the command.
4. **Add your repositories.** Choose a folder: Prompt Factory finds the git repositories in it and in the folders under it (3 levels; not in hidden folders, `node_modules`, `target` and the like). Each one you choose becomes a T3 Code project (`t3 project add`). A repository with no remote starts unchecked, and one that is a project already cannot be chosen.
5. **Choose where your tickets come from:** connect Jira, or use local tasks.

**Skip for now** opens the board (with local tasks, when you chose no ticket source). The checklist shows again only when there is no ticket source. **Settings → Connections → Setup** has the same checks, and also: **Restart** and **Stop and remove the service**, **Add a folder of repositories…**, the agents' sign-in, and **Repair**: `t3 doctor --dry-run` shows what it would repair, then **Repair** runs `t3 doctor --fix`.

When T3 Code does not run, the board says so, with **Start T3 Code** (it installs or restarts the service) and **Open Setup**.

The setup actions work only in the Prompt Factory window. In a browser (web access), the checklist shows the checks without the buttons.

## Connect Jira

- **Jira Cloud:** site URL, your Atlassian email, and an [API token](https://id.atlassian.com/manage-profile/security/api-tokens). The app uses REST v3.
- **Jira Data Center / Server:** site URL and a personal access token. Leave the email empty. The app uses REST v2 with a Bearer token.

The app reads who you are from the token (`/myself`). A board shows only the Jira tickets that you add to it (see [Choose the tickets of a board](#choose-the-tickets-of-a-board)).

The token is kept in the system keyring (Secret Service). If no keyring is available, the app writes it to `~/.config/handoff/jira-token` with mode 0600.

## Choose the tickets of a board

A board shows only the Jira tickets that you add to it, and the tickets that an agent works on there. No ticket comes on the board by itself, so you always know why a card is there. For GitLab, see [Choose the merge requests of a board](#choose-the-merge-requests-of-a-board). There are four ways to add tickets:

- **Add from Jira** (in the bar over the board, the **A** key, or **Add from Jira…** in a lane's ⋯ menu) opens a large dialog:
  - **The search box**: words search the title and the description of the tickets in all of Jira. **Links or keys** (`AP-123`, `ap-123`, a Jira link, many of them) read those tickets, checked; the filters do not apply to them, and a key that Jira does not give says so.
  - **The filters** search Jira: **Project**, **Status** (also **Not done**: the statuses that are not in Jira's Done category), **Type**, **Priority**, **Assignee** (**Me**, **Unassigned**, or a person), **Label**, **Component**, **Open sprints** (needs Jira Software), **Updated** and **Created**. In Assignee, Label and Component, type to see Jira's values. Values of one filter are joined with OR, and the filters with AND. The dialog keeps your filters for each board. The first time, it shows your tickets that are not done.
  - **Exclude**: each value in a filter menu has **Exclude**, which leaves out the tickets with that value. For example, **Status: Not done, not Ready To Test**. Click **Excluded** to stop it. A ticket with no label, component, priority or assignee stays when you exclude one of their values.
  - **The list**: key, summary, type, status, assignee and last change, newest change first, 50 at a time (**Show 50 more**). Its end shows the JQL of the search. A ticket that the board has says **On the board**; when the search or the project list hides it, **Show** clears them and opens the card. Check the tickets that you want. A check stays when you search again. The arrow at the end of a row opens the ticket in Jira.
  - **Lane**: **Same as the Jira status** (the default), or a lane. A card that goes to a lane moves as with a drag: Jira follows by the board's setting, and no lane step starts.
  - Enter searches now. A second Enter adds the checked tickets.
- **Paste on the board**: Ctrl+V (⌘V) when no text box has the focus. The tickets of the links and keys in the copied text go on the board, in the lane of their Jira status.
- **Drop a link on a lane**: drag a Jira link from the browser or an e-mail onto a lane. The ticket goes to that lane, as with a drag.
- **New task → Create in Jira** (and **Create in Jira…** of a local task): the new ticket goes on the board.

A ticket stays on the board until you [remove it](#remove-cards-from-the-board), or until it is done and has not changed for 14 days. A ticket with an agent run stays until you remove it. Prompt Factory reads the board's tickets from Jira again every minute. When Jira does not give a ticket (no answer, or no access), the card keeps its last copy.

**Upgrade from 0.12.0 or before:** a board no longer uses a JQL query. After the update, a board keeps only the tickets that you added by hand and the tickets with an agent run. Add the others with **Add from Jira**.

### Choose the merge requests of a board

A review board (a board with a stage that works in a merge request, or with a GitLab source) has **Add merge requests** as its main button. On the other boards it is in a lane's ⋯ menu. It needs GitLab (Settings → Connections → GitLab). The dialog works as Add from Jira:

- **The search box**: words search the title and the description of open merge requests. Links, or `group/app!12`, read those merge requests, also drafts and merged ones.
- **The filters** search GitLab: **Reviewer**, **Project**, **Author**, **Assignee** (**Me**, or type a name), **Label**, **Updated** and **Include drafts**. Each value can also be excluded. With no chosen project, the Label menu shows the labels of your newest projects; type the name of another one. The first time, the dialog shows the merge requests that wait for your review.
- **The list** shows the newest change first, 50 at a time. The arrow at the end of a row opens the merge request in GitLab. A merge request has one card: when another board has it, the row says which.
- **Lane**: the first lane, or the one that you choose. No lane step starts.

You can also paste a merge request link on the board, or drop one on a lane.

A merge request that you add stays until you remove it. Prompt Factory reads it again every minute: merged or closed, its card goes to the done lane; opened again, it goes back to the first lane. A board can also add merge requests by itself: see [Sources](#sources). The bar over a review board says what it adds by itself, and when it last read GitLab. If GitLab does not answer, a banner over the board says why, with **Try again**.

### Remove cards from the board

- **One card**: point at the card and click **×**, or select it and press `Delete` (`Backspace` also works). The ticket panel's ⋯ menu has **Remove from the board**, also for a touch screen.
- **All done cards**: **Clear done cards** in the ⋯ menu of the board's done lane. It removes the cards that the lane shows, also when Jira does not say Done. When you search, it removes only the cards that match. Cards with an agent at work, and cards that wait for your answer, stay.

There is no question first. The message has **Undo** for 10 seconds: it puts the cards back with their agent runs.

| Card | What happens |
|---|---|
| Jira ticket | It leaves the board. Jira does not change. **Add from Jira** adds it again |
| Local task | It is deleted: only Prompt Factory has it |
| Merge request card | It leaves the board, and a source does not add it again while it finds the merge request. **Add merge requests** adds it again |
| A card with an agent run | The run goes too. **Stats** keeps it, and the T3 Code thread, the branch and the [worktree](#worktrees) stay |

You cannot remove a card while an agent works on it: stop the agent in T3 Code first.

## Without Jira: local tasks

On the first screen, **Use local tasks** (setup step 5) opens the board with no Jira. You can connect Jira later in Settings → Connections → Jira. When you disconnect Jira, your local tasks stay.

**New task** (in the bar over the board, the **N** key, or **New task here…** in a lane's ⋯ menu) opens one dialog:

- **Prompt Factory only** makes a local task: title, description (Markdown), type, priority, lane and labels. Its key is `PF-1`, `PF-2` and so on; change the prefix in Settings → Connections → Jira → Local tasks. Local tasks are in `tasks.json` in the app's data folder.
- **Jira** (when Jira is connected) makes a Jira issue: choose the project and the issue type. The dialog asks for the fields that the create screen of that issue type requires and that have no default (select, multi-select, text, number and date fields). If Jira needs a field of another kind, make the issue in Jira. **Assign it to me** assigns the issue, so it shows on your board. If the create screen has no assignee field, Prompt Factory assigns the issue after Jira makes it. A new issue goes to the lane you choose. If something fails after Jira made the issue (the assignee or the lane), a warning says so; the issue is there, so do not make it again.
- **Start an agent after it is made** opens the start dialog for the new ticket.

A local task works like a Jira ticket: you drag it, agents implement it and QA checks it, and the merge request flow is the same. Its lane is its status. Comments on a local task stay in Prompt Factory, and **Send to agent** works on them. The agent's prompt says that the task is local, so the agent does not look for it in Jira.

In the ticket panel and the ⋯ menu of a local task: **Edit task…**, **Create in Jira…** and **Remove from the board**, which deletes the task (not while an agent works on it). **Create in Jira** makes a Jira issue from the task: Jira gets the title, the description and the comments (as one comment), and the issue goes to the task's lane. The agent run, its threads, its branch and its lane-action log move to the new key.

## Boards

The sidebar lists your boards. A board has its own sources (the Jira tickets that you add, GitLab merge requests), lanes, stages, agent pipeline and Autopilot. Agents, actions, prompts, Git, GitLab and the look are the same for all boards. Your first board is **Development**: an update keeps its lanes and Autopilot.

- **New board** in the sidebar starts a board from one of these:
  - **Development**: your Jira tickets, the implementation agent, QA and a merge request.
  - **Merge request review**: the merge requests that you add with **Add merge requests**. Lanes To review → Agent review → Ready for you → Done. Drag a card to Agent review: the Review stage reads the merge request's code and gives findings with file, line, severity and evidence. You choose the findings, then post them as comments (an effect that asks first). Nothing starts by itself. To review each new review request without a click, add a source that puts new cards in Agent review and runs its steps.
  - **Exploratory testing**: no source (add the tickets to test with Add from Jira, or write test charters with New task). Lanes To test → Test plan → Testing → Bugs found / Passed. The Plan stage writes test cases and charters; the Explore stage tests in the browser and gives bug drafts. You choose the bugs, then create them in Jira.
  - **Empty board** (the four lanes, nothing runs, no source), a **copy** of one of your boards, or **From a file**.
  - A template and a file show a preview first: the sources, lanes, stages, effects and actions that you get.
- Settings has 8 pages. **This board** (with a board selector): **Board** (General: name, icon, delete; Sources; Export), **Lanes**, **Stages** and **Autopilot**. **All boards**: **Connections** (Setup, Jira, GitLab, Git), **Agents** (Agents, Prompts), **Actions** and **App** (Appearance, Web access, About, and Debug in debug mode). A page with more parts shows them as tabs at its top. Settings fills the window: its menu takes the place of the sidebar, and **Back to** (or Escape) returns to the board. When you change something, a bar at the bottom shows the number of changes, with **Save** and **Discard**. If you leave with changes, Prompt Factory asks you to save, discard or stay. The page has its own address (`#settings/jira` and so on), so a reload keeps it and the Back button of a browser leaves it.
- **Export** saves the board as a board file (`merge-request-review.pfboard.json`), or copies its text. The file has the board's sources, lanes, pipeline, stages and effects, and the custom actions that its lanes use. It has no cards, runs, tokens or Autopilot settings, and no T3 Code project ids (they are of this computer). The file has the saved board: save your changes first.
- **New board → From a file** reads a board file (choose it, or paste its text). Nothing runs by itself on an imported board: Autopilot is off, each effect asks first, and new cards from its sources do not run the steps of their lane. A copy of one of your boards starts the same way. The preview shows each shell command in full and each webhook address that the file adds, in a warning. An action that is the same as one of yours is used again; a different action with the same id gets a new id. A stage that works in a T3 Code project needs its project again (the preview says so). A file from a newer Prompt Factory is refused.
- **Write a board file yourself, or with an agent.** [docs/board-guide.md](docs/board-guide.md) describes the file and its rules. `prompt-factory board guide` prints the guide of the installed version, and `prompt-factory board check <file>` reads a file the same way as the import and prints the lanes and the preview notes (exit code 1 when the file is not valid). The skill in [skills/prompt-factory-board](skills/prompt-factory-board/SKILL.md) tells an agent (Claude Code, Codex) how to write a board from a description: copy the folder to `~/.claude/skills/` (or your agent's skills folder) and ask for a board.
- A new local task goes to the board you look at. When you delete a board, its local tasks and agent runs go to the first board. Jira does not change.
- **Needs you** and **Agents at work** show the runs of all boards; with more than one board, each row names its board. A click opens the board and the ticket.
- A ticket has one agent run at a time. When a ticket is on two boards, the other board shows where the run is, with **Open it on …**.
- Autopilot runs for each board with its own settings. The agent limit and the daily budget count all boards. The Autopilot button pauses the board you look at.
- In a narrow window, the top bar has the board selector.

## Sources

**Settings → Board → Sources** says where the cards of a board come from. Prompt Factory reads each source again every minute.

- **Jira tickets**: the tickets that you add (see [Choose the tickets of a board](#choose-the-tickets-of-a-board)). A ticket goes to the lane of its Jira status. Here you also choose what a move to another lane does in Jira.
- **Merge requests that you add**: see [Choose the merge requests of a board](#choose-the-merge-requests-of-a-board).
- **Automatic merge requests** (off until you add this source): a card for each open merge request that the source finds. It needs GitLab (Settings → Connections → GitLab). A board can have more than one.
  - **Which**: review requested from me, assigned to me, made by me, or "All in these projects" (every open merge request of the projects).
  - **Projects**: GitLab paths (`group/app`) or project links. Empty: all your projects.
  - **Labels**: the merge request must have all of them. **Also draft merge requests**: drafts make cards too.
  - **New cards go to** a lane. With **Run the steps of that lane when a card arrives**, the lane's stages, comments and actions run for each new card (for example, a review stage). It never starts the implementation agent.
  - **Merged or closed go to** a lane (Done by default). Prompt Factory reads a merge request that the source no longer finds: merged or closed, its card goes to that lane, and leaves the board after 14 days. Still open (for example, your review is no longer requested), the card leaves the board, unless an agent or a stage works on it or waits for you. A card that you [remove](#remove-cards-from-the-board) does not come back while the source still finds its merge request.
- **Local tasks** that you make on the board are always there.

A merge request card has the key `group/app!12`. It shows `!12` and the project, its pipeline and approvals, and its author and description in the ticket panel. Moves change the board only. A merge request that two sources find has one card, on the first board; only the sources of that board keep it and change it. A source reads up to 1,000 merge requests (10 pages of 100); more is an error, so add projects or labels. When you change a source while it reads, Prompt Factory uses the next read. The Sources page shows how many merge requests each source found, or why the last read failed.

## Stages

A stage is an agent step that you make for a board: a code review, an exploratory test, a bug report, a triage. Make them in **Settings → Stages**. Each stage has:

| Setting | What it does |
|---|---|
| **Name** and **Agent** | The name on the card, and the harness and model that run it. |
| **Works in** | **No repository**: the agent reads only the card. **The ticket's work**: the worktree of the ticket's implementation agent (it needs an agent run on this computer). **A repository**: a T3 Code project, read only. **A new branch**: its own worktree of a project, on a new branch from the default branch (`factory/pf-3-review-1206-1430`); the agent commits there and does not push. **The merge request**: a new worktree with the code of the card's merge request, in the T3 Code project whose `origin` is the merge request's GitLab project (an SSH host alias with the same path also counts). When no project has the repository, the agent clones it in T3 Code's "No project" folder. Prompt Factory never uses another repository, because the same MR number there is another merge request. The agent pushes only when the prompt asks. |
| **Prompt** | What to do. Placeholders such as `{{key}}`, `{{summary}}`, `{{description}}`, `{{mr_url}}` and `{{mr_branch}}` work. |
| **Outcomes** | The ends that the agent can choose, each with **When** (for the agent) and **Then**: move the card to a lane, or **wait for you**. With no outcome, the stage has one: `done`, which waits. |
| **Result fields** | What the agent must fill in: text, a number, a choice, a yes/no flag, or a list of items with their own fields (for example findings with file, line and severity). |
| **Effects** | What Prompt Factory does with the items of a List field when the stage ends: after any outcome, or after one outcome. **Comment on the merge request** posts each item on the card's merge request, on its file and line (from the item fields that you choose). **Create Jira issues** makes a Jira issue (a Bug by default) from each item, in the project of the effect or of the card, and links it to the card's ticket. With **Ask me first** (on by default), nothing goes out until you click. |

- A lane step starts a stage when a card enters the lane: in **Settings → Lanes**, **Add a step…** lists the stages of the board, and **New stage…**. The **⋯** menu of a ticket has **Run a stage**.
- The agent gets the card, its merge request (when it has one), where it works, the results of the earlier stages on the card, and an output schema with `summary`, `outcome` and the fields. The implementation agent also gets the earlier stage results of its board.
- An outcome with a lane moves the card there, and that lane's steps run. An outcome that waits, a question and a failure show on the card and in **Needs you**. The status card shows the summary and the fields, with **Done** (or **Dismiss** for a failure or a question), **Run again** and **Open the thread**. A new run of the same stage ends the older result that waits.
- The log of a ticket (**Stages and lane actions**) keeps each run with its outcome and fields.
- **One thread for each card.** A new run of a stage on the same card goes to the thread of its last run, when that thread is free (not gone, archived or busy, no open approval, and the same provider and model). The agent then knows its earlier work, and T3 Code does not fill with threads. The message starts with a line that says that it is a new run. **Start a new thread each run** (in the stage) turns this off. **A new branch** and **The merge request** always get a new thread, because each run makes its own worktree.
- **Effects that ask** make the result wait in **Needs you** ("3 findings to post"). The status card lists the items, each with a check box. Untick the items that must not go out, then click **Post 2 comments to !482** (or **Create 2 Jira bugs**). **Done, send nothing** ends the result and sends nothing. The comments and issues go out with your GitLab token and your Jira account, as you. The comments go on the merge request that the stage looked at. When the card has another merge request now, nothing is posted. When the merge request has new commits since the stage, each comment goes on the merge request with its file, line and the reviewed commit at its start. When GitLab refuses a comment on a line (for example, the line is not in the diff), the comment goes on the merge request, with the file and line at its start. Each item is saved as sent when it goes out. When a send fails, or the app stops during a send, the error shows and the button sends the other items again; items that went out are not sent again. One send of an effect runs at a time. After a send, the result stays in the status card with the links until you click **Done**. Each sent item shows its link (`src/auth.rs:42`, `PF-12`). A new run of the stage ends the older result's effects that still wait.
- An effect without **Ask me first** sends all items as soon as the stage ends. Use it only for a stage that you trust.

## Lanes

A new board starts with four lanes (To Do, In Progress, QA, Done). You can rename, move, add and delete any lane; a board keeps at least one. No lane is special: a lane's role comes from its place and its steps. The first lane is for new work, the lane that starts the agent is for work in progress, the lane that starts QA is for QA, and the lane after a QA pass (else the last lane) is for done work. When you delete a lane, its Jira tickets go to the lane of their Jira status, and its other cards go to the lane before it. Each board has its own lanes. Set them up in **Settings → Lanes**, or from the board: the **+** after the last lane adds one, and the **⋯** button on a lane head has **Edit lane**, **Move left**, **Move right** and **Delete lane**. Built-in lanes can change, but not go away.

### Jira statuses

Each company names and orders its Jira statuses in its own way, so Prompt Factory guesses nothing from a status name. The **Jira statuses** table at the top of Settings → Lanes lists the statuses of the board's Jira projects. For each status you choose:

- **Lane**: the lane that shows its tickets, or **No lane (hide)**: its tickets do not show on the board (a ticket with work on the board still shows).
- **A move sets it**: when it is off, the lane shows the status, but a move to the lane never sets it. A status in Jira's done category starts with this off, so Prompt Factory does not close a ticket unless you allow it.

A status that you did not place yet shows by its Jira category only (new → the first lane, done → the done lane, the others → the lane that starts the agent), and a move never sets it. The board shows "N Jira statuses have no lane on this board" with **Choose lanes** until you place them. The × hides it on that board, in that browser or app, until another status has no lane. **Use the proposals** places all of them by their Jira category; check the result before you save.

Each lane has:

| Setting | What it does |
|---|---|
| **Jira statuses** | The statuses the lane shows. A move to the lane sets one of them: the drop status first, then the others in their order. A status with an eye icon only shows in the lane: a move never sets it. Set them here or in the **Jira statuses** table (below). |
| **A drop sets the status** | The Jira status Prompt Factory sets when you drop a card on the lane. *Any status of this lane* uses the first one Jira allows. |
| **Label** (optional) | Tickets with this label show in the lane. When Jira has no status for the lane, Prompt Factory adds the label instead, and removes it when the card leaves. The QA lane uses `agent-qa`, so a workflow with no QA status still works. |
| **When a card enters, in order** | The steps that run when a card enters the lane, one after the other. Built-in steps: **Start the implementation agent** (opens the start dialog, or sends waiting QA findings back), **Start the QA agent**, **Open a merge request**, **Add a Jira comment** (placeholders such as `{{summary}}` work) and **Merge when approved** (see below). You can also add a stage of the board (see Stages) or your own actions (see below). Each step can have **Only for cards from**: a list of lanes. An empty list means any lane. |

**Merge when approved** merges the merge request of each card in the lane, or adds it to the merge train, when all of these are true:
- The agent finished and no agent works on the card. If QA ran, it passed.
- At least one reviewer approved, and every approval that GitLab requires is there.
- The pipeline passed, the merge request has no conflicts and is no draft, and GitLab says it can merge.
- If QA ran, QA checked the head commit of the merge request. After a new push the card waits for QA again. If the head changes just before the merge, nothing merges.

The card waits in the lane until then; it tries each head commit once. A card that leaves the lane does not merge. The step runs for every card in the lane, so it has no **Only for cards from**. Prompt Factory asks before it adds the step, because a merge cannot be undone. The board's Autopilot pause holds the merges; the working hours and the budget do not, because a merge starts no agent. Prompt Factory never approves a merge request. The step needs GitLab.

Steps run when you drop a card, use **Move to** in the ticket panel, or when the agent pipeline moves a ticket. A status change made in Jira runs nothing. Each step starts after the one before it ends, also when that one failed. A card that an agent step sends to a lane that starts the implementation agent only moves: the agent does not start again.

### Moves and the Jira status

A move to another lane changes the board only. The ticket keeps its Jira status, and the toast offers **Move in Jira too**. The card shows a quiet line with the Jira status ("Jira: In Dev"); the ticket panel shows it at the top with a broken-link icon. Click that status for **Move in Jira** and **Set a Jira status…** (see below). A status change made in Jira wins: the card follows Jira again.

This is the same for the agent pipeline: the run log says "Moved to QA on the board only".

Two cases also move the ticket in Jira:
- **When a card moves to another lane** is set to **Also move the ticket in Jira** (Settings → Board → Sources, in **Jira tickets**).
- The board's Autopilot is on and not paused: nobody is there to answer the offer.

### When Jira does not follow

Each Jira workflow is different, and Jira often has no move from one status to another (for example from *Eng Review* back to *In Progress*). Prompt Factory does not stop you: a card stays in the lane where you drop it, and the lane steps run.

- If Jira has no move to a status of the lane, refuses the move, or does not answer, Jira keeps its status. A toast says why. The card shows a quiet line with the Jira status ("Jira: Eng Review").
- The Jira status at the top of the ticket panel has a link icon. A broken link means that the board shows the card where Jira's status does not put it, or that the status sync is off. Click the status: the menu says "Jira says *Eng Review*. The board shows *In Progress*." with Jira's reason, and has **Try Jira again** (or **Move in Jira** after a board-only move; it moves the ticket in Jira to the card's lane), **Set a Jira status…** (lists the moves that Jira allows now; Jira gets the status, and the card stays where it is) and **Stop syncing the status**.
- A status change made in Jira wins: when the Jira status changes, the card follows Jira again.
- A lane between the first lane and the done lane that names no status and no label (for example **Test plan** and **Bugs found** of the Exploratory testing template) takes a ticket that is in progress in Jira as it is, when you did not place its status in a lane. Many Jira projects have one In Progress status for all of these lanes, so the card moves with no toast and no warning.
- Prompt Factory never moves a ticket by a guess. It sets only a status that the lane lists with **A move sets it** on, or the lane's drop status. When Jira has no move to one of them, the ticket keeps its status, and the message lists the moves that Jira allows now.
- **Stop syncing the status** (in the menu of the Jira status) turns the link off for one ticket. The card stays where you put it, whatever Jira says, and a move changes the board only. **Sync the status again** moves the ticket in Jira to the card's lane, when Jira can.

The agent pipeline works the same way: when Jira cannot show the lane where the agent works, the card is held there. The run log shows the move that Jira refused, with Jira's reason (for example a required *Planned Fix version*). When QA passes and the card stays in its lane, Prompt Factory tries the refused move again. Prompt Factory keeps these holds in `holds.json` in its data folder.

### Your own actions

**Settings → Actions** keeps your own actions. Add one to a lane with **Add a step…** in Settings → Lanes (or **New action…** there). The **⋯** menu of a ticket has **Run an action**, to run one now.

| Kind | What it does |
|---|---|
| **Agent** | Starts a T3 Code agent with your prompt, in T3 Code's "No project". Prompt Factory adds where the ticket's work is (branch, repository, worktree, merge request) and asks for a short summary. Optional: add the summary to the Jira ticket as a comment; **Readiness check** (see below). A new run on the same card goes to the thread of the last run, like a stage, unless **Start a new thread each run** is on. |
| **Shell command** | Runs the command with `sh` on this machine. The ticket's values are in environment variables (`$HANDOFF_KEY`, `$HANDOFF_SUMMARY`, `$HANDOFF_URL`, `$HANDOFF_STATUS`, `$HANDOFF_LANE`, `$HANDOFF_FROM_LANE`, `$HANDOFF_BRANCH`, `$HANDOFF_WORKTREE`, `$HANDOFF_REPOSITORY`, `$HANDOFF_MR_URL`, `$HANDOFF_JSON` and more), not placeholders, so text from Jira cannot run as a command. The folder is the action's folder, else the agent's worktree on this machine, else your home folder. Exit code 0 means finished; a time limit (default 10 minutes) stops the command. |
| **Webhook** | Sends a POST with JSON. An empty body sends Prompt Factory's own JSON (`event`, `ticket`, `lane`, `fromLane`, `agent`). A body of your own can use placeholders; their values go in as JSON text. An optional secret header (for example `Authorization`) keeps its value in the system keyring; the eye in the field shows it. An answer other than 2xx means failed. Under the fields, **Test with** a ticket: **Preview** shows the URL, the headers (the secret value hidden) and the body as that ticket gives it now, and sends nothing; it also says when the body is not valid JSON. **Send a test** posts it now, with the extra header `X-Prompt-Factory-Test: true`, and shows the HTTP status and the answer. A test uses the values in the editor, also before you save, and the action log does not keep it. |

The placeholders are the prompt placeholders of the ticket (`{{key}}`, `{{summary}}`, `{{description}}` and more), plus `{{status}}`, `{{lane}}`, `{{from_lane}}`, `{{branch}}`, `{{base_branch}}`, `{{worktree}}`, `{{repository}}`, `{{machine}}`, `{{developer_summary}}`, `{{qa_summary}}` and `{{mr_url}}`.

#### A triage lane before the work

To stop agents from starting on tickets that do not have enough information, add a lane between To Do and In Progress (for example "Triage", with a Jira status such as "Selected for Development") and give it an agent action with **Readiness check** on. When a card enters the lane:

- The agent reads the ticket and the code, and says if a developer agent can implement it now. If not, it lists the questions for the reporter.
- When the code already does what the ticket asks (for example, a later commit fixed the bug), the card shows **Already done in the code**, and the panel shows the agent's evidence with **Move to Done** and **Start agent anyway**. If you start the agent anyway, it checks this first: when it is true, it commits nothing, and Prompt Factory opens no merge request.
- The card shows **Ready to implement** or **Needs information**. The panel lists the questions, each with a field for your answer. If you know an answer, type it there: you do not have to go through Jira.
- **Check again** saves your answers and runs the check again with them. **Start agent** saves them and opens the start dialog. **Ask the rest in Jira** adds only the questions with no answer as a comment. **Also add my answers to Jira as a comment** keeps a record in the ticket.
- Your answers go to later checks and into the developer agent's instructions, under "Answers from the user".
- The start dialog warns when questions have no answer. You can still start.
- The result of each agent action of a lane before In Progress goes into the developer agent's instructions, under "Earlier findings", so the developer does not do the triage again.

The lane does not start the developer agent: drag the card to In Progress when you agree. After a move, a toast says which agent steps started.

The ticket panel's Activity tab lists the last runs under **Stages and lane actions**: state, the lane that started it (or "Run by hand"), the result, and a link to the agent thread. A failed step shows a toast. The log is kept in `~/.local/share/handoff/action-runs.json` (the last 200 runs).

**Then** (Settings → Lanes, in each agent step) says where the card goes when the step ends. No board needs a QA lane: QA is a step that you add to a lane, or not.

- **Start the implementation agent → When the agent finishes**: by default *The next lane* (the lane to the right). If that lane starts QA, the QA agent starts.
- **Start the QA agent → When QA passes**: by default *The next lane*. Prompt Factory also adds a Jira comment with the QA summary. If a QA team tests the tickets after the QA agent, choose *Stay in its lane*: the ticket stays in its QA status, for example *Ready To Test*. **When QA finds blockers**: by default *Back to the agent*, which sends the findings back. The QA step also has **Rounds before Prompt Factory asks you** and **Check blockers before they go back**.
- **A stage step** shows its outcomes, with a link to Settings → Stages. An outcome can also go to *The next lane*.
- *The next lane* and *Back to the agent* are places, not lanes: they stay right when you rename, move, add or delete lanes. On the last lane, *The next lane* keeps the card where it is. *Always this lane* chooses one lane by name. *Stay in its lane* turns the move off.
- A move by an agent step runs the steps of the new lane, but never starts the implementation agent again. The line of lanes at the top of Settings → Lanes shows the path of a card.

Settings from v0.1.0 and v0.2.0 (one board) become the first board, **Development**, the first time the new version starts.

## Find cards on the board

The board shows only the cards that you add, so it has no filters. To find a card, type its key or words of its title in the search box (`/`). The **Projects** list in the sidebar shows the cards of one project. The search and the project list change only the view: Autopilot does not use them. To find tickets in Jira, use [Add from Jira](#choose-the-tickets-of-a-board).

Prompt Factory finds a ticket's merge request in its agent's T3 Code thread, or else it asks GitLab: first for the merge requests of the run's branch, then for the ticket key in the title and the description (at most every 3 minutes for a ticket with an agent run, else every 10 minutes). GitLab search cannot find a merge request in another GitLab or in GitHub.

A ticket with an agent run always stays loaded, so **Needs you** still shows it.

Prompt Factory reads the tickets from Jira, and the merge requests from GitLab, each minute, and at once when you come back to its window (when the last read is 15 or more seconds old). So a change that you make in Jira shows when you return to the board. If the Jira sync fails or T3 Code is not running, a banner over the board says so. **Try again** reads Jira and GitLab again. Each banner over the board has a close button (×). A closed banner comes back only when its problem changes: a new sync error, T3 Code that runs and then stops again, another file that cannot be read, or another status with no lane. After you close the sync banner, the bar over the board says "Sync failed", with **Try again**, and the Start dialog still says when T3 Code is not running.

## Git

**Settings → Connections → Git** has two settings:

- **Branch prefix** (default `factory/`; settings from before the new name keep `handoff/`). The name of a new agent branch is the prefix, the ticket key and the start of the summary, for example `factory/pay-12-fix-refund-retries`. Leave it empty for no prefix. A prefix that ends in a letter or a digit gets a `/`, and characters that git does not allow become `-`. The page shows the next branch name. You can still change the name in the start dialog. Branches that exist keep their names.
- **Add attribution** (off by default). On: Prompt Factory names itself in its Jira comments ("QA passed (Prompt Factory, round 1)", "Merge request (Prompt Factory)") and in the merge request description ("Opened by Prompt Factory"), and the agents can add their usual credit lines to commits and pull requests. Off: Prompt Factory leaves its name out, and the implementation agent's instructions say not to add `Co-Authored-By` trailers, "Generated with" lines or agent names to commits and pull request text. The rule also applies to the fix turns in the same thread.

## Worktrees

T3 Code makes a git worktree for each agent, and it stays on the disk after the merge. **Settings → App → Worktrees** lists the worktrees of the agents that Prompt Factory started, with the branch, the size and the state. The worktrees of cards that left the board are in the list too. Your own worktrees are not.

| State | What you can do |
|---|---|
| **Merged** | **Remove** takes away the folder and the local branch. **Remove N merged** does it for all of them |
| **Not merged**, **Merge request closed**, **No new commits** | **Remove** takes away the folder. The branch stays |
| **An agent works**, **Waits for your answer** | It stays |
| **N changes not committed**, **N commits not pushed** | It stays: this work is only on this computer. In a repository with no remote, the commits that the main checkout does not have count |
| **A T3 Code project uses it** | It stays |

- Prompt Factory checks each worktree again before it removes it, and git does its own check too. Files that git ignores (`node_modules`, `.env`) do not count as changes, and they go with the folder.
- **Remove after the merge** (off by default) does the same by itself about 5 minutes after GitLab merged the merge request. It takes only merges after you turned it on, and it needs a [GitLab](#gitlab) connection. The ticket's timeline shows each removal.
- When you write in the T3 Code thread again, T3 Code makes the worktree again: from the branch, or from the default branch when the branch is gone.
- The size is the space that you get back. Files that a package manager shares with other folders (hard links) do not count.

## Web access

**Settings → App → Web access** serves the board to browsers, for example on a laptop or a phone. The browser gets the same board, ticket panel, start dialog and settings as the window, and it updates live. The browser talks to Prompt Factory, so the app must keep running (its window can be [hidden](#work-in-the-background)). The same server can also take tasks from bots and AI agents: see [MCP for bots and agents](#mcp-for-bots-and-agents).

- **Serve the board to browsers** turns the browser part on or off. Changes on this page apply at once, and Prompt Factory starts the server again when it starts.
- **Who can connect**: *This computer only* (`127.0.0.1`, the default) or *All networks of this computer* (`0.0.0.0`). **Port**: default 7437.
- **Copy access link** copies `http://<address>:<port>/?token=…` for each address of this computer (the network address, the Tailscale address when there is one, and `127.0.0.1`). The link signs the browser in once, with a cookie; then the plain address works. The sign-in page also takes the link or the token.
- **New token** signs out all browsers. Use it when a link went to the wrong person. The token is kept in the system keyring.

**The access link gives full control.** A person with the link can do all that you can do in the window: start agents, run your shell actions, comment in Jira and merge in GitLab. The server uses plain HTTP, so use it only on a network that you trust, or through Tailscale, a VPN or an HTTPS reverse proxy. Each request needs the token, requests from other sites are refused, and the page cannot be put in a frame on another site.

Some things work only in the window: opening a worktree folder, desktop notifications, the saved secret header of a webhook, and Settings → App → System and Web access. In a browser, links open in a new tab, attachments download, and the tab title shows the needs-you count. On a touch screen, a swipe scrolls the board and a tap opens a card. To drag a card, hold it still for a moment until it lifts, then move it. Near the edge of the board, the board scrolls, so you can reach a lane that is off the screen. The **⋯** menu of a ticket also has **Move to**. On a phone (and in windows narrower than 720 px), dialogs and the ticket panel fill the screen, and their content is in one column, so nothing scrolls sideways. A confirmation stays a small card. On a phone (narrower than 560 px), the layout is tighter: smaller type, padding and cards, so more of the board shows. In Add from Jira and Add merge requests, a filter menu opens at the bottom of the screen.

## Work in the background

Agents, Autopilot and web access need Prompt Factory to run, but not its window. **Settings → App → System** has these settings. They apply at once.

- **When I close the window**: **Ask while something works** (the default), **Keep running in the background**, or **Quit**. With the default, Prompt Factory asks when an agent works, Autopilot is on or web access is on. In all other cases it quits.
- **Start when I sign in**: it starts with no window (`prompt-factory --background`). Linux gets a file in `~/.config/autostart`, macOS a launch agent, and Windows an entry in its startup apps.
- **A ticket needs you** and **New review comments** (on by default), and **An agent finished** (off by default): the desktop notifications. The window that has the focus shows only its toast.
- **Also run an action**: each notification also runs one of your webhooks or shell commands, for example to send it to Slack or to your phone. It runs also when the window has the focus. Use `{{message}}` in the webhook's body (`{"text": "{{message}}"}` for Slack), or `$HANDOFF_MESSAGE` in a command.
- **Send a test** shows a notification now. If you do not see it, look at the notification settings of your system.

The icon in the tray (the menu bar on macOS) opens the window, lists the tickets that wait for you, and pauses Autopilot on all boards. A second start of Prompt Factory shows the window of the first one. On a Linux desktop with no tray, that is the way back to a hidden window. The icon on Linux needs `libayatana-appindicator`.

## MCP for bots and agents

A bot or an AI agent (Claude Code, Codex, T3 Code, a chat bot, a script) can add tasks and Jira tickets to your boards and follow them, through MCP (the Model Context Protocol).

1. In **Settings → App → Web access**, turn on **Accept MCP connections from bots and agents**. It uses the same address and port as the browsers, and it works also when **Serve the board to browsers** is off.
2. Set **New tasks go to**: the board and the lane of a new task when the bot names none. A Jira ticket uses the board only: its lane is the lane of its Jira status.
3. Click **Copy MCP config** next to the address that the bot can reach, and give it to the bot. It is the usual MCP client config:

```json
{
  "mcpServers": {
    "prompt-factory": {
      "type": "http",
      "url": "http://192.168.1.20:7437/mcp",
      "headers": { "Authorization": "Bearer pfm_…" }
    }
  }
}
```

For Claude Code, the same in one command: `claude mcp add --transport http prompt-factory http://192.168.1.20:7437/mcp --header "Authorization: Bearer pfm_…"`.

The bot gets these tools:

| Tool | What it does |
|---|---|
| `list_boards` | The boards and their lanes, and the default board and lane. A lane with `"autopilot": true` starts an agent on each task in it. |
| `create_task` | Adds a local task (for work that is not in Jira): title, description (Markdown, the agent reads it), type, priority, labels, board, lane. A board or lane can be its id or its name. |
| `add_jira_tickets` | Adds tickets that are in Jira to a board, by key or link (50 at most in one call). The card is the Jira ticket itself, as with **Add from Jira**. With no lane, it goes to the lane of its Jira status. A ticket that the board has already stays in its lane. |
| `get_task` | A card on a board (a task or a Jira ticket): its lane, the state of its agent, the agent's question, its merge request, and for a task its description and comments. |
| `list_tasks` | The tasks that bots made and the Jira tickets that they added, newest first. It can show one board, or one lane. |
| `move_task` | Moves a task that a bot made, or a Jira ticket that a bot added, to a different lane. The lane's steps run, as for a move by you. When Jira does not follow, the answer says why. |
| `comment_task` | Adds a comment to a task that a bot made, not to a Jira ticket. The comment does not go to the agent. |
| `answer_question` | Answers the question of the agent of a task that a bot made, or of a Jira ticket that a bot added. |

- **What a bot can change.** A bot adds tasks and Jira tickets, and it can read any card. It moves a card and answers its agent only when a bot made the task or added the Jira ticket to that board. It cannot change settings or your cards, and it cannot open the board or the browser commands. A Jira ticket that you remove and add again yourself is your card.
- **Jira.** A bot sees only the Jira tickets that you can see. To add a ticket does not change it in Jira. When a bot names a lane, or moves its card later, the ticket can also move in Jira, by the same board setting as for a move by you.
- **Agents.** A card that a bot puts in Autopilot's lane (with `create_task`, `add_jira_tickets` or `move_task`) starts an agent, as a card that you put there does. Give the MCP config only to bots that you trust with that.
- **The bot's name.** The task panel shows "Reported by *name* (bot)", and the bot's comments have the same name. The name is the one that the MCP client gives when it connects.
- **The MCP token** is not the access token of the browsers, and the browsers' link does not open MCP. **New MCP token** stops all bots until you give them the new config. The token is kept in the system keyring.
- Under the address, Settings shows how many bots called in the last 24 hours, and the last call. Prompt Factory forgets this when it stops.
- The server speaks MCP over Streamable HTTP (versions 2024-11-05 to 2025-11-25). It answers with JSON only, and sends no event stream. It has tools only: no resources and no prompts.

## GitLab

Connect GitLab in Settings → Connections → GitLab with its URL and a personal access token with the `api` scope. Prompt Factory keeps the token in the system keyring.

When a ticket enters a lane with the step **Open a merge request** (for example Done, after QA passes), or when you click **Open merge request** in the ticket panel:

1. The implementation agent pushes its branch (`git push -u origin <branch>`) and reports the remote URL.
2. Prompt Factory finds the GitLab project from the remote URL, and opens a merge request to the base branch. The title is `KEY: summary`. The description has the ticket link and the agent and QA summaries. If an open MR for the branch exists, Prompt Factory uses it.
3. Prompt Factory adds the MR link to the Jira ticket as a comment.

Every 60 seconds Prompt Factory reads each open MR: its state, pipeline and approvals. Cards and the panel show them, for example `!13 · Pipeline passed · 1 of 2 approvals`.

## Which repository

There is no mapping from Jira projects to repositories. The start dialog has a **Repository** field:

- **Agent finds it** (default). The thread starts in T3 Code's *No project*, so it gets an empty scratch folder. The agent calls `t3_project_list`, compares the repositories with the Jira project and the ticket, and makes a git worktree for its branch inside its scratch folder. The main checkout does not change. If no repository is a clear match, the agent asks you. It reports the repository, worktree, branch and base branch in its result. The QA agent also starts in *No project* and checks the branch out in a detached worktree, which it removes at the end.
- **A T3 Code project.** T3 Code makes the worktree from the base branch you choose, as before.

*No project* must exist in T3 Code. If it does not, start one thread with no project in T3 Code one time.

## Look

Prompt Factory uses the T3 Code style: the same sidebar shell, controls, type and icons. `DESIGN.md` records the design rules.

**Settings → App → Appearance** has the same settings as T3 Code's Appearance page:

- **Theme.** The default is *Same as T3 Code*: Prompt Factory reads your current T3 Code theme from `~/.t3/userdata` and makes its colours from it in the same way T3 Code does. It changes when the Prompt Factory window gets focus. You can also pick a theme for Prompt Factory only.
- **Mode** (system, light or dark), **Contrast** (50–200%) and **Panel animation** (0–400 ms).
- **Compact view.** The phone layout on a large screen: smaller text and controls. Phones always use it.
- **Interface font** and **size**, **Code font** and **size**, **Font smoothing** and the **Timestamp format** (locale, 12-hour or 24-hour).

### Themes are files

A theme is a JSON file. Prompt Factory reads these folders when it starts, when its window gets focus, and when you click *Read the files again*. If two files have the same id (the file name), the first folder wins:

1. Your themes: `~/.config/handoff/themes/` (*Open themes folder* opens it).
2. The stock themes: `~/.local/share/handoff/themes/`. `scripts/install.sh` copies the files from `themes/` in this repository to it. The app also has a copy of these files in its binary, so the stock themes are there when you install from a `.dmg`, `.msi` or `.exe`. A file in a folder wins over the copy.
3. Your T3 Code custom themes: `~/.t3/userdata/themes/`.

To make a theme, copy a file from `themes/` to your folder, change its name and colours, and click *Read the files again*. `themes/README.md` gives the format and each colour role. A file with an error shows in a list with the reason, and the other themes still work.

On a phone the top bar shows only a spinner while agents work, and the search takes the rest of the row. On a phone and in the compact view, the needs-you button shows only its count.

The sidebar shows **Needs you** (questions, approvals, QA failures), **Agents at work** and your Jira **Projects**. Press `/` to search.

## The ticket panel

Drag the left edge of the panel to make it wider or narrower. Double-click the edge for the default width (520 px). Prompt Factory keeps your width. The panel opens over the board and the bar over it, from the top bar to the bottom of the window, so the board keeps its lane widths.

The top of the panel shows one card with the current state and the next step:

| State | Card | Action |
|---|---|---|
| Not started | — | Start agent |
| Agent or QA works | Harness and repository | Stop in T3 Code |
| Question from the agent | The full question | Answer in the box at the bottom of the Thread tab |
| Approval needed | — | Open in T3 Code |
| No code change needed | The agent's evidence (for example, the commit that already fixed it) | Mark as done, or answer to ask for a change |
| Implementation done, QA off | — | Start QA |
| QA passed | Branch, or the merge request | Open merge request (with GitLab) |
| QA failed and Prompt Factory stopped | Why it stopped, the findings with their evidence (each with Dismiss), the notes | Send findings back, Mark as done, Copy branch, Open worktree. When you dismiss all findings: Mark as done, Run QA again |
| Error | One sentence; the raw error under **Details** | Ask for the result again, Start over |
| Stopped | When you stopped it | Continue, Start over (QA: Run QA again) |

The links to Jira and to the agent threads in T3 Code are under the title. Click the ticket key to copy it. Actions you use less often (Run QA again, Mark as done, Start over with a new agent, Move to, Settle agent threads, Remove from the board) are in the **⋯** menu.

The message box is in the Thread tab. It shows in full while the agent works, waits for your answer or stopped. In the other states, click **Message the agent…** to send it more work.

The panel has these tabs:

- **Thread**: the agent thread of the card's lane (see above). It shows when the card has an agent thread, and the panel opens on it while an agent works, waits for you or stopped.
- **Activity**: the steps of the agent run, and the stages and lane actions that ran.
- **Ticket**: the Jira fields (with the reporter and the date the ticket was created; these also show under the title), the description with its images, and the attachments. Click an image to see it large (left and right arrow keys move between images). Other files open in their own app. Files that can run code (for example `.sh`, `.desktop`, `.exe`) are not opened: Prompt Factory opens their folder.
- **Comments**: all Jira comments, oldest first, with their images. For each comment:
  - **Reply**: the box at the bottom answers that comment and mentions its author, so Jira tells them.
  - **Send to agent**: the implementation agent gets the comment as more work, on the same branch. Not while an agent works.
  - **Start agent with this**: when no agent runs yet, the start dialog opens with the comment added to the instructions.
  - Copy, Open in Jira, and Delete (your own comments only). To edit a comment, open it in Jira: Prompt Factory shows comments as plain text, so an edit here would lose their formatting.

  Write a new comment in the box at the bottom. `Ctrl+Enter` posts it.

Prompt Factory reads the comments and attachments when you open a ticket, and again after one minute. **Refresh** on the Comments tab reads them now. Jira needs your credentials for each file, so the backend downloads the files (only from your Jira site) and keeps recent images in memory. Files you open are kept in `~/.cache/handoff/attachments`.

## Prompt templates

**Settings → Agents → Prompts** has the templates of the messages to the agents:

- **Implementation agent**: its first message. The start dialog shows the result, and you can still change it there for one ticket.
- **QA agent**: its message. QA starts by itself, so this is exactly what the QA agent gets.
- **Finding reviewer**: how it decides which QA findings go back to the developer.
- **Stand-in**: which questions of the agents it answers for you, and which ones wait for you.

The default templates ask the agents to prove their work:
- **Implementation agent:** make the smallest change for the case in the ticket. For a bug, reproduce it first and see the same reproduction pass after the fix. Add one focused test that fails without the change, run the checks that CI runs, and run the app for a UI or runtime change (tests with mocks are not proof). Its summary says how it proved the change. Before it says that the code already does what the ticket asks, it fetches and checks the remote base branch. A question to you is one line, then options with its recommendation first.
- **QA agent:** check that the developer's proof covers every change in the diff, reproduce a bug on the base branch, and run a UI or runtime change.

A template is plain text with placeholders, such as `{{ticket}}` (the whole ticket), `{{key}}`, `{{summary}}`, `{{description}}`, `{{comments}}` or `{{labels}}`. The QA template also has `{{implementation}}` (where the change is and how to see it), `{{previous_findings}}` (from round 2), `{{round}}`, `{{branch}}`, `{{base_branch}}` and `{{developer_summary}}`. The finding reviewer's has `{{findings}}`, `{{qa_summary}}`, `{{previous_findings}}` and `{{round}}`. The stand-in's has `{{question}}`, `{{asker}}`, `{{work}}` (the developer's summary and the folder of its code), `{{branch}}` and `{{developer_summary}}`. Click a placeholder to insert it, and hold the pointer on it to read what it gives. An unknown placeholder stays as text.

Prompt Factory adds the rules that the workflow needs after the template: for the implementation agent, the branch, worktree, commit and report rules; for the others, the report rules (what each decision does, and that the stand-in must not change files). You cannot change these. **Preview** shows the message for a real ticket, with the fixed part after it. If a template leaves out the ticket (no `{{ticket}}` or `{{description}}`), or a part that its agent cannot work without (for example `{{implementation}}` for QA, `{{findings}}` for the finding reviewer, or `{{question}}` for the stand-in), Prompt Factory adds that part at the end, and the page tells you.

**Reset to default** puts back Prompt Factory's template. A template that is the same as the default is saved as "default", so a better default in a later version reaches you.

## About

**Settings → App → About** shows the version, if there is a [newer one](#new-versions), the build time, the build type (release or debug), the git commit of the build, the Tauri version, and the data and cache folders. **Copy build information** copies all of it in one line for a bug report.

## Debug mode

Start Prompt Factory with `prompt-factory --debug` (or set `HANDOFF_DEBUG=1`) to find problems quickly. Debug mode is the same app, with your normal settings, logins (the system keyring), boards and runs, so it shows the problems of your real work. Quit the normal Prompt Factory first: both use the same files. Debug mode adds two things:

- **A log.** `~/.local/share/handoff/logs/handoff.log` (the log of the previous start is `handoff.1.log`). It also goes to stderr. It records:
  - Jira and GitLab requests: method, path, status, time and size, with the start of the body when a request fails
  - each T3 CLI call: arguments, exit code, time, and stderr on failure
  - run changes (phase and timeline events), lane actions and their results, and Jira syncs
  - requests to the web server
  - each UI command with its arguments, time and error, JavaScript errors, rejected promises, and `console.error`. A browser's lines start with `[browser]`.

  Known tokens, the token of a login link, and arguments named like `token`, `secret`, `value`, `code` or `password` are replaced with `‹secret›` or `‹hidden›`.
- **Settings → App → Debug.** It shows the log live, with an **Errors** filter. **Copy report** copies the versions, the connections, the runs, the settings (prompt texts as their size) and the last 300 log lines, ready for a bug report or a chat. **Open the inspector** opens the WebKit inspector of the window. A red **Debug** badge in the top bar opens this page.

## How it talks to T3 Code

This app uses the `t3` CLI, which talks to the running server. Only to read a thread, it uses an MCP session that the CLI issues, because the CLI does not give the agent's steps:

| Need | Command |
|---|---|
| Start an agent | `t3 thread start --provider --model --option [--worktree <base> --branch <new>] --output-schema <file> --wait --json <project> -` |
| Answer, send findings | `t3 thread send --output-schema <file> --wait --json <thread> -` |
| Send a message while the agent works (its next turn) | `t3 thread send --json <thread> -` |
| Thread state | `t3 thread show --json` |
| Find a new thread's link | `t3 thread list --project <id> --json` |
| Settle a thread | `t3 thread settle --json <thread>` |
| Read a thread's messages and steps | `t3 auth session issue --subject mcp-client --scope orchestration:read --ttl 5m --label "Prompt Factory" --json`, then the MCP tool `t3_thread_read` on the server's `/mcp`, then `t3 auth session revoke <id>` |

The session can only read, and its token stays in memory: it is not logged or saved. Since T3 Code 0.1.18, the MCP endpoint refuses to send to, stop or settle a thread with full access, and the CLI has no stop command. So you stop an agent in T3 Code. Prompt Factory sees the status `interrupted` of the turn and shows **Stopped**.

A message that waits is a newer run of the thread: `latestRunId` is not the `runId` of the turn that ended. Then Prompt Factory waits for that run and asks the agent for its result again.

Every agent turn must return JSON that matches a schema (`src/prompts.rs`):

- Implementation: `{ result: "done" | "needs_input", summary, question, repository, worktree, branch, base_branch, replies[{ finding, status: "fixed" | "wont_fix", reason }] }`
- QA: `{ verdict: "pass" | "fail", summary, reviewed_commit, findings[{ text, severity: "blocker" | "minor", requirement, evidence, repeat_of }] }`. Prompt Factory decides the verdict from the blockers.
- Finding reviewer: `{ decisions[{ finding, decision: "send" | "note" | "drop", reason }] }`

The CLI has no `project list`, so the app reads projects from T3 Code's state database (`~/.t3/userdata/statev2.sqlite`) in read-only mode. Harnesses and models come from the provider lists that T3 Code keeps in `~/.t3/caches/<provider>.json` (the models of its model picker), with `~/.t3/userdata/settings.json` for the provider names and on/off. `~/.t3/userdata/model-manifest.json` hides old (`legacy`) models, and it gives the list for a provider with no list yet.

## Restarts

Runs are saved in `~/.local/share/handoff/runs.json`. If the app stops while an agent works, the agent continues in T3 Code. When the app starts again, it checks each thread. When a thread is done, the app asks that agent for its result in the required format and continues the workflow. If you answer or continue an agent inside T3 Code, the app sees the new run and follows it.

When a saved file (settings, runs, tasks or a log) has an error, for example after a hand edit, Prompt Factory does not overwrite it. It moves the file to `<name>.bad-<date-time>` in the same folder, starts without it, and shows the path in a red banner. Correct the file and put it back while the app is closed.

## Code

| File | What it does |
|---|---|
| `src/main.rs` | Tauri commands |
| `src/engine/` | The workflow. `model.rs` and `state.rs`: the runs and the shared state. `lanes.rs`, `moves.rs`: the lane of a card, its moves and the lane steps. `dispatch.rs`, `turns.rs`, `qa.rs`, `talk.rs`: the agents. `mrs.rs`, `reviews.rs`: merge requests and their review comments. `connect.rs`, `sync.rs`, `issues.rs`: Jira and GitLab. `watch.rs`: the background loops |
| `src/actions.rs` | Your own lane actions (agent, shell command, webhook) and their log |
| `src/removing.rs` | Takes cards off a board, and puts them back (Undo) |
| `src/adding_mrs.rs` | Add merge requests: the GitLab search and the cards that the user picks |
| `src/sources.rs` | Board sources: the cards of GitLab merge requests, read each minute |
| `src/stages.rs` | Stages: the message, the output schema from the result fields, the run and its outcome |
| `src/boardfile.rs` | Board files: export, import (with the safety rules and the preview notes), and the built-in templates in `templates/` |
| `src/effects.rs` | Stage effects: the items of a result list as merge request comments or Jira issues, after the user's click |
| `src/jira.rs` | Jira REST client (Cloud and Data Center), ADF to text, comments and attachments |
| `src/files.rs` | Jira attachments: the `jira-file://` address for images, the image cache, local copies to open |
| `src/t3.rs` | T3 Code CLI client, projects, harnesses, branches |
| `src/notices.rs` | What waits for you: the window title, the desktop notifications and the action that they run |
| `src/background.rs` | The tray icon, the close button and the start with no window |
| `src/worktrees.rs` | The list of the agents' worktrees, the checks before a removal, and the removal after the merge |
| `src/updates.rs` | New versions: the daily question to GitHub, and the installer for this system |
| `src/autopilot.rs` | Autopilot: ticket pick-up, tries after a failure, the move after failed QA, the limits and the log |
| `src/setup.rs` | The setup checklist: install T3 Code, its service, agent sign-in checks, the repository scan, `t3 doctor` |
| `src/gitlab.rs` | GitLab REST client: projects, merge requests, pipelines, approvals |
| `src/prompts.rs` | Agent instructions, prompt templates and placeholders, output schemas |
| `src/config.rs` | Settings file and token storage |
| `src/themes.rs` | Theme files: the folders, the checks, the list for Settings → App → Appearance |
| `src/web.rs` | Web access: the HTTP server, sign-in, commands and live updates for browsers |
| `src/mcp.rs` | MCP for bots and agents at `/mcp`: the token, the sessions and the tools |
| `src/debug.rs` | Debug mode: the log and its secret masking |
| `src/http.rs` | One request to Jira, GitLab or GitHub, with its lines in the debug log |
| `ui/` | Board UI (plain HTML/CSS/JS, no build step). `index.html` loads the scripts in order: they share one global scope, `core.js` is first and `boot.js` is last. A new script also goes in `FILES` in `src/web.rs` (a test checks this) |
| `themes/` | The stock theme files (JSON) and their format |

## Limits

- The Thread tab and the message box need a running T3 Code. The tab shows the thread's newest steps; earlier steps are in T3 Code.
- Prompt Factory cannot stop an agent. Stop it in T3 Code.
- An effect that sends to GitLab or Jira and loses the answer (the comment or issue was made, but the network failed) shows as failed. A send again can make that item twice. Check the merge request or the Jira project first.
- An approval request from an agent (not a question) must be answered in T3 Code. The card shows "Waiting for approval".
- QA checks the committed branch, so the implementation agent must commit its work. The instructions tell it to.
- GitLab: Prompt Factory opens merge requests only for repositories whose `origin` is on the connected GitLab. For other remotes, the panel shows an error and the branch stays pushed.
