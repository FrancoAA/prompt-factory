# Themes

Each file here is one Prompt Factory theme. Prompt Factory reads JSON files from three folders, and the first file with an id wins.

1. Your themes: `~/.config/handoff/themes/` (Settings → App → Appearance → **Open themes folder**).
2. Prompt Factory's themes: `~/.local/share/handoff/themes/`. `scripts/install.sh` copies the files of this folder there. The app also has a copy of the files of this folder in its binary, so an app from a `.dmg`, `.msi` or `.exe` installer has them too. A file in a folder wins over the copy.
3. T3 Code's custom themes: `~/.t3/userdata/themes/`.

To add a theme to Prompt Factory, add its file here and its line to `BUILT_IN` in `src/themes.rs`. A test fails if the two lists are not the same.

The theme's id is the file name without `.json`: letters, digits, `-` and `_`. To change a theme of Prompt Factory, copy its file to your folder with the same name and change the copy. Settings → Appearance shows a new file when you open the page or click **Read the files again**. If a file is not a theme, the page says why.

## Format

```json
{
  "name": "Ember",
  "appearance": "light",
  "colors": { "canvas": "oklch(0.976 0.003 60.7)", "text": "#27272a", "accent": "#c2410c" },
  "variants": { "dark": { "canvas": "#1c1917", "text": "#fafaf9", "accent": "#fb923c" } }
}
```

- `name`: the name in Settings. Optional; the default is the id.
- `colors`: the light palette (or the only palette). Any CSS colour: hex, `rgb()` or `oklch()`.
- `variants.dark`: optional. With it, the theme follows the Mode setting (System, Light, Dark).
- `appearance`: `light` or `dark`, for a theme with one palette.

A role that the file does not give comes from the T3 Code theme (`t3-code.json`) of the same appearance, so a small file is enough. The roles are T3 Code's:

| Role | Use in Prompt Factory |
|---|---|
| `canvas`, `surface`, `surfaceRaised`, `surfaceOverlay` | Backgrounds: the board, cards, the panel, dialogs and menus |
| `text`, `textMuted`, `placeholder`, `iconMuted` | Text and icons |
| `border`, `input`, `focus`, `toolbarBorder` | Lines, fields and the keyboard focus |
| `accent`, `accentForeground`, `accentSurface`, `accentSurfaceForeground` | Buttons and selected items |
| `secondary`, `secondaryForeground`, `muted`, `mutedForeground` | Quiet controls and areas |
| `error*`, `warning*`, `update*` (each with `Foreground` and `Surface`) | Errors, tickets that wait for you, and information |
| `messageAction`, `messageActionForeground` | QA |
| `codeBackground`, `codeForeground` | Code |
| `sidebar`, `sidebarForeground`, `sidebarMutedForeground`, `sidebarControlSurface`, `sidebarRowHover`, `sidebarRowActive`, `sidebarRowSelected`, `sidebarBorder` | The sidebar |

### T3 Code custom themes

A T3 Code custom theme file also works. It has a `canvas` and an `accent`, and Prompt Factory makes the palette from them the same way as T3 Code. Its `colors` change single roles.

```json
{ "name": "Night", "appearance": "dark", "canvas": "#101418", "accent": "#7aa2f7", "colors": { "border": "#2a3038" } }
```
