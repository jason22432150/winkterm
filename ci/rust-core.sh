#!/usr/bin/env bash
set -euo pipefail
export CARGO_BUILD_JOBS=4 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
rustc --version
cargo --version
cargo test --locked --all-targets --manifest-path backend-rust/Cargo.toml
cargo build --locked --manifest-path backend-rust/Cargo.toml
cargo test --locked --manifest-path cli-rust/Cargo.toml
cargo build --locked --manifest-path cli-rust/Cargo.toml
mkdir -p ci-out/rust
install -m 0755 backend-rust/target/debug/winkterm-rust ci-out/rust/winkterm-rust
install -m 0755 cli-rust/target/debug/winkterm-rust-cli ci-out/rust/winkterm-rust-cli
