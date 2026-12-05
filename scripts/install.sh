#!/usr/bin/env bash
# Builds the release app and installs it for the current user (no root):
#   ~/.local/bin/handoff
#   ~/.local/share/applications/handoff.desktop   (app launcher entry)
#   ~/.local/share/icons/hicolor/*/apps/handoff.png
#   ~/.local/share/handoff/themes/*.json         (Handoff's themes; yours go in ~/.config/handoff/themes)
# Run it again to update. `scripts/install.sh --uninstall` removes these files.
set -euo pipefail
cd "$(dirname "$0")/.."

BIN="$HOME/.local/bin/handoff"
APPS="$HOME/.local/share/applications"
ICONS="$HOME/.local/share/icons/hicolor"
THEMES="$HOME/.local/share/handoff/themes"

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$BIN" "$APPS/handoff.desktop" "$ICONS/128x128/apps/handoff.png" "$ICONS/512x512/apps/handoff.png"
  # Only the theme files that this script installed; the user's own are in another folder.
  for f in themes/*.json; do rm -f "$THEMES/$(basename "$f")"; done
  command -v update-desktop-database >/dev/null && update-desktop-database "$APPS" || true
  echo "Removed Handoff."
  exit 0
fi

export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --features custom-protocol

mkdir -p "$(dirname "$BIN")" "$APPS" "$ICONS/128x128/apps" "$ICONS/512x512/apps"
# Copy to a temporary name, then rename: a running Handoff keeps its old file.
install -m 755 target/release/handoff "$BIN.new"
mv -f "$BIN.new" "$BIN"
install -m 644 icons/128x128.png "$ICONS/128x128/apps/handoff.png"
install -m 644 icons/icon.png "$ICONS/512x512/apps/handoff.png"
mkdir -p "$THEMES"
install -m 644 themes/*.json "$THEMES/"

cat > "$APPS/handoff.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Handoff
Comment=Jira board that hands tickets to T3 Code agents
Exec=$BIN
Icon=handoff
Terminal=false
Categories=Development;
StartupWMClass=handoff
EOF

command -v update-desktop-database >/dev/null && update-desktop-database "$APPS" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$ICONS" || true
echo "Installed Handoff $(grep -m1 '^version' Cargo.toml | cut -d'"' -f2) to $BIN"
