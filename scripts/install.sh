#!/usr/bin/env bash
# Builds the board and puts it on this computer, for your user only:
#   ~/.local/share/prompt-factory-2/frontend    the page that T3 Code shows
#   ~/.t3/workflows/prompt-factory.mts          Autopilot, a T3 Code workflow
#   ~/.t3/workflows/prompt-factory-jira.mts     the Jira search of the filters, a T3 Code workflow
# Run it again after each update of T3 Code.
#   scripts/install.sh --jira         asks for your Jira token, for the filters that T3 Code does not have
#   scripts/install.sh --uninstall    removes all, also the token
set -euo pipefail
cd "$(dirname "$0")/.."

# macOS does not always have the t3 command in the PATH.
export PATH="$PATH:${T3CODE_HOME:-$HOME/.t3}/bin"
page=${XDG_DATA_HOME:-$HOME/.local/share}/prompt-factory-2/frontend
workflows=${T3CODE_WORKFLOWS:-${T3CODE_HOME:-$HOME/.t3}/workflows}
# The workflow reads this file. Only your user can read it.
login=$HOME/.config/prompt-factory-2/jira.json

if [ "${1:-}" = --uninstall ]; then
  rm -rf "$page" "$workflows"/prompt-factory{,-jira}.mts "$workflows/prompt-factory.ts" "$login" "/var/tmp/prompt-factory-2-$(id -u)"
  echo "Removed. In T3 Code, choose View → Restore Bundled Frontend."
  exit 0
fi

if [ "${1:-}" = --jira ]; then
  shift
  echo "Make a token at https://id.atlassian.com/manage-profile/security/api-tokens"
  read -rp "The address of your Jira (for example https://acme.atlassian.net): " site
  read -rp "Your e-mail address in Jira: " email
  read -rsp "The token: " token
  echo
  # The values do not go in a command, because other users can see the commands that run.
  site=$site email=$email token=$token node -e '
    const { mkdirSync, writeFileSync } = require("fs");
    const { site, email, token } = process.env;
    (async () => {
      // Always https, so that nobody on the network can read the token.
      const origin = `https://${new URL(/^https?:/.test(site) ? site : `https://${site}`).host}`;
      const authorization = `Basic ${Buffer.from(`${email}:${token}`).toString("base64")}`;
      const answer = await fetch(`${origin}/rest/api/3/myself`, { headers: { authorization } });
      if (!answer.ok) throw new Error(`Jira refused this login (${answer.status}).`);
      const file = process.argv[1];
      mkdirSync(require("path").dirname(file), { recursive: true, mode: 0o700 });
      writeFileSync(file, JSON.stringify({ site: origin, email, token }), { mode: 0o600 });
      console.log(`Connected to ${origin} as ${(await answer.json()).displayName}.`);
    })().catch((error) => { console.error(`error: ${error.message}`); process.exit(1); });
  ' "$login"
  # Only the token is new. The page does not change.
  [ -f dist/index.html ] || scripts/build.sh "$@"
else
  scripts/build.sh "$@"
fi

# Not .ts: for a .ts file, Node reads the nearest package.json. A broken one in the
# home folder then stops T3 Code from loading the workflow.
mkdir -p "$workflows"
rm -f "$workflows/prompt-factory.ts"
put() { cmp -s "workflows/$1" "$workflows/$2" || cp "workflows/$1" "$workflows/$2"; }
put prompt-factory.ts prompt-factory.mts
wanted=1
[ ! -f "$login" ] || { put jira.ts prompt-factory-jira.mts; wanted=2; }

# The board starts the workflows at secret addresses, which only the t3 command can read.
hooks='{}'
if command -v t3 >/dev/null; then
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    hooks=$(t3 workflow hooks --json 2>/dev/null | node -e '
      const hooks = JSON.parse(require("fs").readFileSync(0, "utf8"));
      const path = (workflow, name) =>
        hooks.find((each) => each.workflow === workflow && each.name === name)?.path;
      const jira = process.argv[1] === "2" ? path("prompt-factory-jira", "read") : undefined;
      console.log(JSON.stringify({ hook: path("prompt-factory", "start"), jira }))' "$wanted" 2>/dev/null) || hooks='{}'
    [ "$(grep -o /api/hooks/ <<<"$hooks" | wc -l)" -lt "$wanted" ] || break
    sleep 1
  done
fi

# T3 Code loads the page again when the folder changes, so the folder must be complete first.
new=$page.new
rm -rf "$new"
mkdir -p "$(dirname "$page")"
cp -R dist "$new"
[ "$hooks" = '{}' ] || (umask 077; printf '%s\n' "$hooks" >"$new/prompt-factory.json")
rm -rf "$page"
mv "$new" "$page"

echo
echo "Installed. In T3 Code, choose View → Use Custom Frontend… and paste this folder:"
echo "  $page"
echo "The Alt key shows the menu on Linux and Windows. The first time, the board opens by itself."
echo "Later, click the Board icon at the bottom of the sidebar, next to the gear."
if ! grep -q '"hook"' <<<"$hooks"; then
  echo
  echo "Autopilot is not ready. T3 Code must run, and Settings → Labs → Workflows must be on."
  echo "Then run this script again."
fi
if [ "$wanted" = 2 ] && ! grep -q '"jira"' <<<"$hooks"; then
  echo
  echo "The Jira filters are not ready, for the same reason."
fi
