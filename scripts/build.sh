#!/usr/bin/env bash
# Builds T3 Code's web app with the board in it. The result is the folder dist/.
#   scripts/build.sh            for the T3 Code on this computer
#   scripts/build.sh v0.1.18    for that version
#   scripts/build.sh --check    checks the types too
# The source of T3 Code (2 GB with its packages) goes to /var/tmp. It is not in this folder,
# because its tools read each package.json above it, and stop at an empty one in your home folder.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
fail() { echo "error: $*" >&2; exit 1; }

check=
[ "${1:-}" != --check ] || { check=1; shift; }
tested=$(cat T3_VERSION)
version=${1:-$(t3 --version 2>/dev/null | grep -o 'v[0-9][^ ]*' || echo "$tested")}
command -v git >/dev/null || fail "git is not installed."
command -v npx >/dev/null || fail "Node.js is not installed."

build=/var/tmp/prompt-factory-2-$(id -u)
mkdir -p -m 700 "$build"
[ -O "$build" ] || fail "$build belongs to another user."
src=$build/t3code
if [ ! -d "$src/.git" ]; then
  echo "Get the source of T3 Code $version"
  mkdir -p "$src"
  git -C "$src" init -q
  git -C "$src" remote add origin https://github.com/pingdotgg/t3code.git
fi
cd "$src"
# Without the large parts that the web app does not need.
git sparse-checkout set --no-cone '/*' '!/.repos/' '!/apps/mobile/' '!/apps/mobile-nitro/' \
  '!/assets/nightly/' '!/docs/' '!/evals/' '!/infra/'
git rev-parse -q --verify "refs/tags/$version" >/dev/null ||
  git -c advice.detachedHead=false fetch -q --depth 1 --filter=blob:none origin "refs/tags/$version:refs/tags/$version" ||
  fail "T3 Code has no release $version."
git -c advice.detachedHead=false checkout -qf "$version"
git clean -fdq apps/web

echo "Add the board to T3 Code $version"
git apply "$root/patches/t3code.patch" ||
  fail "T3 Code $version changed a file that the board needs. The board works with $tested."
cp -R "$root/frontend/src/." apps/web/src/

echo "Install the packages of T3 Code"
npx --yes "$(node -p 'require("./package.json").packageManager')" install \
  --store-dir "$build/store" --frozen-lockfile --ignore-scripts --config.engine-strict=false --reporter=silent \
  --filter '@t3tools/web...' --filter '@t3tools/monorepo' || fail "The packages did not install."

echo "Build"
cd apps/web
unset VITE_HTTP_URL VITE_WS_URL
export T3CODE_WEB_SOURCEMAP=0
node_modules/.bin/vp build >"$build/build.log" 2>&1 &
built=$!

# A new version of T3 Code can change what the board uses, and the build does not see that.
errors=
if [ -n "$check" ] || [ "$version" != "$tested" ]; then
  echo "Check the types"
  # The build first writes the list of the pages. The check needs the board in it.
  until grep -q _chat.board src/routeTree.gen.ts || ! kill -0 "$built" 2>/dev/null; do sleep 0.2; done
  files=$( (cd "$root/frontend/src" && find . -type f; sed -n 's|^+++ b/apps/web/src/|./|p' "$root/patches/t3code.patch") | sed 's|^\./|src/|')
  errors=$(../../node_modules/.bin/effect-tsgo tsc --noEmit -p tsconfig.json 2>&1 | grep -F "$files" || true)
fi
wait "$built" || { tail -30 "$build/build.log" >&2; fail "The build failed. All lines: $build/build.log"; }
[ -z "$errors" ] || { echo "$errors" >&2; fail "The board does not fit T3 Code $version. It works with $tested."; }

rm -rf "$root/dist"
cp -R dist "$root/dist"
echo "Built dist/ for T3 Code $version"
