---
name: Prompt Factory
description: A Jira kanban that hands tickets to T3 Code agents, dressed as part of T3 Code.
colors:
  canvas: "#0a0a0a"
  surface: "#111111"
  surface-overlay: "#111111"
  text: "#f5f5f5"
  text-muted: "#818181"
  border: "#191919"
  input: "#1e1e1e"
  accent: "#346bf1"
  accent-fg: "#ffffff"
  sidebar: "#000000"
  row-selected: "#111111"
  warning: "#fe9a00"
  warning-fg: "#ffb900"
  error: "#fb414a"
  error-fg: "#ff6467"
  success: "#10b981"
  success-fg: "#34d399"
  qa: "#8b5cf6"
typography:
  display:
    fontFamily: "-apple-system, BlinkMacSystemFont, Inter Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "19px"
    fontWeight: 650
    lineHeight: 1.3
    letterSpacing: "-0.015em"
  title:
    fontFamily: "-apple-system, BlinkMacSystemFont, Inter Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "18px"
    fontWeight: 650
    lineHeight: 1.3
    letterSpacing: "-0.015em"
  section:
    fontFamily: "-apple-system, BlinkMacSystemFont, Inter Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "16px"
    fontWeight: 650
    letterSpacing: "-0.01em"
  headline:
    fontFamily: "-apple-system, BlinkMacSystemFont, Inter Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 600
    lineHeight: 1.38
    letterSpacing: "-0.005em"
  reading:
    fontFamily: "-apple-system, BlinkMacSystemFont, Inter Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.6
  body:
    fontFamily: "-apple-system, BlinkMacSystemFont, Inter Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.5
  label:
    fontFamily: "-apple-system, BlinkMacSystemFont, Inter Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 500
  overline:
    fontFamily: "-apple-system, BlinkMacSystemFont, Inter Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "11px"
    fontWeight: 650
    letterSpacing: "0.06em"
  badge:
    fontFamily: "-apple-system, BlinkMacSystemFont, Inter Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "11px"
    fontWeight: 500
  code:
    fontFamily: "JetBrains Mono Variable, ui-monospace, SF Mono, Menlo, Consolas, monospace"
    fontSize: "12px"
rounded:
  badge: "4px"
  control: "8px"
  card: "10px"
  panel: "12px"
  dialog: "16px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "20px"
components:
  button-primary:
    backgroundColor: "{colors.accent}"
    textColor: "{colors.accent-fg}"
    rounded: "{rounded.control}"
    height: "32px"
    padding: "0 11px"
  button-outline:
    backgroundColor: "{colors.input}"
    textColor: "{colors.text}"
    rounded: "{rounded.control}"
    height: "32px"
  input:
    backgroundColor: "{colors.input}"
    textColor: "{colors.text}"
    rounded: "{rounded.control}"
    height: "32px"
    padding: "6px 10px"
  card:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    rounded: "{rounded.card}"
    padding: "10px 12px"
  sidebar-row-selected:
    backgroundColor: "{colors.row-selected}"
    textColor: "{colors.text}"
    rounded: "{rounded.control}"
    height: "30px"
  dialog:
    backgroundColor: "{colors.surface-overlay}"
    rounded: "{rounded.dialog}"
---

# Design System: Prompt Factory

## Overview

**North star: part of T3 Code.** Prompt Factory must feel like a panel of T3 Code, not a separate product (user decision, 2026-12-03). It copies T3 Code's geometry, type, controls and shell, and by default it wears the user's current T3 Code theme. Settings → App → Appearance can give Prompt Factory its own theme, mode, contrast, fonts and the compact view (user decision, 2026-12-05).

Mode is Operate: a dense desktop tool the user checks many times a day. Scanability and one clear next step beat expression. Colour carries agent state only.

## Colors

The colour values are **not fixed**. `ui/theme.js` reads the user's T3 Code theme (`~/.t3/userdata/settings.json` → `defaultTheme`, then `themes/<id>.json`) through the backend command `t3_theme`, and builds the palette with a port of T3 Code's `createVividThemeColors` (canvas + accent → every role, contrast-solved). `src/themes.rs` lists the JSON files in the user's folder (`~/.config/handoff/themes`), the stock folder (`~/.local/share/handoff/themes`, from `themes/` in the repo), the copy of `themes/` in the binary (`BUILT_IN`, for installers that put no files on the disk) and T3 Code's `userdata/themes`, and the first file with an id wins. A file has `colors` (with an optional `variants.dark`), or T3 Code's `canvas` + `accent` seed. `resolve()` picks the palette: the theme chosen in Settings → App → Appearance, else the T3 Code theme. `withContrast()` moves the borders and the muted text toward the text colour (contrast over 100%) or toward the canvas (under 100%). The frontmatter shows T3 Code's stock dark palette, which `styles.css` uses until the theme loads. The theme updates when the window gets focus.

Roles (CSS variables), as in T3 Code: `--canvas`, `--surface`, `--surface-raised`, `--surface-overlay`, `--text`, `--text-muted`, `--border`, `--input`, `--focus`, `--accent`, `--sidebar*`, `--row-*`, `--warning*`, `--error*`.

Signal colours have one meaning each:
- **Accent (run)**: an agent is implementing. `--run-text`, `--run-surface`.
- **QA** (`--qa`, T3's companion action colour, accent hue + 50°): the QA agent.
- **Warning (amber)**: "your turn", and nothing else. Every state that waits for the user is amber: Waiting for you, Waiting for approval, Ready for QA, QA failed, Failed, Stopped. Not used for priority or column state.
- **Error**: only on the *icon* of a failure (QA failed, Failed), and on error alerts. Also the highest Jira priority.
- **Success** (fixed emerald, as in T3): QA passed, Done.

Muted text inside dialogs, menus and toasts uses `--text-muted-overlay`, solved against the overlay surface, so it keeps contrast there.

## Typography

Two families, both shipped in `ui/fonts` (SIL OFL 1.1), so Prompt Factory looks the same on every machine. Sans: as in T3 Code, the Apple system font on macOS and Inter everywhere else (`--font-sans`). Inter comes first in the stack, because WebKit reads `-apple-system` as the system font on every OS; `data-os="mac"` puts SF first on macOS. Mono: JetBrains Mono, for ticket keys, branch names, paths, JQL and prompt templates, always with ligatures off, so `!=` and `>=` show as the user types them. The user's T3 `fontFamilySans` and `fontFamilyCode` win when set.

Fixed px scale for dense UI. Contrast comes from size and weight, never from new colours:

- 19px / 650: the ticket panel title.
- 18px / 650: dialog titles.
- 16px / 650: section headings in Settings.
- 14px / 600: card titles, lane names (13.5px / 650). State card rows: 13.5px / 650.
- 14px / 400, line height 1.6 to 1.65: text you read: the description, comments, the agent's question.
- 13px / 400: body, QA findings (line height 1.5 to 1.55).
- 12px / 500: labels and controls; field labels 600.
- 11px / 650, capitals, 0.06em: sidebar section labels. 11px / 500: badges.

Exceptions: the connect title (20px) and initials inside 18–22px tiles (9–9.5px, a glyph, not text to read). Times use the locale's hour without a leading zero ("8:05 AM"). Weights 400, 500, 600 and 650 only. Tabular numerals for counts and times.

## Layout

T3 Code's shell: a 256px sidebar (224px under 1100px wide) and a main area with a 52px top bar, then the board bar (Add from Jira and New task). The sidebar starts with **Boards**: one row for each board (an 18px tile in the board's colour from `tileColor(id)` with its icon, the name, the card count), then a quiet **New board** row and **Stats**. Then **Needs you**, **Agents at work** (the runs of all boards; with two or more boards a small grey tag names the board, and the status text shortens first) and **Projects** (only with two or more projects), then the account at the bottom. The top bar's title is the board name. There are no status rows: the Jira sync time and its reload button are at the end of the board bar, and T3 Code or sync trouble shows as a banner over the board. Each board banner has a 26px ghost × at its top right; a closed banner comes back only when its problem changes. A new version of the app is news, not a problem: its banner (`.alert.new`) comes last, on the surface colour with a normal border, in one row: a download icon, "Prompt Factory 0.19.0 is available", **Download** (primary; not on Linux) and **What is new** (outline). It stays closed until the next version, and browsers do not get it. The top bar shows "N need you" first (amber button: opens the ticket that waits longest).

- Board: one column per lane (`--lanes`, the board's lanes; a new board starts with four) at `minmax(248px, 1fr)` with 16px gaps and 20px side padding; `minmax(200px, 1fr)` under 1100px. More lanes than fit scroll sideways. A 30px dashed **+** after the last lane adds one.
- Sidebar: hides with the button at the left of the top bar or `Ctrl+B` (kept per viewer). Hidden, the top bar takes the search and Settings, as under 720px.
- Ticket panel: a sheet **over the board bar and the board**, from the bottom of the top bar to the bottom of the window (user decision 2026-12-09: it does not push the board, and it gets more height). Default 520px wide; the user drags its left edge (380px to the main column minus 240px, kept per viewer).
- Under 720px: no sidebar. The top bar takes the search and Settings, a board selector (with two or more boards) and keeps the needs-you count. Each column is 85% wide and the board snaps between columns. The panel is full width.
- Compact view: the `compact` class on `<html>`, set by Settings → App → Appearance or by a window 560px wide or less. It gives smaller text and controls, a tighter board bar, and the needs-you button shows only its icon and count (its title and label keep the words). Its rules use `:where(.compact)` so they do not add specificity.
- Under 560px (phones): columns are 88% wide, filter menus open as a bottom sheet, and the top bar shows only the needs-you button, a spinner while agents work (its count is in the title), the search, which takes the rest of the row, and Settings.

## Elevation & Depth

Mostly flat with 1px borders, as in T3. Shadows only for things that float: menus, dialogs, toasts and the drag clone (`--shadow-pop`), the composer (`--shadow-composer`, T3's own value), and the overlay sheet (soft shadow to the left). Primary buttons have T3's inset highlight (`inset 0 1px white/16%`).

## Logo

The logo is a tired cat in a tie next to a factory, with a terminal prompt in a speech bubble (black line art, user's design, 2026-12-05). The app icons (`icons/`) put it on a white rounded tile; `ui/favicon.png` is the same tile for browsers. It does not look good small, so the sidebar shows only the name (user decision, 2026-12-05). The board shows it large behind the lanes: `.board-area::before`, a mask (`ui/board-logo.png`) in the theme's text colour at 5% opacity, centred, at most 440px, fixed while the lanes scroll. The connect screen (56px), About (44px) and the web sign-in page (40px) use `.brand-mark`, a mask (`ui/logo.png`, thicker lines) in the text colour. Don't put the logo on an accent tile or recolour it with the accent.

Your avatar (the sidebar footer and your own comments) is the cat in a circle (user's image, 2026-12-05): `.avatar.me`, a mask (`ui/avatar.png`, thicker lines) in the text colour; the image's circle is the border. Other people keep their initials.

## Shapes

Badges 4px, controls 8px (`--control-radius`), cards 10px (`--radius`), status cards, menus and toasts 12px, dialogs and the composer 16px, the send button round. No pills apart from the switch and the send button. Small parts use 6px (chips, placeholder chips, small icon buttons) and 5px (18px project tiles). A segmented control nests its radius: 9px outside, 7px on the items inside.

## Components

- **Buttons**: primary (accent), outline, ghost, ghost-muted, danger-outline. Sizes 32 / 28 / 24px. Press scales to 0.97.
- **Card**: type icon (coloured 16px tile, Jira convention), key, priority chevron, title, then one agent line with an icon, the state name in the state tone, the time (how long it works, or how long it waits for you), and one muted detail line. A card that needs you has a 3px amber inner edge, an amber-tinted fill and border, and sorts to the top of its column (oldest wait first). Cards take focus (Tab, arrows, J/K/H/L); Enter opens, S starts an agent, T opens the agent thread. The thread button (24px ghost icon, `cardThreadHtml`) ends the top row: always visible while an agent works (muted) or waits for you (amber); for an idle thread only on hover or focus (and always on touch screens), so done cards stay calm. The panel, the card button and `T` all use one thread: `laneThread` (waits for you, works or stopped; else the thread of the lane's agent step; else the implementation agent). The links row under the title has one **Agent thread** button for it (`threadLinksHtml`). Never a list of all threads in the head: older threads are in the Activity tab.
- **Task icon**: three lines of text on the blue tile. Never a check mark: it looks like a check box.
- **Card motion** (`ui/motion.js`): a card that changes its lane flies there: it lifts (3.5% larger, the pop shadow), goes in a low arc with a tilt of at most 1.8°, as the card of a drag, and lands (0.65 to 1 s, by the distance). The other cards close the gap and make room (0.46 s). A ring in the colour of the lane's role goes out from the card, and the lane's number jumps one time. More cards at a time start 80 ms apart. A redraw does not stop it. Not for the user's own drop (the card is under the pointer), a search, another board or a lane change. Never in amber: that is "your turn".
- **Selected cards** (`ui/many.js`): while cards are selected, a round 16px mark (`.pick`: an empty ring, or accent with a check) takes the place of the type icon on every card, and a selected card has an accent border and an 8% accent fill. The cards have no × then. The bar (`.pickbar`) is a popover surface at the bottom centre of the board, in the part that the ticket panel leaves free: "3 selected", then ghost buttons **Move to…** (a menu that opens up), **Start agents**, **Remove**, and ×. While it works, the count is a spinner with "Moving 2 of 5…" and the buttons are off. It hides during a drag, so it does not cover a lane. A drag of many cards shows their number in an accent pill on the card's corner. On a phone the buttons have no icons.
- **Status card** (ticket panel): one row, about 46px: the state icon, a short title (13.5px / 650), short facts in muted 12.5px (time, model, repository, branch, the error) cut with an ellipsis and complete in the tooltip, and the buttons at the right (they wrap under the row in a narrow panel). No explanation sentences: the explanation is the tooltip of the title or of the button. Under the row, only content: the open question, the findings, the triage questions, the error details. While that content is open, the buttons go under it. It has the current state and **one** primary action, an optional outline second action, and quiet ghost actions (Copy branch, Open worktree). It holds the full open question, the open QA findings as a list, or a failure in one plain sentence with the raw text in a closed **Details**. The timeline does not repeat what the card shows. A working agent's card has **Stop in T3 Code**. Rare and destructive actions go in the ⋯ menu, with **Move to** as the keyboard path for a drag.
- **Timeline**: 22px tinted icon dots on a 1px rail. Detail blocks have no border and a soft fill; long ones show 5 lines and **Show more**. Jira steps are quiet rows; several in a row fold into "N Jira updates". A path is one mono line with a copy button.
- **Review comments** (`ui/reviews.js`, in the Merge request tab under its rows): one bordered list. A row has a 15px check box, the author in 600, the place as a muted mono link to GitLab ("Not on a line" for a general comment), the age at the right, the text as light Markdown (long texts fold), and one muted line with the last reply. A row that went to the agent is muted, says "Sent 5m ago" in place of the age, is not ticked, and shows the agent's answer with a bot icon and a copy button. Under the list: an optional note, then **Send N to the agent**. It is the only main button of the tab while comments wait: **Merge** is then an outline button. When it cannot send, a muted reason is next to it. On the card, the merge request line ends with a message icon and the number of threads that wait.
- **Worktrees** (`ui/settings-worktrees.js`, Settings → App): the switch as a normal settings row, then a head line (the count in 650, the total size muted, **Remove N merged** at the right) and one bordered list. A row has the thread title in 500 over the branch in muted mono, the size at the right of its column, the state in one short phrase, and **Remove**. Merged is green, work that is only on this computer is amber, an agent at work is blue, the rest is muted. A worktree that must stay has the muted word "Stays" in place of the button. The merged ones are first, the ones that stay are last. In a window of 960px or less, the size, the state and the button go under the title.
- **Thread tab** (`threadTab`): a head row (state icon, agent name, "· lane", Open in T3 Code), then the thread: agent text as light Markdown, short messages to the agent as a right bubble, long ones (the brief, QA findings) folded to one line, tool steps as one muted line each (icon, verb, mono target) under a 2px left rule, a failed step with a red icon and "Failed", and a live "Working" row at the end. Under it, a muted row with a clock says how many messages wait for the agent. No diffs and no command output: Open in T3 Code for those.
- **Composer**: only on the Thread tab. Full while the agent works (placeholder "Write the next message…": the message is the agent's next turn), waits for an answer ("Answer the agent…", with the question's options as chips above the text) or stopped ("Tell the agent how to continue…"). In other quiet states a dashed row "Message the agent…" opens it, with one hint per state. Sending clears and locks it; on an error the text comes back.
- **Stop in T3 Code**: the outline button of the state card while an agent works, with the external-link icon. It opens the thread: Prompt Factory cannot stop an agent, so the button must not look as if it does.
- **Buttons that call the backend** show a spinner and cannot be clicked again until the call ends. Error toasts name the action: "Could not start QA for DEMO-4".
- **Confirm dialog**: the app's own (never the webview's `confirm()`), with a `danger-outline` button for destructive actions. Dialogs with edits ask before they close. A dialog with a form or a scrolling body has a × in its header and a line under the header; × does the same as Cancel.
- **Toasts**: at most 3. A toast for a ticket that waits for you stays until a click, and the click opens the ticket. When the window is not in focus, the same goes to a desktop notification, and the window title shows the count, "(2) Prompt Factory".
- **Tabs**: T3 ToggleGroup (segmented, raised active item). A count pill shows the number of comments.
- **Resize edge**: an 8px hit area on the panel's left edge; a 2px focus-colour line shows on hover, focus and drag. It is a `separator` with arrow keys.
- **Jira text** (`.rich`): line breaks kept, links clickable, images in their place (max 320px high, click to view). A file that is no image is a small chip.
- **Attachments**: images as 112px tiles with the file name under the thumbnail; other files as rows with name and size. A file that cannot load shows "No preview", never a broken-image icon.
- **Comment**: 22px initials avatar, name, "You" badge on your own, date; the body indented under the name; then quiet actions (Reply, Send to agent or Start agent with this; icon buttons for Copy, Open in Jira, Delete). The Jira comment box is the composer card with a reply chip; `Ctrl+Enter` posts, because Jira comments often have several lines.
- **Prompt template editor** (Settings → Agents → Prompts; one for each of the implementation agent, the QA agent, the finding reviewer and the stand-in, in this order): heading with a "Changed" badge and **Reset to default**; a row of mono placeholder chips (click inserts at the cursor, the tooltip says what it gives); a mono textarea; warnings in the warning tone under it (unknown placeholder, a missing part that Prompt Factory adds); **Preview** shows the message for a real ticket in a code block, then the fixed part in a dashed, dimmed block, because the user cannot change it.
- **Image viewer**: wide dialog, the image on a checkerboard, round previous and next buttons, "Open in image app" in the footer.
- **Board bar** (under the top bar): **Add from Jira** (primary) and an outline **New task**, and nothing at the right when all is well. The app reads Jira and GitLab each minute and when the user comes back to the window, so there is no "synced" text and no refresh button. An error shows in the banner, with **Try again**. When the user closes the banner, the end of the bar says "Sync failed" in the error tone, with the reason as a tooltip and **Try again**. On a review board (`mrBoard`): **Add merge requests** (or **Connect GitLab**) is the primary button, and the end says "Adds by itself: **review requested from me**" (only with a source; the bold part opens Sources) or "GitLab failed", with an error banner that has **Try again** and **GitLab settings**. No search match: one message over the whole board with **Clear search**.
- **Filter chips** (the Add from Jira dialog): 28px, control radius, dashed border when off; solid border and neutral fill when on (not the accent: the accent means "an agent works"), with the value in the label ("Label: payments"). A list chip opens a menu with check boxes. Each value has a muted **Exclude** at the right end (always visible; user decision 2026-12-18); an excluded value has a red × box, a line through its name and a red **Excluded**, and the chip says "Status: Not done, not Ready To Test". "Updated" and "Created" use radio marks.
- **Lane head**: lane icon by the lane's role (`data-role`: the first lane a dashed circle, the agent's lane a half circle in run colour, the QA lane a shield in QA colour, the done lane a check in success colour; another lane takes the icon of its first step, muted), name, count, then a ⋯ button that shows on hover or focus (always on touch). Its menu: Edit lane…, Move left, Move right, and Delete lane (user lanes only, with the confirm dialog). During a drag the head shows what a drop does for a card from the drag's lane: the first step that applies, plus "+ N more" ("Start an agent", "Run Notify team + 1 more", "Move to Blocked").
- **Settings** (a page over the whole window, user decision 2026-12-09): its menu takes the place of the app sidebar, with the sidebar's colours. At the top of the menu, **Back to <board>** (or **Back to Stats**); Escape also goes back (in a text field, Escape first only leaves the field). Then 8 pages in two groups. **This board** has the board select, then Board, Lanes, Stages, Autopilot; **All boards** has Connections, Agents, Actions, App. The page has a top bar with the path ("Settings / Development / Lanes"), then the page title (19px / 650) and, for a page with more parts (Board: General, Sources, Export; Connections: Setup, Jira, GitLab, Git; Agents: Agents, Prompts; App: Appearance, Web access, About, Debug), the pill tabs of the ticket panel; a page opens at its first part. A part's first heading that says the title or the tab again is visually hidden. Every part is one column in the centre (user decision 2026-12-24): 960px wide, growing to 1180px in a large window (64% of the page), with at least 24px at the sides, so a small window is full. Lanes and Stages always take 1180px, and Lanes shows two lanes side by side when they fit. Do not put the sections of a page side by side: the user saw it and it broke the layout. In a row of a title and a control, the control goes under the text only when the two do not fit. There is no Save or Cancel button: a floating bar at the bottom shows only when there are changes ("2 changes not saved", **Discard**, **Save**; one change is a top-level setting, a part of a board, or a secret). Save keeps the page open. To leave with changes, a dialog asks **Save**, **Discard** or **Stay**. Setup, GitLab and Web access act at once and say so under the title. The address is `#settings/<part>`: a reload keeps the page, and the Back button of a browser leaves Settings. Texts name a part as "Settings → Connections → GitLab". On a phone the menu is a list of 46px rows with a chevron; a page opens over it with "‹ <page>" at the top, and the tabs scroll sideways.
- **Lane editor** (Settings → Lanes): one bordered block per lane: icon, name field, "Built-in" badge, move up/down and delete icon buttons; then the Jira statuses as removable chips with an "Add a status…" select (each choice says its current lane), a help line with the statuses that land here by the automatic rules; then a row of two: "A drop sets the status", "Label"; then **When a card enters, in order**: a numbered list of steps. Each step is a 1px-border row on the surface colour: number disc, icon, name, a kind badge for the user's actions, then Edit (user actions: opens Settings → Actions), up, down and remove icon buttons. Under it, "Only for cards from" with lane chips and a select ("Any lane" when empty), a comment field for the comment step, and one help line (a command or address in code style). An "Add a step…" select ends the list (Built-in, Your actions, New action…). Above the lanes, a dashed line of lane chips shows the path of a card (agent and QA tags, where QA blockers go). An agent step (implementation agent, QA agent, stage) ends with a **Then** box (accent-tinted, 1px border): the place selects (grouped "Where the lanes are now": The next lane, Stay in its lane, Back to the agent, each with "· lane name now"; then "Always this lane"), a help line that says what happens there, and for QA the rounds and the blocker check. A stage's box shows its outcomes and a link to Settings → Stages. There is no board-level pipeline section.
- **Action editor** (Settings → Actions): the lane-editor block: kind icon, name field, "Runs in …" (muted, one line), delete. Then a three-way segmented kind control with icons (Agent, Shell command, Webhook) and the kind's fields. Code and JSON fields are mono. Placeholders and variables come from one "Insert a placeholder…" select at the right of the field label, not a row of chips. A secret value is a password field that says "Saved in the keyring" or "Not saved", with an eye at its end: it shows the value, and a second click hides it. To look is not a change. A webhook ends with a test row under a dashed rule: "Test with" and a ticket select, then **Preview** (eye) and **Send a test** (send) as quiet buttons, one help line, and the output: a status line (green for 2xx, red otherwise) or an error note, the method and URL, the headers in a mono block with the secret shown as "•••••• (hidden)", the body as pretty JSON, and the answer. Empty page: a dashed block with three examples and **Add action**.
- **Lane actions** (ticket panel, Activity tab): a section under the timeline with a top rule and a "Lane actions" heading; the same timeline rows, newest first, last 8: state disc (run, pass, fail, wait), action name, time; then "Entered Blocked · Finished" or "Run by hand · Failed"; the result in a quote (mono for shell and webhook output, clamped when long). An agent's text, here and in the timeline, is light Markdown (`mdHtml` in `ui/details.js`): 13px at 1.6 in the full text colour, paragraphs, `- ` and `1.` lists, code blocks, **bold**, links, and `code` as a tinted mono chip with no border; file paths and commit SHAs in plain text also show as code. All text is escaped. The agents are asked for one result sentence and then short bullets (`prompts::summary_text`), and Jira comments get the same Markdown as lists and code marks; "Open the agent thread" for agents. Toasts: a failure always; a success only for an agent or a run by hand, because quick steps of a move would be noise.
- **Merge request line**: merge icon, `!iid`, then state, pipeline and approvals, in the tone of the pipeline (run, pass, fail).
- **Harness picker**: segmented buttons for the enabled harnesses, then **Other** (free text). Harnesses that are off show in one muted line under it.
- **Start dialog**: harness, model, repository and the QA line fit without a scroll; **Instructions and branch** fold away. **Start agent** has the focus, so the fast path is drop → read → Enter. Start is off, with a reason, when T3 Code is not running. A start error shows above the footer.
- **Stats** (sidebar **Board / Stats**, `ui/stats.js`, data from `src/stats.rs`): real data only. The runs (with the runs that were removed or replaced, kept in `stats-history.json`), the lane actions, T3 Code's threads and turns (its database, read-only) and the prices of T3 Code's usage settings. One row per agent turn; the thread title gives the step. A header line has the task count, the read time and a refresh button. Notes above the tiles say what is not counted: models without a price. Six tiles in a 3-column grid (2 on a phone). Each tile has a label, a trend badge (arrow and change from the previous period of the same length; percentage points for a rate; no badge when no task is older than the period), the value, a sparkline and one muted line. The badge is green or red only where up is good or bad by itself (tickets done, merge requests, QA first pass); tokens, cost and agent time stay muted, because more work uses more tokens. One bar chart (tokens or cost per day, per week for 90 days), then the per-task table with the turns under a row (a thread link on each turn; the table scrolls in its own box on a narrow screen), and the ranked lists by model and by step. No count charts: tickets done and merge requests per day show almost the same thing (user decision, 2026-12-05).
- **New task dialog** (`ui/tasks.js`): a × header with the lead "Add a task to the board." When Jira is connected, **Create in** is a two-way segmented control (Prompt Factory only, Jira); the dialog remembers the last choice, project and issue type. Local: Title, Description (Markdown), then Type + Priority and Lane + Labels in rows of two (one column on a phone). Jira: Project + Issue type first, then the same fields that the create screen has, then the fields Jira requires, each with a "Jira needs it" hint (a multi-select is a wrapping row of check boxes, never a native list box), then **Assign it to me**. A required field that the dialog cannot fill shows a warning block and turns the button off. The footer has **Start an agent after it is made** at the left (its own row on a phone), Cancel and the primary button ("Create task", "Create in Jira", "Save"). The same dialog edits a local task and makes a Jira issue from one ("Create PF-1 in Jira").
- **Add from Jira dialog** (`ui/adding.js`, user decision 2026-12-14: the user picks the board's tickets). The main (primary) button of the board bar when Jira is connected, before an outline **New task**; also the `A` key, the lane ⋯ menu and the empty board. The dialog nearly fills the window (`.modal.pick`: up to 1180px wide, the window height minus 64px). Top: a 38px search box with a search icon (words, keys or links), then a wrapping row of filter chips (Project, Status with **Not done**, Type, Priority, Assignee with **Me** and **Unassigned**, Label, Component, Open sprints toggle, Updated, Created, Clear all). A chip menu has a small find box (Assignee, Label and Component ask Jira while the user types); on a phone it is a bottom sheet. With keys or links the chips fade to 50% and a note says the filters do not apply. The list scrolls under a sticky head: check box, mono key, one-line summary, Type, Status, Assignee, Updated ("2d"). A checked row has the accent surface; a row the board has is muted, its check box is off, and it has an "On the board" pill (or "Hidden on the board · Show" when the search or the project list hides it; Show clears them); a key Jira does not give is a red row. Under the list: the count ("50+ tickets"), **Show 50 more**, and the search's JQL in small mono at the right, with no ligatures. Footer: **Lane** ("Same as the Jira status" first), "N checked", Cancel, and the button that counts ("Add 3 tickets"). Under 720px the rows are two lines (key and status, then summary) and the JQL hides. A paste on the board and a link dropped on a lane (the lane shows the drop tint and "Add here") add with no dialog, and a toast says what was added, with **Show**.
- **Add merge requests dialog** (user decision 2026-12-18: the user picks merge requests as tickets): the same dialog (`PICK.gitlab` in `ui/adding.js`) with the chips Reviewer ("Review requested from me" when it is only Me), Project, Author, Assignee, Label, Updated and Include drafts, and the columns MR, Title, Project, Author, Updated. The pill after the title says "On the board", "On *board*", "Draft", "Merged" or "Closed". In both dialogs each row ends with a 24px ghost arrow that opens the ticket or merge request.
- **Empty board** (Jira connected, no card after the first sync): the board-empty block in place of the lanes: the board icon, "This board has no tickets yet", one line, and **Add from Jira** (primary) and **New task** (outline) side by side. A review board: the merge icon, "No merge requests yet" and **Add merge requests**, or "GitLab is not connected" and **Connect GitLab**.
- **Settings → App → Web access with MCP** (user decision 2026-12-16: bots send tasks over MCP, not a CLI). Two check boxes over one address and port: **Serve the board to browsers** and **Accept MCP connections from bots and agents**. Under the browser part, an **MCP** section: an h3 with the accent bot icon, one line, the addresses as the `.web-urls` rows with **Copy MCP config** (the JSON for the MCP client, with the token), then **New tasks go to** (board) and **Lane** side by side, one help line, the calls line ("2 bots called in the last 24 hours. Last call 3m ago, by claude-code."), and **New MCP token** (asks first). The token is never shown as text; the tool list is in the README, not on the page. A task that a bot made shows "Reported by *name* (bot)" in the ticket panel.
- **Remove cards** (user decision 2026-12-17: no timer and no setting): a 24px ghost × at the end of the card's top row, only under the pointer (a touch screen uses the panel's ⋯ menu), the `Delete` key on the selected card, and **Clear done cards (4)** in the done lane's ⋯ menu, between two lines. No confirmation: a toast with **Undo** for 10 seconds ("AP-466 removed from the board", "4 done cards cleared"). A card with an agent at work has no ×. One action for Jira tickets, local tasks and merge request cards.
- **No board filters** (user decision 2026-12-17): the board shows only the cards the user added, so the search and the project list are enough. A card has no mark for "added": every Jira card is one the user added.
- **Local task**: a card has a small "Local" tag after the key. In the panel the link row says "Local task" with **Create in Jira**; the Ticket tab says "Lane" in place of Status and "Local task · only in Prompt Factory" in place of the project, with no Reporter. Comments have no Reply and no Open in Jira. The top bar says "All tasks" and "N tasks" when Jira is not connected, and the Jira-only chips and the sync control hide.
- **Held card** (Jira did not follow a move, a board-only move, or sync off): one quiet muted line at the end of the card, link icon and "Jira: Eng Review" ("· sync off" with an unlink icon when the status sync is off); the reason is its tooltip. In the panel there is no extra row: the Jira status badge in the head is a button with a link icon (an unlink icon when Jira and the board do not agree, or the sync is off; never amber, because the user chose the lane) and a chevron. Its menu (left-aligned, 300px) starts with what Jira says and what the board shows, and Jira's reason in a muted line, then **Move in Jira** (board-only) or **Try Jira again** (refused), **Set a Jira status…** and **Stop syncing the status** / **Sync the status again**. These actions are not in the ⋯ menu. A move that Jira does not follow gives a warning toast that says the card stays. A board-only move (the default, see the README) gives a neutral toast with a **Move in Jira too** button.
- **Set a Jira status dialog**: one bordered button for each move Jira allows, with the status in bold and "A status of <lane>" under it; a check icon and "Jira and the board agree" for a status of the card's lane, else an arrow.
- **Setup checklist** (`ui/setup.js`, first screen and Settings → Connections → Setup): a numbered list on a 1px rail. Each step has a 26px dot (a number; a check on a green tint when done; the accent when it is the current step; "!" in the warning tone when something is wrong), a bold title and a muted state on the same line ("Installed · version 0.1.13"; green when done). Only the current step opens its card (surface, 1px border, 12px radius): one plain sentence, one primary button, then the command it runs in a mono row with a copy button. A step that waits for another is dimmed ("After step 2"); an open step that is not current has a title you can click to open its card. Agents are bordered rows: name, then a right-aligned state (green Ready, warning "Installed · not signed in", muted Not installed) and, when needed, the sign-in command and **Open a terminal and sign in**. Step 5 holds the Jira form. The footer, under a rule: "You can do the steps later in Settings → Connections → Setup." and **Skip for now** (ghost). The installer output is a mono log box that scrolls, with a live spinner line and a clock; stderr is not coloured unless the line says error or warning. The repository list: a check box, the name in bold, the path in mono under it, the remote (or "No remote") at the right; a project already is dimmed with an "Already a project" badge. In Settings the same steps show every card, and **Repair** (`t3 doctor`) ends the page.
- **Autopilot button** (`ui/autopilot.js`, top bar, before Debug): hidden while Autopilot is off. A 28px pill with the control radius and an icon by state: on (navigation icon, accent tint, "Autopilot · 1 of 3 agents"), paused (pause icon, dashed muted border), outside the hours (clock, dashed, "starts 09:00"), and waits (wallet or alert icon in the warning tone, "budget used", "T3 Code is not running"). A click opens a 400px popover under it: a header with the state title, the preset badge ("· changed" after a change) and a switch that pauses; a meta line (agents, today's cost, the hours) and a 4px budget meter; **Next in <lane>** (numbered rows: key in mono, title, priority; skipped tickets dimmed with the reason); with no Up next lane, a help line in its place that says how to choose one; **What it did** (the last 6 steps as 20px tinted icon discs with the time); a footer with **Pause** / **Start again**, **Full log** and **Settings**. Escape or a click outside closes it. **Full log** is a wide dialog with all steps, newest first, and the key opens the ticket.
- **Settings → Autopilot**: three preset cards (Assist, Supervised, Full; one column on a phone) in the segmented style (title and one line), then one muted line that says the preset and the changes from it ("Supervised, with 1 change: Autopilot tries 1 time, not 2."). Then four sections of `.ap-row` rows (title and help at the left, the control at the right): **Pick up tickets** (switch; when on, indented sub-rows for the lane (a select of only the lanes that Jira never fills, and "New lane: Up next" at the end; "Choose a lane" first when the saved lane is not one of them), the order, and the agent with a link to the Agents page), **When something needs you** (a two-way segmented control for questions, Wait for me / Stand-in answers; with Stand-in answers, a sub-row with its model and a ghost **Prompt** button; "QA finds a problem" with the finding reviewer's **Prompt** button, or **Lanes** when it is off; one control for failed QA, a lane select, the tries. The **Prompt** buttons open the Prompts page at that agent), **Merge requests** (pipeline fixes: the number of fixes shows only when the switch is on; conflict fixes; a muted note with an info icon when GitLab is not connected, and one that points to the **Merge when approved** lane step), **Limits** (number fields, the budget with today's cost, the working hours switch with days and half-hour selects).
- **Stage results**: on the card, the same row as an agent (`.card-agent`): a spinner and "Review · 1m" while it works; a help icon and "Review: changes" / "Waits for you" in the warning tone when it needs the user, and the card gets the needs border; "Review failed" in the error tone. The status card shows a small bar with the board's stages (`.stage-bar`, a chip for each, with the last outcome), the summary, then the fields (`.stage-res`): a choice as a badge, a list as numbered rows with the severity badge first and the file and line in mono. **Done** is the primary action for a result that waits; a failure or a question gets **Run again** and a ghost **Dismiss**. Needs you shows stage rows with the stage line in the row's tone.
- **Stage effects** (`.fx`): when an effect asks, the status card stays open (it does not fold on a small panel), and the list field shows once, as a checklist (`.fx-items`: a check box, then the item as in `.stage-res`). An unticked item fades. Under the list: the error alert when a send failed, then a help line with an info icon ("Prompt Factory sends nothing until you click…", where it goes, and "as you"). The primary action counts the ticked items: "Post 2 comments to !482" (send icon) or "Create 2 Jira bugs" (plus icon); it is off with no ticked item, or for a Jira effect with no project on a card that is not a Jira ticket. **Done** becomes an outline "Done, send nothing". After the send, each item has a green check and a ghost link button with its label; the head reads "Posted 3 comments to !482" in the success colour. A closed effect shows a dash for the items it did not send. The card row and Needs you show "3 findings to post" / "2 bugs to create".
- **Settings → Stages → Effects**: a bordered row for each effect: the kind select and delete; then **When** and the list; then **Ask me first**; then, under a rule, the item fields (File from and Line from, or Project, Issue type and Title from). With Ask me first off, a warning line in the warning colour. **Add an effect** is off, with help, until the stage has a List field.
- **New board**: six start cards in three columns (one column under 640px): Development, Merge request review, Exploratory testing; then the dashed Empty board, Copy a board, From a file. The name field's placeholder is the name the board gets. A template or a file shows a preview (`.nb-prev`, a bordered table: Sources, Lanes as chips with the stage under the lane and chevrons between, Stages with their outcomes line, Effects, Actions), then each warning in a warning alert (a shell command in full in a mono block, `.nb-code`), then the hints as a muted list. **Make the board** is off until the template or file is read. From a file: **Choose a file…** (the system dialog in the app, a file input in a browser) and a folded "Paste the text of the file".
- **Settings → Board → Export**: two bordered columns, "In the file" and "Not in the file" (one column under 720px); a warning alert when the board has changes that are not saved; then **Save to a file…** (primary) and **Copy the text**.
- **Settings → Stages** (This board): a 200px list (number tile, name, the outcomes line "approve → Done · changes → waits for you"; a dashed row for the built-in Implement and QA; **Add a stage**) beside the editor (`.stg-ed`): Name, the Agent picker on its own row, **Works in** as five segmented cards (title and one line, auto height; the fifth spans both columns), the project select when it needs one, the **Start a new thread each run** check box under it (for a new branch and the merge request, a help line says that each run gets a new thread), the prompt with an insert menu, the outcome rows (name, when, delete; then the lane select and **Wait for you**), the result fields (name, kind, delete; help and choices on their own row; list items indented), "Used in" and **Delete stage**. Under 720px it is one column.
- **Settings → Board → Sources** (This board): one bordered `.src-row` for each source. The head has the source icon, its name, a count badge ("2 now", "Not read yet", "Failed", "GitLab is not connected") and a trash icon button. A failed read shows its reason in an error alert under the head. The **Jira tickets** row (with Jira) has no trash button: one help line ("The tickets that you add with Add from Jira.") and the select for what a move does in Jira. A GitLab row has a 2-column grid (one column under 720px): Which, Projects (mono), Labels, the drafts check box, New cards go to, Merged or closed go to; then the "Run the steps" check box with its help. The last row is dashed: **Add a source** with an outline button for automatic merge requests. With GitLab, a row **Merge requests that you add** (a count and one help line) comes first.
- **Merge request card**: a purple type tile with the merge icon, then `!482` as the key and the project in a small mono pill (`.tag-repo`, the last two path parts, the full path as its tooltip). No priority icon and no Local pill. Tight places (sidebar rows, toasts) show `api!482` (`keyLabel`). The panel links to GitLab, says "Opened by", shows "Author" and "from a GitLab source" or "you added it", and has no Edit or Create in Jira: GitLab owns the text.
- **Auto tag**: a 17px accent-outline tag with the navigation icon and "Auto" after the key on a card that Autopilot started. The **place tag** is the same tag, filled with the accent and in tabular numbers, on a card in the Up next lane with no run: "Next", "2", "3".
- **Lanes**: the lanes touch and take the whole height of the board, over its top and bottom padding (`--board-pt`, `--board-pb`); a 1.5px dashed line (muted text at 40%) between two lanes separates them, with no top or bottom line and no rounded corners. The space between the cards of two lanes is `--lane-gap` (16px, 12px under 1100px, 8px compact), as each lane's side padding. A drag over a lane tints it with the accent at 7%.
- **Up next lane** (the board lane that Autopilot takes cards from, when it picks up tickets): the column gets a 4% accent tint, and its two side lines are accent at 40% (the next lane leaves out its own line; 70% lines and 8% tint while a card is dragged over it), the navigation icon in the run tone in place of the lane icon, and under the header one muted 12px line with the icon: "Autopilot starts these by priority. Drag a card up or down to change the order." ("oldest first" or "from top to bottom" for the other orders). The cards are in Autopilot's order: here a card that waits for you does not go to the top. While a drag can change the order, a 2px accent line with an 8px dot at its start (`.ins`) shows the new place between two cards, and the card under the pointer is at 60% so that the line shows; no line when the drop changes nothing The empty text is "Nothing waits for Autopilot". A card in it with no run shows "Up next for Autopilot" in its status card, with its place as the meta ("Next in line", "2nd in line") and an outline **Start agent**. A card in it that Autopilot does not start now gets one muted 12px line at its foot, in the style of the Jira hold line: an alert icon with the card's own reason ("It had an agent run…", "Could not start: …"), or the navigation icon with Autopilot's state ("Autopilot is paused", "Outside the working hours · starts 09:00", "The daily budget is used", "At the agent limit · 3 of 3 at work"). The full text is the tooltip and part of the card's label. A card whose run ended shows its place again after the user drags it back to the lane. Autopilot's timeline events use the same icon.
- **Icons**: Lucide, inline SVG, stroke 2. No Unicode glyphs as icons.

## State names

One name per state, in every place: card, sidebar, panel title, toasts, desktop notifications and the timeline (`runLine` in `ui/shell.js`, and `run_need` in `src/notices.rs` for the desktop notifications and the tray menu).

| State | Name |
|---|---|
| Implementing | Working (round 2+: Fixing QA findings · round N; for the merge request: Fixing the pipeline, Fixing merge conflicts, Fixing review comments) |
| QA | QA checking (· round N) |
| Question | Waiting for you (QA waiting for you) |
| Approval | Waiting for approval |
| Nothing to change | No code change needed |
| QA off, agent done | Ready for QA |
| No QA step on the board, agent done | Finished (green: the agent work is done) |
| QA passed | QA passed |
| You marked it done | Marked done |
| QA failed, Prompt Factory stopped | QA failed · N findings (the card says why it stopped) |
| Error | Failed |
| You stopped the agent | Stopped (QA stopped) |

## Accessibility

- Focus: dialogs trap Tab and return the focus on close; the panel takes the focus on open (its title) and gives it back to the card on close. Menus move with the arrow keys, Home and End.
- Every field label is linked to its control. Tabs have `aria-selected` and a tab panel. Toasts for a waiting ticket are `role="alert"`.
- Muted text on tinted surfaces (state card body, composer hint, `kbd`) is mixed toward the text colour to stay above 4.5:1. Frequent targets are at least 26px.
- Reduced motion: no animation or transition at all.

## Do's and Don'ts

- Do read colours from the theme roles; never hard-code a hex in a component, except the Jira type tiles and emerald success.
- Do keep amber for "your turn" only, and use the same state name everywhere.
- Do keep one primary action per state card.
- Do keep UI text short: one sentence that says what happens, not how it works. A tooltip is a few words. Keep a warning only where a step cannot be undone or gives access, and keep it short too. The details go in the README.
- Don't explain what the label already says, and don't add tutorial lines ("You can also…").
- Don't add a second family or a display face.
- Don't put borders on timeline detail blocks; the user's theme borders are strong.
- Do keep *Same as T3 Code* as the default theme; a Prompt Factory theme is a choice the user makes.
- Don't put a theme in the code; add a JSON file to `themes/` and its `include_str!` line to `BUILT_IN`.
