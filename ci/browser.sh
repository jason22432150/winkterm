#!/usr/bin/env bash
set -euo pipefail
python3 ci/check-lock-registry.py scripts/package-lock.json
npm --prefix scripts ci --registry=https://registry.npmjs.org --ignore-scripts --no-audit --no-fund
binary="$(realpath ci-out/rust/winkterm-rust)"
chmod 0755 "$binary"
web="$(mktemp -d)"
trap 'rm -rf -- "$web"' EXIT
tar -xf ci-out/web/winkterm-web.tar.gz -C "$web"
CHROME_PATH="$(find /ms-playwright -type f -name chrome-headless-shell -print -quit)"
test -n "$CHROME_PATH" && test -x "$CHROME_PATH"
export CHROME_PATH
node scripts/rust-static-browser-e2e.mjs "$binary" "$web"
node scripts/rust-static-browser-e2e.mjs "$binary" "$web" --desktop
