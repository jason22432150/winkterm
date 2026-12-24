#!/usr/bin/env bash
set -euo pipefail
export CARGO_BUILD_JOBS=4 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 RUST_TEST_THREADS=4
# SQLite and process fixtures should use the reserved CI disk, not tmpfs.
mkdir -p ci-out/test-tmp
export TMPDIR="$PWD/ci-out/test-tmp"
rustc --version
cargo --version
cargo test --locked --all-targets --manifest-path backend-rust/Cargo.toml
cargo build --locked --manifest-path backend-rust/Cargo.toml
cargo test --locked --manifest-path cli-rust/Cargo.toml
cargo build --locked --manifest-path cli-rust/Cargo.toml
mkdir -p ci-out/launcher-fixture-web
printf '<!doctype html><title>WinkTerm disposable launcher fixture</title>' > ci-out/launcher-fixture-web/index.html
WINKTERM_REAL_SIDECAR="$PWD/backend-rust/target/debug/winkterm-rust" WINKTERM_REAL_WEB="$PWD/ci-out/launcher-fixture-web" cargo test --locked --manifest-path desktop-rust/launcher-core/Cargo.toml
# Native Tauri WebView libraries and actual OS packaging are separate gates.
cargo metadata --locked --no-deps --format-version 1 --manifest-path desktop-rust/src-tauri/Cargo.toml >/dev/null
mkdir -p ci-out/rust
install -m 0755 backend-rust/target/debug/winkterm-rust ci-out/rust/winkterm-rust
install -m 0755 cli-rust/target/debug/winkterm-rust-cli ci-out/rust/winkterm-rust-cli
