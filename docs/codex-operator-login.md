# M2.4b.5b.2 — Operator-only Codex login acceptance

Status: procedure prepared; no real account or inference has been tested. This
is a manual acceptance gate, not an application login feature. Do not run it
in GitHub Actions or on the ordinary WinkTerm service account.

## Preconditions

- Use a disposable macOS 15 or Linux VM, unprivileged account, no real files,
  SSH keys/agents, host shared folders, or production WinkTerm database.
  Prefer a VM with a graphical browser for the first ChatGPT test.
- Obtain WinkTerm Rust built from a reviewed commit and the official native
  Codex 0.173.0 archive for the VM's OS/architecture. Verify archive SHA-256
  against the pinned manifest in .github/scripts/check-codex-native.py and
  extract only the official binary. Keep binaries and parent directories
  trusted; do not run a package-manager shell shim. Confirm the VM OS and
  architecture. Do not elevate privileges.
- Complete one authentication mode at a time. This runbook covers manual
  ChatGPT sign-in first; separate API-key mode remains untested. Do not copy
  auth.json, use browser cookies or supply tokens from another application.

## macOS / Linux: initial no-credential baseline

The following examples use POSIX sh/bash in the dedicated VM. Replace the
two example executable paths with verified absolute paths before execution.

```sh
WINKTERM="$HOME/bin/winkterm-rust"
CODEX="$HOME/bin/codex"
ROOT="$HOME/winkterm-codex-chatgpt-acceptance"
```

These variables choose the two binaries and a new root. They do not create
directories or run any program. The root must not exist. Do not point it at
your usual home or a repository.

```sh
"$WINKTERM" codex-check --binary "$CODEX" --offline-root "$ROOT"
```

This creates private home/codex/work/tmp directories and runs version only.
Require cli_version 0.173.0, credentials_checked false, inference_verified
false. Stop on failure. The official CLI may initialize its home even for
version; do not delete those generated entries.

```sh
(
  umask 077
  set -C
  printf '%s\n' 'cli_auth_credentials_store = "file"' \
    'check_for_update_on_startup = false' > "$ROOT/codex/config.toml"
)
```

This exclusively creates the isolated CLI config, with a private file mode,
without overwriting an existing file. File storage is chosen for this test
to keep the selected auth store explicit; the CLI may subsequently write
sensitive credentials to auth.json. Do not read, copy or share that file.
If the config already exists or the command fails, stop and investigate
without printing potentially sensitive contents.

```sh
"$WINKTERM" codex-check --binary "$CODEX" --login-root "$ROOT"
```

This revalidates the private directories and runs only version/login status.
Require credentials_checked true, credentials_present null and
inference_verified false before any sign-in. Null means unknown (the
upstream CLI can use the same nonzero exit for no login and for errors).
If it reports true unexpectedly, stop; do not proceed.

## Manual ChatGPT authentication

In the disposable VM, open the official login flow with the native binary:

```sh
(
  cd "$ROOT/work" || exit 1
  env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin \
    HOME="$ROOT/home" CODEX_HOME="$ROOT/codex" TMPDIR="$ROOT/tmp" \
    "$CODEX" login
)
```

This launches official interactive sign-in with a minimal environment, not
WinkTerm. Complete the official browser flow locally, verifying the intended
account and ChatGPT mode. If the browser cannot start with the minimal
environment, use only the official displayed browser flow within the VM;
do not copy callback URLs, device codes, tokens, or credentials into chat,
logs, CI or another machine. Stop if an unexpected provider or billing
mode is presented. No inference command is authorized here.

Then run the same sanitized WinkTerm status check:

```sh
"$WINKTERM" codex-check --binary "$CODEX" --login-root "$ROOT"
```

Require credentials_checked true, credentials_present true,
inference_verified false. This indicates CLI-reported credential presence
only, not model entitlement or successful inference. If null, stop and
inspect the environment locally without sharing raw CLI output.

## Evidence and stop conditions

Record only OS version/architecture, WinkTerm commit, CLI version, intended
authentication mode (operator-confirmed), sanitized before/after JSON and
pass/fail. No email, account IDs, auth files, screenshots of sign-in,
callback/device codes, tokens, raw CLI output or secret-bearing command
history. Do not claim isolation from this evidence: a separate OS boundary,
canary tests and explicit inference approval are still required.

Windows positive account procedure remains unvalidated; use a separate
disposable Windows VM and its native CLI when preparing that test. Do not
reuse this Unix shell procedure on Windows. Apple Silicon native CI
version/status evidence is independent of this manual sign-in.
After recording the sanitized evidence, sign out via the official CLI in
the same isolated environment if desired, then dispose of the test VM
according to the operator's retention policy. Never recursively delete
an arbitrary directory from a supplied path.

Official references:
- https://developers.openai.com/codex/auth
- https://github.com/openai/codex/releases/tag/rust-v0.173.0
- https://github.com/openai/codex/blob/rust-v0.173.0/codex-rs/cli/src/login.rs
