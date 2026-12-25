#!/usr/bin/env bash
set -euo pipefail
binary="$(realpath ci-out/rust/winkterm-rust)"
cli="$(realpath ci-out/rust/winkterm-rust-cli)"
chmod 0755 "$binary" "$cli"
export HOME="$(mktemp -d)" SHELL=/bin/sh
trap 'rm -rf -- "$HOME"' EXIT
python3 backend-rust/tests/static_web_live.py "$binary" "$cli"
python3 backend-rust/tests/ws_live.py "$binary" --smoke
python3 backend-rust/tests/session_events_live.py "$binary"
python3 backend-rust/tests/pty_secrets_live.py "$binary"
python3 backend-rust/tests/desktop_ready_process_test.py
python3 backend-rust/tests/desktop_ready_live.py "$binary"
python3 backend-rust/tests/desktop_ai_live.py "$binary"
python3 backend-rust/tests/sidebar_cli_surface.py
python3 backend-rust/tests/desktop_cli_chat_live.py "$binary"
python3 backend-rust/tests/chat_live.py "$binary"
python3 backend-rust/tests/ai_preview_live.py "$binary"
mkdir -p ci-out/package/winkterm-linux/web
cp "$binary" ci-out/package/winkterm-linux/winkterm-rust
cp "$cli" ci-out/package/winkterm-linux/winkterm-rust-cli
tar -xf ci-out/web/winkterm-web.tar.gz -C ci-out/package/winkterm-linux/web
test -s ci-out/package/winkterm-linux/web/index.html
# Exercise the same production export before packaging, in this Python-pinned job.
python3 backend-rust/tests/web_session_live.py "$binary" ci-out/package/winkterm-linux/web
cp LICENSE ci-out/package/winkterm-linux/
cp -r LICENSES ci-out/package/winkterm-linux/
cp docs/rust-origin-quickstart.md ci-out/package/winkterm-linux/SETUP.md
cp docs/cli-chat-provider-compatibility.md docs/shared-terminal-chat.md ci-out/package/winkterm-linux/
tar -C ci-out/package -czf ci-out/package/winkterm-rust-linux-x86_64-test.tar.gz winkterm-linux
(cd ci-out/package && sha256sum winkterm-rust-linux-x86_64-test.tar.gz > winkterm-rust-linux-x86_64-test.tar.gz.sha256)
