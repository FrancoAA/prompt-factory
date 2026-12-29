#!/usr/bin/env bash
# Builds the board and puts it on this computer, for your user only:
#   ~/.local/share/prompt-factory-2/frontend    the page that T3 Code shows
#   ~/.t3/workflows/prompt-factory.mts          Autopilot, a T3 Code workflow
# Run it again after each update of T3 Code. `scripts/install.sh --uninstall` removes them.
set -euo pipefail
cd "$(dirname "$0")/.."

# macOS does not always have the t3 command in the PATH.
export PATH="$PATH:${T3CODE_HOME:-$HOME/.t3}/bin"
page=${XDG_DATA_HOME:-$HOME/.local/share}/prompt-factory-2/frontend
workflow=${T3CODE_WORKFLOWS:-${T3CODE_HOME:-$HOME/.t3}/workflows}/prompt-factory.mts

if [ "${1:-}" = --uninstall ]; then
  rm -rf "$page" "$workflow" "${workflow%.mts}.ts" "/var/tmp/prompt-factory-2-$(id -u)"
  echo "Removed. In T3 Code, choose View → Restore Bundled Frontend."
  exit 0
fi

scripts/build.sh "$@"

# Not .ts: for a .ts file, Node reads the nearest package.json. A broken one in the
# home folder then stops T3 Code from loading the workflow.
mkdir -p "$(dirname "$workflow")"
rm -f "${workflow%.mts}.ts"
cmp -s workflows/prompt-factory.ts "$workflow" || cp workflows/prompt-factory.ts "$workflow"

# The board starts Autopilot at a secret address, which only the t3 command can read.
hook=
if command -v t3 >/dev/null; then
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    hook=$(t3 workflow hooks --json 2>/dev/null | node -e '
      const hooks = JSON.parse(require("fs").readFileSync(0, "utf8"));
      const hook = hooks.find((each) => each.workflow === "prompt-factory" && each.name === "start");
      console.log(hook?.path ?? "")' 2>/dev/null) || hook=
    [ -z "$hook" ] || break
    sleep 1
  done
fi

# T3 Code loads the page again when the folder changes, so the folder must be complete first.
new=$page.new
rm -rf "$new"
mkdir -p "$(dirname "$page")"
cp -R dist "$new"
[ -z "$hook" ] || (umask 077; printf '{"hook":"%s"}\n' "$hook" >"$new/prompt-factory.json")
rm -rf "$page"
mv "$new" "$page"

echo
echo "Installed. In T3 Code, choose View → Use Custom Frontend… and paste this folder:"
echo "  $page"
echo "The Alt key shows the menu on Linux and Windows. The first time, the board opens by itself."
echo "Later, click the Board icon at the bottom of the sidebar, next to the gear."
if [ -z "$hook" ]; then
  echo
  echo "Autopilot is not ready. T3 Code must run, and Settings → Labs → Workflows must be on."
  echo "Then run this script again."
fi
