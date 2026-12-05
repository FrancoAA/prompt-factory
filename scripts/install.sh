#!/usr/bin/env bash
# Builds the release app and installs it for the current user (no root):
#   ~/.local/bin/prompt-factory
#   ~/.local/share/applications/prompt-factory.desktop   (app launcher entry)
#   ~/.local/share/icons/hicolor/*/apps/prompt-factory.png
#   ~/.local/share/handoff/themes/*.json   (Prompt Factory's themes; yours go in ~/.config/handoff/themes)
# The data folders keep the old name "handoff", so settings, tokens and runs stay.
# Run it again to update. `scripts/install.sh --uninstall` removes these files.
set -euo pipefail
cd "$(dirname "$0")/.."

BIN="$HOME/.local/bin/prompt-factory"
APPS="$HOME/.local/share/applications"
ICONS="$HOME/.local/share/icons/hicolor"
THEMES="$HOME/.local/share/handoff/themes"

# The files of the app before its new name (Handoff).
remove_old_name() {
  rm -f "$HOME/.local/bin/handoff" "$APPS/handoff.desktop" "$ICONS/128x128/apps/handoff.png" "$ICONS/512x512/apps/handoff.png"
}

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$BIN" "$APPS/prompt-factory.desktop" "$ICONS/128x128/apps/prompt-factory.png" "$ICONS/512x512/apps/prompt-factory.png"
  remove_old_name
  # Only the theme files that this script installed; the user's own are in another folder.
  for f in themes/*.json; do rm -f "$THEMES/$(basename "$f")"; done
  command -v update-desktop-database >/dev/null && update-desktop-database "$APPS" || true
  echo "Removed Prompt Factory."
  exit 0
fi

export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --features custom-protocol

mkdir -p "$(dirname "$BIN")" "$APPS" "$ICONS/128x128/apps" "$ICONS/512x512/apps"
# Copy to a temporary name, then rename: a running Prompt Factory keeps its old file.
install -m 755 target/release/prompt-factory "$BIN.new"
mv -f "$BIN.new" "$BIN"
install -m 644 icons/128x128.png "$ICONS/128x128/apps/prompt-factory.png"
install -m 644 icons/icon.png "$ICONS/512x512/apps/prompt-factory.png"
mkdir -p "$THEMES"
install -m 644 themes/*.json "$THEMES/"
# One launcher entry: remove the one with the old name. A running old app keeps its open file.
remove_old_name

cat > "$APPS/prompt-factory.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Prompt Factory
Comment=Jira board that hands tickets to T3 Code agents
Exec=$BIN
Icon=prompt-factory
Terminal=false
Categories=Development;
StartupWMClass=prompt-factory
DESKTOP

command -v update-desktop-database >/dev/null && update-desktop-database "$APPS" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$ICONS" || true
echo "Installed Prompt Factory $(grep -m1 '^version' Cargo.toml | cut -d'"' -f2) to $BIN"
