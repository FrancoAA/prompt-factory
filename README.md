# Prompt Factory 2

<img src="icons/icon.png" alt="The Prompt Factory logo: a tired cat in a tie next to a factory that says >..." width="112">

Your T3 Code threads as a board, with your Jira tickets next to it. A desktop app (Rust and Tauri 2).

This is the branch `v2`: a new app, not the next version of the app on `master`. Both can be on one computer and run at the same time. See [Two apps in one repository](#two-apps-in-one-repository).

## The idea

- **A card is a thread in T3 Code.** The board shows all your threads, also the ones that you start in T3 Code itself.
- **A lane is a fact.** It is the state of the thread. The app never stores a lane.
- **A drag is an order.** You drop a card on a lane, and the agent or T3 Code gets the order. The card moves when T3 Code says that the state changed.
- **No chat in the app.** The arrow on a card opens the thread in T3 Code.

| Lane | The thread | What a drop does |
|---|---|---|
| **Working** | An agent works, or the start waits for a free agent | A ticket starts a thread. A card gets a message. |
| **Needs you** | It asks a question, needs an approval, or failed | Nothing. T3 Code decides. |
| **Ready to check** | The agent finished | Nothing. T3 Code decides. |
| **Merge request** | It has an open merge request | A card from Ready to check: the agent opens the merge request. |
| **Done** | It is settled (the last 7 days) | The thread settles, and the ticket moves in Jira. |

The right mouse button on a card (or `Enter`) shows the same orders as a menu.

## Jira

The list on the left has your Jira tickets. Search with words, ticket keys or links, or use the ten filters. A filter can also exclude values. A ticket that has a card is not in the list.

1. Check the tickets that you want.
2. Drag them to **Working**, or click **Start…**.
3. In the dialog, choose the project of each ticket, the agent, the branch and the prompt. **Agent finds it** means that the agent looks for the repository itself.

Each ticket gets its own thread, its own git worktree and its own card. When you start more threads than **Agents at the same time** (Settings), the others wait in Working.

The app can move a ticket in Jira when its thread starts, when you drop its card on Done, and when its merge request is merged. You choose the status one time for each Jira project. The app does not know status names; it reads them from Jira.

Drag the edge of the list to change its width. `Ctrl+B` hides it.

## The prompt

The pencil on the Working lane opens the default prompt. Each ticket that you start gets this text, with the placeholders filled: `{{ticket}}`, `{{key}}`, `{{summary}}`, `{{url}}`, `{{type}}`, `{{priority}}`, `{{project}}`, `{{labels}}`, `{{components}}`, `{{description}}` and `{{comments}}`. You can change the prompt for one start in the dialog. A prompt with no ticket placeholder still gets the ticket at its end.

The app adds the rules for the branch, the commits and the questions after your text, so your text cannot break them.

## T3 Code

T3 Code must run on the same computer. The app was tested with T3 Code 0.1.18.

- **Reading:** the app reads the threads from T3 Code's MCP endpoint every 3 seconds, with a session that can only read. It ends the session when it closes.
- **Writing:** the app starts, messages and settles threads with the `t3` command.
- The app cannot stop an agent, because `t3` has no command for that. Stop it in T3 Code.
- The app wears the theme and the fonts of T3 Code.

## GitLab

Optional (Settings). With a token that has `read_api`, a card in Merge request shows the pipeline, the approvals, the comments and the conflicts. The app only reads GitLab.

## Install

Linux: `scripts/install.sh` builds the app and installs it as `prompt-factory-2` for your user. `scripts/install.sh --uninstall` removes it. You need Rust and [the packages that Tauri needs](https://v2.tauri.app/start/prerequisites/).

The first start asks for your Jira login. When Prompt Factory 1 is on this computer, one button copies its login. The app only reads the files of Prompt Factory 1.

## Files

| What | Where (Linux) |
|---|---|
| Settings | `~/.config/prompt-factory-2/config.json` |
| Which thread belongs to which ticket, and the queue | `~/.local/share/prompt-factory-2/data.json` |
| Tokens | The system keyring. With no keyring: files in the settings folder that only you can read |

## Development

```sh
cargo test --features bridge
cargo clippy --all-targets --features bridge
cargo run            # the window
prompt-factory-2 --debug   # writes ~/.local/share/prompt-factory-2/logs/app.log
```

With the feature `bridge`, `PF2_BRIDGE=8770 cargo run --features bridge` shows no window: it serves the page to a browser on this computer, for tests. A release does not have this feature.

| File | What it does |
|---|---|
| `src/board.rs` | Reads T3 Code, and makes the cards and the lanes |
| `src/starts.rs` | The queue of starts |
| `src/orders.rs` | What a drop does |
| `src/prompts.rs` | The texts that the agents get |
| `src/t3.rs`, `src/jira.rs`, `src/gitlab.rs` | The three services |
| `src/search.rs` | The Jira search and its filters |
| `src/app.rs`, `src/api.rs` | The state, and the commands of the page |
| `ui/` | The page: plain HTML, CSS and JavaScript, no build step |

## Two apps in one repository

| | Prompt Factory 1 | Prompt Factory 2 |
|---|---|---|
| Branch | `master` | `v2` |
| Program | `prompt-factory` | `prompt-factory-2` |
| Folders and keyring | `handoff` | `prompt-factory-2` |
| Tags | `v0.*` | `v2.*` |
| GitHub release | normal | always a **pre-release** |

- Do not merge `v2` into `master`, or `master` into `v2`. To take one fix to the other branch, use `git cherry-pick`.
- A release of version 2 must be a pre-release. Version 1 reads the "latest" release of this repository to tell its users about an update, and GitHub does not count pre-releases.
