#!/usr/bin/env bash
# Builds the release app and installs it for the current user (no root):
#   ~/.local/bin/prompt-factory-2
#   ~/.local/share/applications/prompt-factory-2.desktop   (app launcher entry)
#   ~/.local/share/icons/hicolor/*/apps/prompt-factory-2.png
# Prompt Factory 1 stays as it is: no name and no folder is the same.
# Run it again to update. `scripts/install.sh --uninstall` removes these files.
set -euo pipefail
cd "$(dirname "$0")/.."

NAME=prompt-factory-2
BIN="$HOME/.local/bin/$NAME"
APPS="$HOME/.local/share/applications"
ICONS="$HOME/.local/share/icons/hicolor"

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$BIN" "$APPS/$NAME.desktop" "$ICONS/128x128/apps/$NAME.png" "$ICONS/512x512/apps/$NAME.png"
  command -v update-desktop-database >/dev/null && update-desktop-database "$APPS" || true
  echo "Removed Prompt Factory 2. Its settings stay in ~/.config/$NAME and ~/.local/share/$NAME."
  exit 0
fi

export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --features custom-protocol

mkdir -p "$(dirname "$BIN")" "$APPS" "$ICONS/128x128/apps" "$ICONS/512x512/apps"
# Copy to a temporary name, then rename: an app that runs keeps its old file.
install -m 755 "target/release/$NAME" "$BIN.new"
mv -f "$BIN.new" "$BIN"
install -m 644 icons/128x128.png "$ICONS/128x128/apps/$NAME.png"
install -m 644 icons/icon.png "$ICONS/512x512/apps/$NAME.png"

cat > "$APPS/$NAME.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Prompt Factory 2
Comment=Your T3 Code threads as a board, with your Jira tickets next to it
Exec=$BIN
Icon=$NAME
Terminal=false
Categories=Development;
StartupWMClass=$NAME
DESKTOP

command -v update-desktop-database >/dev/null && update-desktop-database "$APPS" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$ICONS" || true
echo "Installed Prompt Factory 2 $(grep -m1 '^version' Cargo.toml | cut -d'"' -f2) to $BIN"
