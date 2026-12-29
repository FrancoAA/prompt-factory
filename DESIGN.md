# Design

The look is T3 Code's. `ui/theme.js` writes the user's T3 Code theme into the colour variables at the top of `ui/styles.css`. Do not write a fixed colour in a rule: use the variables, and `color-mix` for a softer tone.

## Layout

- Two parts: the Jira list (292 px; the user can set 240 to 560 px, or close it to a 44 px rail) and the board.
- The board has five lanes with equal width, 200 px or more. They scroll together, and the lane heads stay at the top.
- A choice that needs more than one field opens a dialog. A card never has a form.

## Type

Inter (macOS: the system font) at 13 px, card titles 14 px, dialog titles 16 px. JetBrains Mono for ticket keys and prompts.

## Colour

| Tone | Variable | Meaning |
|---|---|---|
| Accent | `--run` | An agent works; the main button; a lane that takes the drop |
| Amber | `--amber` | It needs the user. Only the Needs you lane has coloured cards. |
| Green | `--green` | Merged, passed, settled |
| Red | `--red` | An error, a failed pipeline |
| Violet | `--qa` | A merge request |

Text on a colour uses the `-t` variable of the tone. Text has a contrast of 4.5 or more in the light and the dark theme.

## Motion

A card that changes its lane flies there in less than one second, with a ring in the colour of the lane, and the other cards make room (`ui/motion.js`). With reduced motion, nothing moves.

## Logo

A tired cat in a tie next to a factory (the user's design). It does not look good small, so the header shows only the name. The connect form shows it as a mask in the text colour. The app icon is white lines on a near-black tile; Prompt Factory 1 has black lines on white. Do not put it on an accent tile.
