#!/usr/bin/env bash
set -euo pipefail
export NEXT_TELEMETRY_DISABLED=1
node --version
npm --prefix frontend ci --ignore-scripts --no-audit --no-fund
node --experimental-strip-types --test frontend/tests/*.test.mjs test/shared-pty-policy.test.mjs test/shared-chat-delivery.test.mjs
NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH=1 NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC=1 npm --prefix frontend run build
test -s frontend/out/index.html
mkdir -p ci-out/web
tar -C frontend/out -czf ci-out/web/winkterm-web.tar.gz .
