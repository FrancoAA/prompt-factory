# Prompt Factory board files

A board file is a Prompt Factory board as JSON: its lanes, the Jira statuses of each lane, what runs when a card enters a lane, its agent stages and their effects, and its GitLab sources. Prompt Factory imports it with **New board → From a file**. The import shows a preview first, and nothing on the new board runs by itself until the user turns it on.

This guide is for people and for agents that write board files.

## The file

```json
{
  "promptFactory": "board",
  "version": 1,
  "board": { ... },
  "actions": [ ... ]
}
```

- `promptFactory` is always `"board"`, and `version` is always `1`.
- `board` is the board (below).
- `actions` lists the custom actions that the lanes use (see Custom actions). Usually it is empty: use stages for agent work.

## Rules for a good board

1. **Use only the Jira statuses that exist.** Each company names its statuses in its own way. Copy the names from the list of statuses that you get, in lower case. Never invent a status name, and never use a status name to guess what a status means.
2. **Place each status.** Each status of the board's projects goes in exactly one lane (`statuses`), or in `noLane` (its tickets do not show on the board).
3. **Do not close tickets unless the user asks.** A status in Jira's `done` category closes the ticket. Put it in the lane that shows finished work, and also in that lane's `viewOnly`, unless the user says that the board must close tickets.
4. **A move sets only what the lane lists.** A move to a lane sets the lane's `dropStatus`, else the first status in `statuses` that is not in `viewOnly` and that Jira allows. Put the status that a move must set first, or set it as `dropStatus`.
5. **Keep it small.** Use the fewest lanes, stages and steps that do what the user asks. Do not add features that the user did not ask for.
6. **Prefer stages to custom actions.** A stage is an agent step with result fields and outcomes. Add a shell or webhook action only when the user asks for one, and give its full command or address.
7. **Nothing sends without the user.** Each effect has `"ask": true`. A source has `"runSteps": false` unless the user asks that new cards start their lane's steps.
8. **Ids** are lower case letters, digits and dashes (`code-review`). Result field and outcome names are lower case letters, digits and `_` (`risk_level`).

## The board

| Field | What it is |
|---|---|
| `name` | The board name, for example `"Release QA"`. |
| `icon` | One of `kanban`, `gitMerge`, `bug`, `shield`, `ticket`, `bot`, `zap`, `inbox`, `list`, `box`, `terminal`, `globe`, `server`, `eye`, `compass`. |
| `lanes` | The lanes, left to right. At least one. |
| `noLane` | Jira statuses (lower case) whose tickets do not show on the board. |
| `automation` | The agent pipeline (below). |
| `stages` | The board's agent stages (below). |
| `sources` | GitLab sources: each open merge request that a source finds is a card (below). |

A board file has no cards: the user adds them in the app with **Add from Jira** and **Add merge requests**. A `jql` field (from an older version) is not read. Do not write `id`, `filter` or `autopilot`: the import sets them. Autopilot is always off on an imported board.

## Lanes

```json
{ "id": "review", "name": "In review", "statuses": ["in review"], "viewOnly": [], "dropStatus": "", "label": "", "actions": [] }
```

| Field | What it is |
|---|---|
| `id` | The lane id. Steps, sources, and outcomes or pipeline fields that name one lane, use it. |
| `name` | The lane title on the board. |
| `statuses` | The Jira statuses (lower case) that the lane shows. A move to the lane sets one of them (rule 4). |
| `viewOnly` | Statuses of `statuses` that a move never sets. The lane only shows them. |
| `dropStatus` | The exact Jira status name that a move to the lane sets first. Empty: the first settable status in `statuses`. |
| `label` | Optional. Tickets with this Jira label show in the lane. When Jira has no status for the lane, Prompt Factory adds the label and removes it when the card leaves. |
| `actions` | The steps that run when a card enters the lane, in order. |

The lane roles come from the lanes' places and steps, not from their ids: the first lane is for new work, the lane with `startAgent` is where the implementation agent works, the lane with `startQa` is for QA (only when a lane has it: QA is optional), and the lane after a QA pass (else the last lane) is for finished work.

### Steps

```json
{ "action": "stage:review", "from": [], "comment": "" }
```

| `action` | What it does |
|---|---|
| `startAgent` | Opens the start dialog for the implementation agent (the user chooses the agent and starts it). When QA findings wait, it sends them back to the agent. |
| `startQa` | Starts the QA agent on the implementation agent's branch. |
| `openMr` | Opens a merge request for the agent's branch. |
| `comment` | Adds a Jira comment with the `comment` text. Placeholders work. |
| `stage:<id>` | Starts the board's stage with that id. |
| an action id | Runs that custom action (it must be in the file's `actions`). |

`from` is a list of lane ids: the step runs only for a card that comes from one of them. Empty: from any lane. A status change made in Jira runs no step.

## After the implementation and QA agents

```json
"automation": { "afterAgent": "@next", "afterPass": "@next", "afterFail": "@agent", "maxRounds": 2, "reviewFindings": true }
```

These fields matter only when a lane has `startAgent` or `startQa`; a board needs neither. Use the values above (they are the defaults) unless the user asks for something else. Each field is a place, a lane id, or `""` for "the card stays in its lane":

- `"@next"`: the lane to the right of the card's lane. On the last lane the card stays.
- `"@agent"`: the lane with `startAgent`.
- a lane id: always that lane.

The fields:

- `afterAgent`: when the implementation agent finishes. A lane with `startQa` there starts QA.
- `afterPass`: when QA passes. When a QA team tests the tickets after the QA agent, use `""`: the ticket stays in its QA status.
- `afterFail`: when QA finds blockers. A lane with `startAgent` sends them back to the agent.
- `maxRounds`: QA rounds before Prompt Factory asks the user (1 to 9).
- `reviewFindings`: a small reviewer agent checks each QA blocker before it goes back.

A move by the pipeline runs the steps of the new lane, but never starts the implementation agent again.

## Stages

A stage is an agent step of the board: a code review, a test plan, a triage, a bug report. A lane step `stage:<id>` starts it.

```json
{
  "id": "triage",
  "name": "Triage",
  "harness": { "provider": "", "model": "", "options": [] },
  "workspace": "none",
  "projectId": "",
  "prompt": "Read the ticket {{key}}: {{summary}}.\n\n{{ticket}}\n\nSay if a developer can start it now, and what is missing.",
  "fields": [
    { "name": "ready", "kind": "flag", "help": "True when a developer can start now.", "choices": [], "items": [] },
    { "name": "missing", "kind": "list", "help": "Each thing that is missing. Empty when it is ready.", "choices": [], "items": [] }
  ],
  "outcomes": [
    { "name": "ready", "when": "A developer can start now.", "lane": "planned", "wait": false },
    { "name": "needs_info", "when": "Something is missing.", "lane": "", "wait": true }
  ],
  "effects": []
}
```

| Field | What it is |
|---|---|
| `harness` | The agent. Leave `provider` and `model` empty: the user's implementation agent does the stage. |
| `workspace` | Where the agent works: `none` (no code), `ticket` (the worktree of the card's implementation agent), `repository` (a project to read; the user picks it after the import), `branch` (a new branch of a project; the user picks it), `mergeRequest` (the code of the card's merge request). |
| `projectId` | Always `""`. The user picks the project after the import. |
| `prompt` | The message to the agent. Placeholders work (below). Prompt Factory adds the earlier stage results of the card, the fields to fill and the outcomes. |
| `fields` | The values that the agent gives back. `kind`: `text`, `number`, `choice` (one of `choices`), `flag` (true or false), `list` (a list; each item has the `items` fields, or is a text when `items` is empty; one level only). |
| `outcomes` | The ways the stage can end. `lane`: `"@next"` (the lane to the right of the card's lane; the usual choice), a lane id, or `""` (it stays). `wait`: the card waits for the user ("Needs you"). |
| `effects` | What a result sends out, item by item, after the user clicks (below). |

### Effects

An effect sends one thing for each item of a result `list`:

```json
{ "id": "post-findings", "when": "changes", "kind": "mrComments", "list": "findings", "ask": true, "fileField": "file", "lineField": "line", "project": "", "issueType": "Bug", "titleField": "" }
```

- `kind: "mrComments"`: a comment on the card's merge request, on the item's file (`fileField`) and line (`lineField`).
- `kind: "jiraIssues"`: a Jira issue for each item. `project`: the project key (`""`: the card's project). `issueType`: the issue type name. `titleField`: the item field with the issue title.
- `when`: the outcome that sends it (`""`: any outcome).
- `ask`: always `true`. The user chooses the items and clicks.

## Sources

A source makes a card by itself for each open GitLab merge request that it finds. A board does not need one: the user can pick merge requests with **Add merge requests**. Add a source only when the user wants new cards with no click:

```json
{ "id": "my-reviews", "who": "reviewer", "projects": [], "labels": [], "drafts": false, "lane": "todo", "runSteps": false, "doneLane": "done" }
```

- `who`: `reviewer` (review requested from me), `assignee`, `author`, or `anyone` (all open merge requests of `projects`).
- `projects`: GitLab project paths, for example `group/app`. Empty: all projects (not with `anyone`).
- `labels`: labels that a merge request must all have. `drafts`: draft merge requests also make cards.
- `lane`: the lane of a new card. `doneLane`: the lane of a merged or closed one.
- `runSteps`: the steps of `lane` run when a card arrives. Keep `false` unless the user asks.

## Placeholders

Use them as `{{name}}` in stage prompts, comment steps and custom actions.

- The ticket: `ticket` (the whole ticket: key, title, link, type, priority, project, description and the newest comments), `key`, `summary`, `url`, `type`, `priority`, `project`, `labels`, `components`, `description`, `comments`.
- The work: `branch`, `base_branch`, `worktree`, `repository`, `developer_summary`, `qa_summary`, `status`, `lane`, `from_lane`.
- The merge request: `mr_url`, `mr_branch`, `mr_target`, `mr_author`, `mr_project`.

## Custom actions

Only when the user asks for one. A lane step names it by `id`.

```json
{ "id": "notify-chat", "name": "Notify the chat", "kind": "webhook", "url": "https://hooks.example.com/abc", "body": "", "secretHeader": "" }
```

- `kind: "agent"`: an agent with `prompt`. `postComment`: post its summary as a Jira comment. `readiness`: it also says if the ticket is ready.
- `kind: "shell"`: `command` runs on the user's computer, with the ticket in `HANDOFF_*` variables. `folder` and `timeoutMinutes` are optional.
- `kind: "webhook"`: an HTTP POST to `url`. `body`: JSON with placeholders (empty: Prompt Factory's own JSON of the ticket). `secretHeader`: the header name for a secret that the user enters later.

The import preview shows each shell command and webhook address in a warning.

## Check a file

`prompt-factory board check <file>` reads a file the same way as the import and prints the preview notes, or why the file is not valid. `prompt-factory board guide` prints this guide.

## Examples

The built-in templates are board files: `templates/mr-review.json` (merge request review with a Review stage and MR comment effects) and `templates/exploratory-testing.json` (test plans, exploratory tests and Jira bugs).
