---
name: prompt-factory-board
description: Write a Prompt Factory board file (.pfboard.json) from a description of a team's flow - lanes, Jira statuses, agent stages, effects and GitLab sources - and check it before the user imports it. Use when the user asks to make, design, change or fix a Prompt Factory board, lane setup or agent flow.
---

# Make a Prompt Factory board

Prompt Factory imports a board from a board file (**New board → From a file**). It shows a preview first, and nothing on an imported board runs by itself. This skill writes that file. Write the file only: never edit Prompt Factory's settings files.

## Steps

1. **Read the guide.** Run `prompt-factory board guide`. If the command is not found, read `docs/board-guide.md` of the Prompt Factory repository. Follow its rules exactly. The guide of the installed app wins over this skill.

2. **Get the Jira statuses.** Find the Jira project keys of the board (ask the user if the description does not say). Get the statuses and their categories of each project:
   - with a Jira or Atlassian tool, if you have one, or
   - `GET <site>/rest/api/3/project/<KEY>/statuses`, or
   - ask the user to paste them.

   Use only these names. Never guess a status from its name: each company names its statuses in its own way.

3. **Ask only what you must.** If the description leaves out something that changes the board (for example, must the board close tickets, or must a QA team test after the QA agent), ask one short question. For small choices, choose the simplest one and say so.

4. **Write the file** as `<board-name>.pfboard.json` in the folder that the user chooses (else the current folder). Use the fewest lanes, stages and steps that do the job. Each Jira status goes in one lane or in `noLane`. A done-category status goes in `viewOnly` unless the user wants the board to close tickets.

5. **Check it.** Run `prompt-factory board check <file>`. Fix each error and run it again. Then check by hand that each status name is one of the statuses from step 2, and that each status is placed: the command cannot read Jira.

6. **Tell the user** what the board does (the lanes, and what happens in each), each choice that you made for them, and how to import it: **New board → From a file**, then read the preview, then **Make the board**. After the import, the user must choose the T3 Code project of each `repository` or `branch` stage, and can turn on the source steps and Autopilot.

## Change a board

To change an existing board, ask the user to export it (**Settings → Export**), change the file, check it again, and import it as a new board. An import never changes an existing board.
