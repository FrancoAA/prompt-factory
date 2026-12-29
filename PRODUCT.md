# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

(A Tauri 2 desktop app. The page is plain HTML, CSS and JS in `ui/`. No build step.)

## Users

One developer who has Jira tickets and runs coding agents in T3 Code on the same computer. The board is open next to T3 Code during the work day.

## Product Purpose

Show the user's T3 Code threads as a board, and start new threads from Jira tickets with one drag. Success: the user sees in one look which thread needs them, and starts five tickets in less than a minute.

## Positioning

A thin layer between Jira (the work) and T3 Code (the agents). It has no chat, no diff view and no second list of tasks. It links to both.

## Capabilities and Constraints

- A lane is the state of the thread. The app never stores a lane, and the user cannot make lanes.
- A drop is an order. A drop that is not possible says why.
- Reading goes through T3 Code's MCP endpoint, writing through the `t3` command. The app does not go around a limit of T3 Code.
- Jira status names are never in the code. Proposals come from Jira's status categories, and the user chooses.
- There is no mapping from Jira projects to repositories. The app remembers the last choice, and the agent can find the repository itself.

## Brand Commitments

- It must look like a part of T3 Code: its type, its controls, its density and the user's current theme.
- UI text is ASD-STE100 Simplified Technical English. One short sentence says what happens. The details go in the README.

## Evidence on Hand

No customer data. Tests use a stand-in Jira, GitLab and T3 Code with sample tickets (PAY-241).

## Product Principles

1. Show what needs the user first. Everything else is quiet.
2. Say what a drop does before the user lets go.
3. A start and a message ask first. Done has an Undo.
4. When T3 Code has it, link to it.
