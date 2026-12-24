#!/usr/bin/env bash
# Manual/private macOS Apple Silicon runner, intentionally not Origin CI.
# Run only in a disposable clean native checkout after operator authorization.
set -euo pipefail

if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
  echo 'Native Apple Silicon macOS runner required (not Linux, Rosetta or cross-compilation).' >&2
  exit 2
fi
if [[ "$(sysctl -in sysctl.proc_translated 2>/dev/null || printf 0)" == 1 ]]; then
  echo 'Rosetta is not native Apple Silicon validation.' >&2
  exit 2
fi
cd "$(git rev-parse --show-toplevel)"
target=aarch64-apple-darwin
test "$(rustc -vV | sed -n 's/^host: //p')" = "$target"
test "$(node -p 'process.versions.node.split(".")[0]')" = 24
xcode-select -p >/dev/null
xcrun --sdk macosx --show-sdk-path >/dev/null
cargo tauri --version | grep -Eq '^tauri-cli 2\.13\.1$'
python3 --version
# OpenSSL 3 is needed for the real TLS redirect fixtures and native SSH.
openssl version | grep -Eq '^OpenSSL 3\.'
test -z "$(git status --porcelain)"
if find frontend -maxdepth 1 -name '.env*' ! -name '.env.example' -print -quit | grep -q .; then
  echo 'Use a fresh build checkout without private frontend .env files.' >&2
  exit 2
fi
# Never import signing keys or use real account credentials for a private
# test. Refuse signing credentials provided by an unrelated runner setup.
for name in APPLE_SIGNING_IDENTITY APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD \
  APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH APPLE_ID APPLE_PASSWORD \
  TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD; do
  if [[ -n "${!name:-}" ]]; then
    echo 'Use a dedicated private test runner without release signing credentials.' >&2
    exit 2
  fi
done
unset CARGO_TARGET_DIR NEXT_PUBLIC_API_URL NEXT_PUBLIC_WS_URL NEXT_PUBLIC_RUST_ANDROID
export NEXT_TELEMETRY_DISABLED=1 NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH=1 NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC=1
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 RUST_TEST_THREADS=4
# Private state and test temp, never legacy/user application data.
mkdir -p ci-out/macos
tmp="$(mktemp -d "$PWD/ci-out/macos/tmp.XXXXXXXX")"
chmod 700 "$tmp"
export TMPDIR="$tmp"
cargo test --locked --all-targets --manifest-path backend-rust/Cargo.toml
cargo test --locked --manifest-path cli-rust/Cargo.toml
npm --prefix frontend ci --ignore-scripts --no-audit --no-fund
node --experimental-strip-types --test frontend/tests/*.test.mjs
npm --prefix frontend run build
cargo build --locked --release --target "$target" --manifest-path backend-rust/Cargo.toml --bin winkterm-rust
python3 desktop-rust/prepare.py
(
 cd desktop-rust
 cargo tauri build --target "$target" --bundles app -- --locked
)
app="$PWD/desktop-rust/src-tauri/target/$target/release/bundle/macos/WinkTerm Rust Desktop.app"
test -d "$app"
for bin in "$app/Contents/MacOS/winkterm-desktop" "$app/Contents/MacOS/winkterm-rust"; do
  test -x "$bin"
  test "$(lipo -archs "$bin")" = arm64
  file "$bin"
  otool -L "$bin"
done
cmp "$app/Contents/Resources/web/index.html" frontend/out/index.html
cmp "$app/Contents/Resources/notices/LICENSE" LICENSE
cmp "$app/Contents/Resources/notices/MIT-prior-contributions.txt" LICENSES/MIT-prior-contributions.txt
# Actual packaged-sidecar readiness/auth/exit with disposable fixture data.
WINKTERM_REAL_SIDECAR="$app/Contents/MacOS/winkterm-rust" \
WINKTERM_REAL_WEB="$app/Contents/Resources/web" \
  cargo test --locked --manifest-path desktop-rust/launcher-core/Cargo.toml
# This logs the actual signature status only, never signs or notarizes.
if codesign --verify --deep --strict "$app"; then
  echo 'Local code-signature verification passed; this is not notarization.'
else
  echo 'Local code-signature verification unavailable; private test build only.' >&2
fi
archive="$PWD/ci-out/macos/winkterm-native-macos-arm64-test.zip"
test ! -e "$archive"
ditto -c -k --sequesterRsrc --keepParent "$app" "$archive"
(cd ci-out/macos && shasum -a 256 "$(basename "$archive")" > "$(basename "$archive").sha256")
echo 'Packaged test candidate only: actual GUI startup, window close, macOS permission and signing acceptance remain manual.'
