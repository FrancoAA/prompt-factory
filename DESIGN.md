# Design

The look is T3 Code's. Use its components (`~/components/ui`) and its Tailwind colour names (`bg-card`, `text-muted-foreground`, `border-warning`). Do not write a fixed colour, radius or font: each theme of T3 Code sets them. Look at a change in the light theme, the dark theme, and one theme with its own font and square corners.

## Layout

- The sidebar of T3 Code shows the tickets on the board page, with T3 Code's own header, footer and width control.
- The board has five lanes with equal width. Each lane scrolls by itself, and the page scrolls sideways when the window is narrow.
- A thread or a ticket opens at the right, over the board. The lanes do not move. The user can change its width.
- A choice that needs more than one field opens a dialog. A card never has a form.

## Colour

| Tone | Meaning |
|---|---|
| Primary | The main button, the open card, a lane that takes the drop |
| Warning | It needs the user. Only the cards in Needs you have a coloured border. |
| Destructive | An error |
| Success | Passed, merged |

## Motion

A card that changes its lane flies there in less than one second, on top of the board. With reduced motion, nothing moves.
