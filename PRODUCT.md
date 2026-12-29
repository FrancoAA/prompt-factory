# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

(A page inside the T3 Code desktop app: React and Tailwind, with T3 Code's own components.)

## Users

One developer who has Jira tickets and runs coding agents in T3 Code. The board is open during the work day.

## Product Purpose

Show the user's T3 Code threads as a board, and start threads from Jira tickets with one drag. Success: the user sees in one look which thread needs them, and starts five tickets in less than a minute.

## Positioning

A thin layer in T3 Code between Jira (the work) and the agents. It has no chat, no login and no settings page of its own when T3 Code has one.

## Capabilities and Constraints

- A lane is the state of the thread. The board never stores a lane, and the user cannot make lanes.
- A drop is an order. A lane that cannot take the drop does not react.
- Autopilot is a T3 Code workflow, so it continues without the window.
- Jira status names are never in the code. They come from Jira, and the user chooses.
- The changes in T3 Code's own files stay small, because T3 Code has a release about each week.

## Brand Commitments

- It must look like a part of T3 Code, in each theme that the user can choose.
- UI text is ASD-STE100 Simplified Technical English. One short sentence says what happens. The details go in the README.
- It must be clear that this is not an official T3 Code product.

## Evidence on Hand

No customer data. Tests use a stand-in Jira and a stand-in agent with sample tickets (PAY-241).

## Product Principles

1. Show what needs the user first. Everything else is quiet.
2. Say what a drop does before the user lets go.
3. The user stays on the board: threads and tickets open over it.
4. When T3 Code has it, use it.
