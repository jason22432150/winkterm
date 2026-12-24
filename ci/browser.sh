#!/usr/bin/env bash
set -euo pipefail
node --version
node --test ci/check-lock-registry.test.mjs
node ci/check-lock-registry.mjs scripts/package-lock.json
npm --prefix scripts ci --registry=https://registry.npmjs.org --ignore-scripts --no-audit --no-fund
binary="$(realpath ci-out/rust/winkterm-rust)"
chmod 0755 "$binary"
web="$(mktemp -d)"
trap 'rm -rf -- "$web"' EXIT
tar -xf ci-out/web/winkterm-web.tar.gz -C "$web"
CHROME_PATH="${CHROME_PATH:-$(find /ms-playwright -type f -name chrome-headless-shell -print -quit)}"
test -n "$CHROME_PATH" && test -x "$CHROME_PATH"
export CHROME_PATH
# Python security regressions run in the Python-pinned linux-runtime job.
node scripts/rust-static-browser-e2e.mjs "$binary" "$web"
node scripts/rust-static-browser-e2e.mjs "$binary" "$web" --desktop
