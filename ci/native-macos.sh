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
python3 -c 'import sys; assert sys.version_info >= (3, 11), "Python 3.11+ required"'
# The OpenSSL CLI (only) is needed for TLS redirect fixtures. Native SSH
# links the Cargo.lock-pinned vendored library, not Homebrew.
openssl version | grep -Eq '^OpenSSL 3\.'
command -v perl >/dev/null
command -v make >/dev/null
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
# Prevent a runner's Homebrew/vcpkg/pkg-config override from choosing dynamic
# OpenSSL or system libssh2. The executable gate also checks the final link.
unset LIBSSH2_SYS_USE_PKG_CONFIG
for name in OPENSSL_DIR OPENSSL_LIB_DIR OPENSSL_INCLUDE_DIR OPENSSL_LIBS OPENSSL_CONFIG_DIR OPENSSL_NO_VENDOR OPENSSL_STATIC; do
  unset "$name" "AARCH64_APPLE_DARWIN_$name"
done
export OPENSSL_NO_VENDOR=0 AARCH64_APPLE_DARWIN_OPENSSL_NO_VENDOR=0
export OPENSSL_STATIC=1 AARCH64_APPLE_DARWIN_OPENSSL_STATIC=1 LIBZ_SYS_STATIC=1
export NEXT_TELEMETRY_DISABLED=1 NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH=1 NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC=1
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 RUST_TEST_THREADS=4
# Private state and test temp, never legacy/user application data.
mkdir -p ci-out/macos
tmp="$(mktemp -d "$PWD/ci-out/macos/tmp.XXXXXXXX")"
chmod 700 "$tmp"
export TMPDIR="$tmp"
cargo tree --locked --manifest-path backend-rust/Cargo.toml --target "$target" -e features -i openssl-sys > ci-out/macos/openssl-features.txt
grep -F 'openssl-sys feature "vendored"' ci-out/macos/openssl-features.txt
python3 -B -m unittest discover -s desktop-rust/tests -v
cargo test --locked --all-targets --manifest-path backend-rust/Cargo.toml
cargo test --locked --manifest-path cli-rust/Cargo.toml
npm --prefix frontend ci --ignore-scripts --no-audit --no-fund
node --experimental-strip-types --test frontend/tests/*.test.mjs test/shared-pty-policy.test.mjs test/shared-chat-delivery.test.mjs
npm --prefix frontend run build
cargo build --locked --release --target "$target" --manifest-path backend-rust/Cargo.toml --bin winkterm-rust
# Fail before app staging if the raw sidecar still references Homebrew (or
# another non-system library), regardless of Cargo feature flags.
python3 desktop-rust/macos_portability.py binary "$PWD/backend-rust/target/$target/release/winkterm-rust"
python3 desktop-rust/prepare.py
(
 cd desktop-rust
 cargo tauri build --target "$target" --bundles app -- --locked
)
app="$PWD/desktop-rust/src-tauri/target/$target/release/bundle/macos/WinkTerm Rust Desktop.app"
test -d "$app"
staged_web="$PWD/desktop-rust/src-tauri/web"
staged_notices="$PWD/desktop-rust/src-tauri/notices"
gate="$PWD/desktop-rust/macos_portability.py"

# Check every Mach-O and all web/notice bytes before signing. Explicitly sign
# the sidecar first, then the app (which signs its designated main executable
# and seals its resources). Strict verification is a mandatory gate.
python3 "$gate" sign "$app" "$staged_web" "$staged_notices"

# Actual packaged-sidecar readiness/auth/exit with disposable fixture data.
WINKTERM_REAL_SIDECAR="$app/Contents/MacOS/winkterm-rust" \
WINKTERM_REAL_WEB="$app/Contents/Resources/web" \
  cargo test --locked --manifest-path desktop-rust/launcher-core/Cargo.toml
python3 backend-rust/tests/desktop_ready_process_test.py
python3 backend-rust/tests/desktop_ready_live.py "$app/Contents/MacOS/winkterm-rust"
# This test creates a synthetic operator HOME. Its absolute ancestry must
# not include the real runner's home/checkout startup config. Python makes
# a fresh mode-0700 directory below Darwin's system temp, and removes it.
# Keep the rest of the build and all archived outputs checkout-local.
TMPDIR=/private/tmp python3 backend-rust/tests/desktop_ai_live.py "$app/Contents/MacOS/winkterm-rust"
TMPDIR=/private/tmp python3 backend-rust/tests/desktop_cli_chat_live.py "$app/Contents/MacOS/winkterm-rust"
TMPDIR=/private/tmp python3 test/shared-pty-helper.py
TMPDIR=/private/tmp python3 test/shared-pty-accept.py "$app/Contents/MacOS/winkterm-rust"
python3 "$gate" verify "$app" "$staged_web" "$staged_notices"

# A private test archive is not an installer, notarized product or Developer
# ID release. Verify the copied/extracted/mounted app unchanged and signed.
archive="$PWD/ci-out/macos/winkterm-native-macos-arm64-test.zip"
dmg="$PWD/ci-out/macos/winkterm-native-macos-arm64-test.dmg"
test ! -e "$archive" && test ! -e "$dmg"
ditto -c -k --sequesterRsrc --keepParent "$app" "$archive"
zip_check="$(mktemp -d "$tmp/zip-check.XXXXXXXX")"
ditto -x -k "$archive" "$zip_check"
python3 "$gate" verify "$zip_check/WinkTerm Rust Desktop.app" "$staged_web" "$staged_notices"

image_stage="$(mktemp -d "$tmp/dmg-stage.XXXXXXXX")"
ditto "$app" "$image_stage/WinkTerm Rust Desktop.app"
python3 "$gate" verify "$image_stage/WinkTerm Rust Desktop.app" "$staged_web" "$staged_notices"
hdiutil create -format UDZO -fs HFS+ -volname "WinkTerm Rust Desktop Test" -srcfolder "$image_stage" "$dmg"
hdiutil verify "$dmg"
mountpoint="$(mktemp -d "$tmp/dmg-mount.XXXXXXXX")"
mounted=1
trap 'if [[ "$mounted" == 1 ]]; then hdiutil detach "$mountpoint" >/dev/null 2>&1 || true; fi' EXIT
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mountpoint" "$dmg"
python3 "$gate" verify "$mountpoint/WinkTerm Rust Desktop.app" "$staged_web" "$staged_notices"
hdiutil detach "$mountpoint"
mounted=0
(cd ci-out/macos && shasum -a 256 "$(basename "$archive")" > "$(basename "$archive").sha256")
(cd ci-out/macos && shasum -a 256 "$(basename "$dmg")" > "$(basename "$dmg").sha256")
echo 'Verified ad-hoc private test package only; no notarization, Gatekeeper changes, installation or release. Verify actual GUI on a supported separate Mac account.'
