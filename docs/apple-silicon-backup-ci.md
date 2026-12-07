# M3.2d.4e-R05-R08 — Apple Silicon backup verification

This operator-only fallback is supplemental evidence, not a replacement GitHub required check. The public PR workflow and its macos-15 matrix entry remain unchanged. R07 head 70108b34001071a5274486bfa24135fe1bd74dce, Rust CI #364 attempt 2 passed; Codex #114 attempt 5 failed with ARM64 job cancelled before runner assignment. Never mark R07 complete from this fallback alone.

## Isolation prerequisites

Use a disposable macOS 15 ARM64 VM on Apple Silicon, not the personal host or an Intel VM. Create a fresh standard user, with no Apple ID, secrets, SSH keys, GitHub login, shared host directories, clipboard, USB passthrough, keychain sync, or host agent sockets. Use isolated NAT with outbound access for public GitHub, Rust/crates downloads only as practical; block access to private LAN/host services at the VM/network layer. No inbound service or public PR runner registration. No privileged execution. Install Git, Python 3.11+, Xcode/CLI tools compatible with the project, and Rust 1.100.1 in the clean guest before the test. Verify the toolchain and Xcode selection; the script records versions but does not enforce a specific Xcode version. Snapshot before executing; discard the guest after extracting reviewed evidence. The script cannot prove VM isolation and confirmation is an operator attestation.

## Execution

Review the exact commit and backup script before execution. In the isolated guest, clone this public repository, checkout the reviewed backup branch commit, then run:

    python3 scripts/ci/apple-silicon-backup.py --confirm-disposable-vm --commit 70108b34001071a5274486bfa24135fe1bd74dce --evidence "$HOME/winkterm-r07-evidence"

The output directory must not exist. The script creates a temporary fresh checkout of the exact SHA, builds the same locked diagnostic binary and runs the existing pinned upstream Codex diagnostic, including empty-root login probe. No sign-in or inference. It fails closed on wrong OS/architecture/commit, command failure or timeout. The evidence directory contains result.json plus step logs and SHA-256 digests. Review logs for sensitive information before sharing; hashes identify log contents but do not authenticate them. No automatic upload or GitHub status publishing. Timeouts are not a process-tree sandbox; discard the entire VM even after failure.

## Acceptance

1. Review script and VM isolation configuration.
2. Verify exact target SHA, native macOS 15 ARM64, Rust version and Xcode version.
3. Build and pinned Codex diagnostic both pass; inspect full logs and result.json.
4. Export only reviewed evidence; destroy VM or revert clean snapshot.
5. Record supplemental evidence in PR; do not synthesize a successful GitHub check or waive original gate. Any permanent replacement gate requires separate explicit policy approval and implementation.

No VM has been provisioned and no native execution has been performed yet.

## R09 hardening

Only the explicitly reviewed R07 SHA is permitted; future targets require a reviewed allowlist update. Step logs are capped at 16 MiB, and timeout/overflow attempts to kill the child process group. Processes escaping that group are not contained by the script; disposable VM remains mandatory. A separate Linux push workflow tests harness logic only, not macOS compatibility. Xcode version remains recorded rather than enforced pending guest compatibility verification.
