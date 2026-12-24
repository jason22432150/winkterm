#!/usr/bin/env bash
# Private Linux x86_64 native test build. No release or deployment.
set -euo pipefail
test "$(uname -m)" = x86_64
dir="$PWD/ci-out/native"
mkdir -p "$dir"
if [[ "${1:-}" == "--origin" ]]; then
  # The dedicated Origin image is an isolated Debian 13 container. Do not
  # request sudo or try to modify a user's system if it runs unprivileged.
  if [[ "$(id -u)" != 0 ]]; then
    echo 'Native CI requires a disposable container capable of installing signed Debian development packages; no sudo attempted.' >&2
    exit 1
  fi
  . /etc/os-release
  test "$ID" = debian && test "$VERSION_CODENAME" = trixie
  mkdir -p "$dir/empty-sources" "$dir/apt-lists/partial"
  cat > "$dir/snapshot.list" <<'SOURCES'
deb [signed-by=/usr/share/keyrings/debian-archive-keyring.gpg check-valid-until=no] https://snapshot.debian.org/archive/debian/20261221T000000Z/ trixie main
deb [signed-by=/usr/share/keyrings/debian-archive-keyring.gpg check-valid-until=no] https://snapshot.debian.org/archive/debian/20261221T000000Z/ trixie-updates main
deb [signed-by=/usr/share/keyrings/debian-archive-keyring.gpg check-valid-until=no] https://snapshot.debian.org/archive/debian-security/20261221T000000Z/ trixie-security main
SOURCES
  apt_opts=(-o "Dir::Etc::sourcelist=$dir/snapshot.list" -o "Dir::Etc::sourceparts=$dir/empty-sources" -o "Dir::State::lists=$dir/apt-lists")
  apt-get "${apt_opts[@]}" update
  DEBIAN_FRONTEND=noninteractive apt-get "${apt_opts[@]}" install -y --no-install-recommends \
    libglib2.0-dev libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev \
    libssl-dev pkg-config build-essential python3 file binutils
  dpkg-query -W -f='${Package}\t${Version}\n' \
    libglib2.0-0t64 libgtk-3-0t64 libwebkit2gtk-4.1-0 libjavascriptcoregtk-4.1-0 \
    > "$dir/native-runtime-dependencies.tsv"
elif [[ -n "${WINKTERM_NATIVE_SYSROOT:-}" ]]; then
  # Unprivileged developer/test machine: the preexisting private sysroot must
  # match this runner's runtime. No global APT installation takes place.
  root="$(realpath "$WINKTERM_NATIVE_SYSROOT")"
  test -d "$root/usr/lib/x86_64-linux-gnu/pkgconfig"
  export PKG_CONFIG_SYSROOT_DIR="$root"
  export PKG_CONFIG_LIBDIR="$root/usr/lib/x86_64-linux-gnu/pkgconfig:$root/usr/share/pkgconfig"
  unset PKG_CONFIG_PATH
  for pkg in glib-2.0 gtk+-3.0 webkit2gtk-4.1 javascriptcoregtk-4.1; do
    printf '%s\t%s\n' "$pkg" "$(pkg-config --modversion "$pkg")"
  done > "$dir/native-runtime-dependencies.tsv"
else
  echo 'Use --origin in the isolated CI container or set WINKTERM_NATIVE_SYSROOT to a verified local sysroot.' >&2
  exit 1
fi
rustc -V
cargo -V
pkg-config --modversion glib-2.0 gtk+-3.0 webkit2gtk-4.1 javascriptcoregtk-4.1
# Consume the exact core and React artifacts, never rebuild/relabel those
# inputs as a release or load a remote server.
test -f ci-out/rust/winkterm-rust && test ! -L ci-out/rust/winkterm-rust
# Origin restored artifacts may not preserve the producer executable mode.
chmod 0755 ci-out/rust/winkterm-rust
test -s ci-out/web/winkterm-web.tar.gz
test ! -e frontend/out
mkdir -p frontend/out
tar -xf ci-out/web/winkterm-web.tar.gz -C frontend/out
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0
unset CARGO_TARGET_DIR
mkdir -p "$dir/tmp"
export TMPDIR="$dir/tmp"
python3 -B -m unittest discover -s desktop-rust/tests -v
python3 -B ci/native-package.test.py
python3 desktop-rust/prepare.py --ci-test
cargo build --locked --manifest-path desktop-rust/src-tauri/Cargo.toml
# These are the actual resources emitted by tauri-build, not a second mock.
target="$PWD/desktop-rust/src-tauri/target/debug"
test -x "$target/winkterm-desktop"
cmp "$target/winkterm-rust" ci-out/rust/winkterm-rust
cmp "$target/web/index.html" frontend/out/index.html
cmp "$target/notices/LICENSE" LICENSE
cmp "$target/notices/MIT-prior-contributions.txt" LICENSES/MIT-prior-contributions.txt
for bin in "$target/winkterm-desktop" "$target/winkterm-rust"; do
  file "$bin"
  readelf -h "$bin" | grep -q 'Advanced Micro Devices X86-64'
  ldd "$bin" > "$dir/$(basename "$bin").ldd.txt"
  if grep -q 'not found' "$dir/$(basename "$bin").ldd.txt"; then
    cat "$dir/$(basename "$bin").ldd.txt" >&2; exit 1
  fi
done
cargo metadata --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu \
  --manifest-path desktop-rust/src-tauri/Cargo.toml > "$dir/desktop-cargo-metadata.json"
cargo metadata --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu \
  --manifest-path backend-rust/Cargo.toml > "$dir/backend-cargo-metadata.json"
python3 ci/native-package.py "$target" "$dir"
