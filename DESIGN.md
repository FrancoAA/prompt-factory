---
name: Handoff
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
  title:
    fontFamily: "-apple-system, BlinkMacSystemFont, Segoe UI, system-ui, sans-serif"
    fontSize: "16px"
    fontWeight: 600
    lineHeight: 1.35
    letterSpacing: "-0.01em"
  headline:
    fontFamily: "-apple-system, BlinkMacSystemFont, Segoe UI, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 600
    letterSpacing: "-0.01em"
  body:
    fontFamily: "-apple-system, BlinkMacSystemFont, Segoe UI, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.5
  label:
    fontFamily: "-apple-system, BlinkMacSystemFont, Segoe UI, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 500
  badge:
    fontFamily: "-apple-system, BlinkMacSystemFont, Segoe UI, system-ui, sans-serif"
    fontSize: "11px"
    fontWeight: 500
  code:
    fontFamily: "ui-monospace, SF Mono, Menlo, Consolas, Liberation Mono, monospace"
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

# Design System: Handoff

## Overview

**North star: part of T3 Code.** Handoff must feel like a panel of T3 Code, not a separate product (user decision, 2026-12-03). It copies T3 Code's geometry, type, controls and shell, and it wears the user's current T3 Code theme.

Mode is Operate: a dense desktop tool the user checks many times a day. Scanability and one clear next step beat expression. Colour carries agent state only.

## Colors

The colour values are **not fixed**. `ui/theme.js` reads the user's T3 Code theme (`~/.t3/userdata/settings.json` → `defaultTheme`, then `themes/<id>.json`) through the backend command `t3_theme`, and builds the palette with a port of T3 Code's `createVividThemeColors` (canvas + accent → every role, contrast-solved). Built-in T3 themes are embedded. The frontmatter shows T3 Code's stock dark palette, which `styles.css` uses until the theme loads. The theme updates when the window gets focus.

Roles (CSS variables), as in T3 Code: `--canvas`, `--surface`, `--surface-raised`, `--surface-overlay`, `--text`, `--text-muted`, `--border`, `--input`, `--focus`, `--accent`, `--sidebar*`, `--row-*`, `--warning*`, `--error*`.

Signal colours have one meaning each:
- **Accent (run)**: an agent is implementing. `--run-text`, `--run-surface`.
- **QA** (`--qa`, T3's companion action colour, accent hue + 50°): the QA agent.
- **Warning (amber)**: "your turn", and nothing else. Every state that waits for the user is amber: Waits for your answer, Waits for approval, Ready for QA, QA failed, Agent run failed. Not used for priority or column state.
- **Error**: only on the *icon* of a failure (QA failed, Agent run failed), and on error alerts. Also the highest Jira priority.
- **Success** (fixed emerald, as in T3): QA passed, Done.

Muted text inside dialogs, menus and toasts uses `--text-muted-overlay`, solved against the overlay surface, so it keeps contrast there.

## Typography

One family: the system sans stack T3 Code uses (`--font-sans`; the user's T3 `fontFamilySans` wins when set). Mono only for branch names, paths, JQL and prompt templates, always with ligatures off, so `!=` and `>=` show as the user types them. Fixed px scale for dense UI: 16 / 14 / 13 / 12 / 11. Exceptions: the connect title (20px), the About mark (18px), and initials inside 18–22px tiles (9–9.5px, a glyph, not text to read). Times use the locale's hour without a leading zero ("8:05 AM"). Weights 400, 500 for labels and controls, 600 for titles. Tabular numerals for counts and times.

## Layout

T3 Code's shell: a 256px sidebar (224px under 1100px wide) and a main area with a 52px top bar, then the filter bar. The sidebar lists **Needs you**, **Agents at work** and **Projects** (only with two or more projects), then status rows and the account at the bottom. The top bar shows "N need you" first (amber button: opens the ticket that waits longest).

- Board: four columns at `minmax(248px, 1fr)` with 16px gaps and 20px side padding; `minmax(200px, 1fr)` under 1100px.
- Sidebar: hides with the button at the left of the top bar or `Ctrl+B` (kept per viewer). Hidden, the top bar takes the search and Settings, as under 720px.
- Ticket panel: always **under the filter bar**, so the filters stay in reach. Default 520px wide; the user drags its left edge (380px to the work area minus 240px, kept per viewer). It **docks** beside the board when the board keeps 660px (four `minmax(150px, 1fr)` columns, 10px gaps); then the selected card scrolls into view. Else it is a sheet over the board.
- Under 720px: no sidebar. The top bar takes the search and Settings and keeps the needs-you count. Each column is 85% wide and the board snaps between columns. The panel is full width.

## Elevation & Depth

Mostly flat with 1px borders, as in T3. Shadows only for things that float: menus, dialogs, toasts and the drag clone (`--shadow-pop`), the composer (`--shadow-composer`, T3's own value), and the overlay sheet (soft shadow to the left; none when docked). Primary buttons have T3's inset highlight (`inset 0 1px white/16%`).

## Shapes

Badges 4px, controls 8px (`--control-radius`), cards 10px (`--radius`), status cards, menus and toasts 12px, dialogs and the composer 16px, the send button round. No pills apart from the switch and the send button. Small parts use 6px (chips, placeholder chips, small icon buttons) and 5px (18px project tiles). A segmented control nests its radius: 9px outside, 7px on the items inside.

## Components

- **Buttons**: primary (accent), outline, ghost, ghost-muted, danger-outline. Sizes 32 / 28 / 24px. Press scales to 0.97.
- **Card**: type icon (coloured 16px tile, Jira convention), key, priority chevron, title, then one agent line with an icon, the state name in the state tone, the time (how long it works, or how long it waits for you), and one muted detail line. A card that needs you has a 3px amber inner edge, an amber-tinted fill and border, and sorts to the top of its column (oldest wait first). Cards take focus (Tab, arrows, J/K/H/L); Enter opens, S starts an agent.
- **Status card** (ticket panel): the current state and **one** primary action, an optional outline second action, and quiet ghost actions (Copy branch, Open worktree). It holds the full open question, the open QA findings as a list, or a failure in one plain sentence with the raw text in a closed **Details**. The timeline does not repeat what the card shows. A working agent's card has **Open in T3 Code**. Rare and destructive actions go in the ⋯ menu, with **Move to** as the keyboard path for a drag.
- **Timeline**: 22px tinted icon dots on a 1px rail. Detail blocks have no border and a soft fill; long ones show 5 lines and **Show more**. Jira steps are quiet rows; several in a row fold into "N Jira updates". A path is one mono line with a copy button.
- **Composer**: full only when the agent waits for an answer. In other quiet states a dashed row "Message the agent…" opens it, with one hint per state. Not on the Ticket tab. Sending clears and locks it; on an error the text comes back.
- **Buttons that call the backend** show a spinner and cannot be clicked again until the call ends. Error toasts name the action: "Could not start QA for DEMO-4".
- **Confirm dialog**: the app's own (never the webview's `confirm()`), with a `danger-outline` button for destructive actions. Dialogs with edits ask before they close.
- **Toasts**: at most 3. A toast for a ticket that waits for you stays until a click, and the click opens the ticket. When the window is not in focus, the same goes to a desktop notification, and the window title shows the count, "(2) Handoff".
- **Tabs**: T3 ToggleGroup (segmented, raised active item). A count pill shows the number of comments.
- **Resize edge**: an 8px hit area on the panel's left edge; a 2px focus-colour line shows on hover, focus and drag. It is a `separator` with arrow keys.
- **Jira text** (`.rich`): line breaks kept, links clickable, images in their place (max 320px high, click to view). A file that is no image is a small chip.
- **Attachments**: images as 112px tiles with the file name under the thumbnail; other files as rows with name and size. A file that cannot load shows "No preview", never a broken-image icon.
- **Comment**: 22px initials avatar, name, "You" badge on your own, date; the body indented under the name; then quiet actions (Reply, Send to agent or Start agent with this; icon buttons for Copy, Open in Jira, Delete). The Jira comment box is the composer card with a reply chip; `Ctrl+Enter` posts, because Jira comments often have several lines.
- **Prompt template editor** (Settings → Prompts): heading with a "Changed" badge and **Reset to default**; a row of mono placeholder chips (click inserts at the cursor, the tooltip says what it gives); a mono textarea; warnings in the warning tone under it (unknown placeholder, a missing part that Handoff adds); **Preview** shows the message for a real ticket in a code block, then the fixed part in a dashed, dimmed block, because the user cannot change it.
- **Image viewer**: wide dialog, the image on a checkerboard, round previous and next buttons, "Open in image app" in the footer.
- **Filter chips** (bar under the top bar): 28px, control radius, dashed border when off; solid border and neutral fill when on (not the accent: the accent means "an agent works"), with the value in the label ("Label: payments"). The Jira-query chips (Updated, Open sprints) come first, then a thin rule, then the board chips. While Jira loads again, the bar label says "Loading from Jira…". Each list chip opens a menu with check boxes and counts; "Updated" uses radio marks. "Clear all" shows when a filter or a search is on, and clears both. No match: one message over the whole board with **Clear search** / **Clear filters**.
- **Merge request line**: merge icon, `!iid`, then state, pipeline and approvals, in the tone of the pipeline (run, pass, fail).
- **Harness picker**: segmented buttons for the enabled harnesses, then **Other** (free text). Harnesses that are off show in one muted line under it. In the start dialog, **Runs on** is first, and a source line under it says which machine the list comes from, with **Read again**.
- **Start dialog**: Runs on, harness, model, repository and the QA line fit without a scroll; **Instructions and branch** fold away. **Start agent** has the focus, so the fast path is drop → read → Enter. Start is off, with a reason, when T3 Code is not running or the machine does not answer. A start error shows above the footer.
- **Icons**: Lucide, inline SVG, stroke 2. No Unicode glyphs as icons.

## State names

One name per state, in every place: card, sidebar, panel title, toasts, desktop notifications and the timeline (`runLine` in `ui/app.js`).

| State | Name |
|---|---|
| Implementing | Implementing (round 2+: Fixing QA findings · round N) |
| QA | QA checking (· round N) |
| Question | Waits for your answer (QA agent waits for your answer) |
| Approval | Waits for approval in T3 Code |
| QA off, agent done | Ready for QA |
| QA passed | QA passed |
| QA failed, rounds used up | QA failed · N findings |
| Error | Agent run failed |

## Accessibility

- Focus: dialogs trap Tab and return the focus on close; the panel takes the focus on open (its title) and gives it back to the card on close. Menus move with the arrow keys, Home and End.
- Every field label is linked to its control. Tabs have `aria-selected` and a tab panel. Toasts for a waiting ticket are `role="alert"`.
- Muted text on tinted surfaces (state card body, composer hint, `kbd`) is mixed toward the text colour to stay above 4.5:1. Frequent targets are at least 26px.
- Reduced motion: no animation or transition at all.

## Do's and Don'ts

- Do read colours from the theme roles; never hard-code a hex in a component, except the Jira type tiles and emerald success.
- Do keep amber for "your turn" only, and use the same state name everywhere.
- Do keep one primary action per state card.
- Don't add a second family or a display face.
- Don't put borders on timeline detail blocks; the user's theme borders are strong.
- Don't add a separate Handoff theme setting; the T3 Code theme is the setting.
