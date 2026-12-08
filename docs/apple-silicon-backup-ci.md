# M3.2d.4e-R05-R08 — Apple Silicon backup verification

This operator-only fallback is supplemental evidence, not a replacement GitHub required check. The public PR workflow and its macos-15 matrix entry remain unchanged. R07 head 70108b34001071a5274486bfa24135fe1bd74dce, Rust CI #364 attempt 2 passed; Codex #114 attempt 5 failed with ARM64 job cancelled before runner assignment. Never mark R07 complete from this fallback alone.

## Isolation prerequisites

Use a disposable macOS 15 ARM64 VM on Apple Silicon, not the personal host or an Intel VM. Create a fresh standard user, with no Apple ID, secrets, SSH keys, GitHub login, shared host directories, clipboard, USB passthrough, keychain sync, or host agent sockets. Use isolated NAT with outbound access for public GitHub, Rust/crates downloads only as practical; block access to private LAN/host services at the VM/network layer. No inbound service or public PR runner registration. No privileged execution. Install Git, Python 3.11+, Xcode 16.2, and Rust 1.100.1 in the clean guest before the test. Verify the toolchain and Xcode selection; the harness enforces the fixed backup Xcode 16.2 baseline and records the version and build identifier. Snapshot before executing; discard the guest after extracting reviewed evidence. The script cannot prove VM isolation and confirmation is an operator attestation.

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

## R10 VM deployment design (not deployed)

R09 harness CI #1, run 47857167952, attempt 1 passed five tests on b548e1a465990e5b08a33ca730de6e5426f991e7. Select Tart as the candidate Apple Virtualization.framework frontend, subject to host installation and version validation. Prefer a clean Apple restore image over an unreviewed prebuilt image. Record exact restore image provenance and digest, Tart version, guest OS build, Xcode and Rust versions. Suggested initial guest sizing: 4 vCPU, 8 GiB RAM, 80 GiB disk; check host free disk first. Keep a powered-off clean baseline and clone a separate guest for each run; never execute in the baseline. No host mounts, clipboard, bridged networking, host credentials or public PR runner registration. Tart Softnet is a candidate for network isolation, not proof of a complete egress allowlist; verify blocked host and private LAN access including IPv6 before running repository code. If isolation cannot be demonstrated, stop. No automatic privileged network changes on the personal host.

Use the existing R09 harness only after these prerequisites are verified. Obtain evidence through a separately reviewed, limited export channel after execution; do not mount a writable host directory or expose a host agent. Treat logs and JSON as untrusted data; never execute exported content. Destroy only the explicitly identified disposable clone after evidence review, not the baseline. Record cleanup outcome. The historical Xcode 15 assumption was superseded by R13 below; the macOS 15 guest requirement and deployment target are unchanged. No host access or VM installation has been performed. Native acceptance remains blocked pending actual host/guest setup and network tests.

References: https://developer.apple.com/documentation/virtualization/virtualize-macos-on-a-mac ; https://developer.apple.com/xcode/system-requirements/ ; https://tart.run/quick-start/ ; https://tart.run/faq/ .

## R11 Xcode 15 enforcement (historical; superseded by R13)

The backup harness now rejects an in-guest `xcodebuild -version` result unless it is a recognizable Xcode 15.x release with an alphanumeric build identifier. It records the accepted version/build in `result.json` and a distinct `xcode-15-policy` evidence step; policy failure stops before the build or Codex check and keeps overall evidence failed. Invalid UTF-8, excessive output, missing build identifiers, other major versions and extra lines fail closed. The Linux harness CI only tests the parser's positive/negative paths, not Xcode or native macOS execution.

The existing macOS 15 ARM64, unprivileged disposable-VM and reviewed-commit gates remain mandatory. Xcode 15 on a specific macOS 15 guest build is **not** assumed compatible without a real test. This historical gate is superseded by R13. Tart Softnet availability is host-version dependent (current upstream Softnet requires macOS 26 or newer); the host network policy and VM isolation still need operator validation. No VM was provisioned, no host tooling installed and no native verification performed by this change.

## R13 Correct macOS 15 toolchain baseline

The requested operating-system constraint is macOS 15, not Xcode 15. Apple's support table (https://developer.apple.com/xcode/system-requirements/) lists Xcode 15.4 for Sonoma 14.x and Xcode 16.2 for Sonoma 14.5 through Sequoia 15.x. Select Xcode 16.2 as a fixed, non-latest baseline for the isolated backup only; this is not a claim about the GitHub-hosted runner's selected Xcode. The existing public workflows specify macos-15 / macos-15-intel and Rust 1.100.1 without an Xcode version pin. They remain unchanged. R13 requires exact Xcode 16.2 version output and a build identifier, records both, and rejects other versions before compilation. R12 harness CI #3 (47871374829, attempt 1) passed for 163ab4d576f93af178d9033284c65cfc6143151d; new R13 CI and actual VM execution must be verified separately. Native VM isolation, tool installation and real Codex execution are still unverified. No host installation, public runner registration, required-check substitution or merge is authorized by this correction.

## R14 Verify the pinned Rust toolchain before native compilation

R13 backup harness CI #4 (run 47880175532, attempt 1) passed on 42d23f7c53365b527104189fa11199ef2ee56a0a. The backup harness now parses the actual `rustc -vV` output and requires release 1.100.1 and the native `aarch64-apple-darwin` host, in addition to its existing macOS 15, non-root, reviewed commit, and Xcode 16.2 checks. Missing, duplicate, malformed, oversized, or invalid UTF-8 Rust metadata stops before compilation, and the output is recorded in `result.json` under `rust`. The Linux harness workflow exercises passing and rejecting paths but cannot verify native VM execution. This additional gate never substitutes for the original failed Codex ARM64 GitHub required check; no physical host or guest was accessed.

## R15 — exported evidence consistency gate and native VM readiness (not native acceptance)

R14-R02 Linux harness CI #6 (run 47883222883, attempt 1) passed on commit 78fbd439db4789e88a07b35cc4dda6a7cb3907d7. R15 adds a **read-only** consistency checker for operator-exported evidence; this is preparatory work, not a VM deployment, host audit, runner registration, or successful Apple Silicon execution.

On a trusted analysis workstation, after manually reviewing the files exported from a disposable guest, run:

    python3 scripts/ci/verify_apple_silicon_evidence.py --commit 70108b34001071a5274486bfa24135fe1bd74dce --evidence /path/to/reviewed-evidence

The tool reads result.json and six bounded regular log files without executing any exported file, accessing the network or modifying host configuration. It checks reviewed commit, macOS 15, Rust 1.100.1 ARM64, Xcode 16.2, required successful steps, exit codes, and SHA-256 log consistency. It rejects symlinked files, missing files, malformed evidence and unexpected steps. A success only means **internal consistency of the supplied data**, not its authenticity, isolation, real OS provenance, or the GitHub required check. Evidence can be fabricated with internally consistent hashes. Keep original raw evidence in read-only storage, review it for secrets before sharing, and do not automatically upload results.

Native R15 prerequisites remain unfulfilled and must be documented separately before execution:
- Record Apple Silicon host architecture and macOS release; verify supported Tart and Softnet versions. Upstream Softnet requires a macOS 26+ host, but version eligibility alone does not prove correct isolation.
- Obtain a reviewed macOS 15 restore IPSW from a trusted source and record its origin and SHA-256. Install a fresh, non-root disposable guest with the exact Xcode 16.2 and Rust 1.100.1 ARM64 toolchains.
- Record virtual CPU/RAM/disk limits, guest OS build, powered-off clean baseline, clone identity, and the absence of shared folders, clipboard, USB passthrough, host agents, credentials and account synchronization.
- Record **observed** host and private-LAN denial tests for IPv4 and IPv6, and separately verify the limited outbound access needed for public source/build dependencies. NAT alone is insufficient proof. Stop if blocked-network tests fail or the isolation configuration is unknown.
- Snapshot/backup the baseline before testing. Execute only in an explicitly identified throwaway clone; export reviewed non-secret artifacts, then record clone destruction or clean restoration. Do not delete the baseline or change host firewall settings automatically.
- Never label the original PR's cancelled `aarch64-apple-darwin` job as success, even if this supplementary consistency checker passes.

Current blocker: this GitHub-connected environment has no access to an actual Apple Silicon host or disposable macOS 15 VM. Neither network isolation nor native execution has been verified.
