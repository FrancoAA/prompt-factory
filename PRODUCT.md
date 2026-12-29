# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

(A Tauri 2 desktop app on Linux. The UI is plain HTML, CSS and JS in `ui/`, shown by WebKitGTK. No build step.)

## Users

One developer who has Jira tickets assigned to them and runs coding agents in T3 Code on the same machine. They keep Prompt Factory open next to T3 Code during the work day, look at it often, and act on a ticket when an agent needs them.

## Product Purpose

Prompt Factory shows the user's assigned Jira tickets as a kanban board and hands tickets to T3 Code agents. Dragging a ticket to In Progress starts an implementation agent. When it finishes, a second agent does QA. Prompt Factory moves the ticket in Jira at each step. Success: the user only acts when an agent asks a question or QA fails.

## Positioning

It is a thin control surface over two tools the user already has: Jira (the work) and T3 Code (the agents). It does not replace either one; it links to both.

## Operating Context

- Jira Cloud (API token) or Data Center (personal access token), or no Jira: local tasks live only in Prompt Factory and work like tickets.
- T3 Code runs locally; Prompt Factory calls the `t3` CLI and reads T3 Code's data in `~/.t3`.
- There is no mapping from Jira projects to repositories. By default the agent finds the repository itself.

## Capabilities and Constraints

- Columns: To Do, In Progress, QA, Done. Jira statuses map to them; a label stands in for QA when the workflow has none.
- Agent states: implementing, needs input, finished, QA, passed, QA failed (needs you), failed, stopped.
- The app cannot stop an agent: the user stops it in T3 Code, and the card follows. Approval requests must be answered in T3 Code.

## Brand Commitments

- Prompt Factory must look like part of T3 Code: T3 Code's type, controls and density, and the user's current T3 Code theme colours (read at start from `~/.t3/userdata`), with the stock T3 Code palette as the fallback. (User decision, 2026-12-03.)
- Layout follows T3 Code's shell: a left sidebar and a slim header over the main area. (User decision, 2026-12-03.)
- The user writes in ASD-STE100 Simplified Technical English; UI copy follows it.

## Evidence on Hand

No real customer data. Tests use a local mock Jira with demo tickets (DEMO-1..3).

## Product Principles

1. Show what needs the user first; everything else is quiet.
2. One clear next step per ticket state.
3. Never hide what an agent did: link to the Jira ticket and the T3 Code threads.
4. Feel native next to T3 Code, not like a separate product.
