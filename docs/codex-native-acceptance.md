# M2.4b.3 — Native Codex authentication and execution acceptance gate

Status: design / NO-GO for live integration. Baseline: 822f0849b9d7eeccfe5fea2d1e0b78a299ddccc8, draft PR #1, CI 47114904268. This document is not evidence of real CLI execution, account access, or a successful inference. No runtime changes.

## Scope and decision

Keep the existing official CLI-managed authentication direction for trusted personal-use native installations. The Python default deployment, existing Chat/Reviewer routes, and disabled-by-default execution policy remain unchanged. No Codex HTTP route, browser-selectable executable, automatic login, account credential import, or CI cloud inference. macOS build/verification stays on macOS 15; distinguish Intel CI from Apple Silicon manual verification.

The official CLI supports ChatGPT subscription sign-in and separately billed API-key sign-in. Test these independently; never silently fall back between them. Official third-party Sign in with ChatGPT / Responses API and app-server documentation is an alternative integration track, not authorization to reuse another application's OAuth client or cached tokens. Do not adopt that preview path without confirming registration/eligibility and its limitations. Prefer the ordinary Responses API for a text-only provider rather than pretending a local Codex agent is text-only.

## Gate A — offline process evidence

- Require all six jobs to finish successfully for the pinned runtime commit; Windows and Unix fixture success alone is insufficient.
- Inspect actual fixture steps, not just job labels. Preserve per-pipe output limits, exact argument boundaries, timeout, cancellation, and descendant cleanup tests.
- Synthetic fixtures do not authenticate, run real agents, or prove a filesystem sandbox.
- No new runtime commit while the baseline CI is still being assessed. Documentation-only changes do not trigger the existing path-filtered workflow.

## Gate B — operator-only native diagnostic

Use a dedicated unprivileged OS account or disposable VM, with an operator-installed, trusted native CLI and a separate credential environment. Do not use the backend service account's normal home or existing development credentials. Verify executable version, origin, architecture, and ownership before running it. On Windows use an actual executable, not a .cmd shim.

The diagnostic now requires explicit `--offline-root <new absolute directory>` (version only) or `--login-root <existing private absolute directory>` in addition to `--binary <absolute native Codex executable>`. The implicit two-argument invocation is rejected. It uses fixed probes, a cleared environment and native supervisors, revalidates the root for login status, and does not log in or invoke inference. Run only in a dedicated trusted OS environment; directory permissions are not a filesystem or keychain sandbox.

Record only OS, architecture, CLI version, intended authentication mode, credential-presence result (true or unknown/null), and exit category. Do not retain raw login output, auth.json, keyring data, tokens, email addresses, or command-line secrets. Credential presence is not account entitlement. Compare results for logged-out state, ChatGPT login, and API-key login in separate environments. Real operator authentication is required for the latter two; no secrets in repository or GitHub Actions.

## Gate C — execution boundary before inference

- Use a separate OS security boundary with no access to ordinary WinkTerm state, SSH vault, user documents, SSH agents, shell startup scripts, or production network services. Independent HOME/CODEX_HOME and working directory are necessary but insufficient.
- Validate ownership and permissions/ACLs of executable and directories and restrict inherited descriptors/handles and environment. Do not trust arbitrary paths from HTTP.
- Confirm real CLI support for fixed JSON, read-only, noninteractive, stdin-only arguments on the selected version. Consider ephemeral rollout and ignore-user-config flags after version compatibility tests. Do not bypass sandbox/approval, enable trust automatically, or enable project/user MCP/plugins. Empty workspace; no repository or real files.
- Verify actual access isolation using harmless synthetic canaries outside the permitted workspace, and check config/credential isolation. No real secrets used as canaries. A read-only sandbox and parser rejection do not prevent file reads; a process group or Job Object is lifetime control, not a sandbox.
- Require bounded stdin implementation, output and deadline limits, deterministic cleanup, and generic sanitized errors before any production integration. Windows fixture stdin is only a tiny fixed prompt; do not expose arbitrary user stdin through it.
- No automatic retries, model fallback, credential switching, or automatic forwarding of terminal history or command output.

## Gate D — one-turn manual inference (not yet authorized or run)

Only after Gate C passes and the operator explicitly initiates a test with known billing mode: send a harmless fixed prompt from an isolated empty workspace, accept a bounded completed JSONL text subset, reject unknown/tool/error/incomplete events and nonzero exit. Record only sanitized pass/fail and version. Parser rejection after execution cannot undo tool calls or data already sent. A live response proves access for that particular account/model/request, not general entitlement. Repeat separately for each OS/auth mode before claiming support. Never make real credentials or paid inference a default CI dependency.

## Acceptance matrix

| Gate | Linux | macOS 15 Intel | Apple Silicon native | Windows |
| --- | --- | --- | --- | --- |
| Offline process fixture | Passed (47114904268) | Passed (47114904268) | Not verified | Passed (47114904268) |
| Real CLI version / unauthenticated status | Passed (47135451632) | Passed (47135451632) | Pending native CI | Passed (47135451632) |
| Positive account login status | Not run | Not run | Not run | Not run |
| OS-level isolation | Not verified | Not verified | Not verified | Not verified |
| ChatGPT account inference | Not run | Not run | Not run | Not run |
| API key inference | Not run | Not run | Not run | Not run |

## Next implementation slice

After Gate A, implement credential-free native preflight hardening and tests (fixed probe arguments, deterministic sanitized result, bounded cleanup, no service environment reuse); then validate real CLI under the isolated operator account before enabling an execution path. Keep frontend capability disabled until real native evidence and explicit consent flow exist. Continue VNC and remaining parity independently if live credentials or suitable isolated machines are unavailable.

## Official references (checked 2026-12-03)

- https://developers.openai.com/codex/auth
- https://developers.openai.com/codex/noninteractive
- https://developers.openai.com/codex/cli/reference
- https://developers.openai.com/siwc/token-sharing-open-source
- https://developers.openai.com/siwc/token-sharing-open-source/codex-app-server
- https://developers.openai.com/siwc/token-sharing-open-source/preview-limitations

## M2.4b.5a — Real version-only CI (passed on x86_64)

The separate Codex native CLI compatibility workflow pins official stable release rust-v0.173.0 and verifies archive sizes and SHA-256 before copying the expected regular executable. It exercises the real WinkTerm version-only diagnostic on Linux x86_64, macOS 15 Intel and Windows x86_64. No login or inference is performed. The workflow is path-filtered and is not a substitute for the six-job runtime CI. Apple Silicon and actual account-mode tests remain separate operator gates. Upstream release: https://github.com/openai/codex/releases/tag/rust-v0.173.0

## M2.4b.5b.1 — Empty-root status compatibility (passed on x86_64)

Version-only compatibility passed all three native jobs in CI 47126489633 (592cc80); full runtime CI 47126489377 passed on the same commit. The expanded test uses the same downloaded official binary and new diagnostic root, writes only a disposable config.toml selecting file credential storage and disabling update checks, then invokes WinkTerm --login-root. Expect credentials_checked=true, credentials_present=null, inference_verified=false; never treat null as proof of logout. In upstream rust-v0.173.0, run_login_status exits 1 for both missing credentials and errors, as documented by its implementation: https://github.com/openai/codex/blob/rust-v0.173.0/codex-rs/cli/src/login.rs . No sign-in, auth file creation, real credentials or paid inference. This does not satisfy positive login or OS isolation gates.

For subsequent operator acceptance, use a dedicated unprivileged account/VM, a verified native CLI, and a root created by the version-only check. Authenticate through the official CLI under the dedicated account with explicit HOME/CODEX_HOME, rather than copying credentials from an ordinary account. Do not perform login in CI, share raw CLI output or upload auth files. A successful sanitized login probe establishes only the selected CLI's reported credential presence. Confirm the intended account/billing mode locally; do not infer it from the status boolean. No live inference until the OS-isolation acceptance gate is satisfied.

M2.4b.5b.1 correction: CI 47130701463 failed before login status on every platform because the real version probe left entries in its newly created CODEX_HOME. The root is still fresh, but its contents are not necessarily empty. The corrected test checks that auth.json and config.toml are absent (including dangling symlinks), retains exclusive config creation and the empty working-directory requirement, and verifies no auth file after the status probe. No upstream-generated files are removed and the exact JSON assertion remains. The nature of the generated entries was not established by the original logs. CI revalidation pending.

Real version and unauthenticated status compatibility passed all three platforms in CI 47133058845 on f9b4c9a. Full runtime CI 47133058829 was not green: the Unix negative-path synthetic fixture failed with Local command input failed. The nonzero-exit script did not consume stdin; the corrected fixture reads and verifies the prompt before exit and asserts expected exit status. Production error handling is unchanged. Full CI revalidation pending.

Full revalidation passed on 38e12b5: all six runtime jobs in 47135451486 and all three real upstream CLI jobs in 47135451632. Gate A evidence and x86_64 credential-free status compatibility are satisfied. Positive account validation and Gates C/D remain NO-GO. See [operator login runbook](codex-operator-login.md). Add the pinned official aarch64-apple-darwin archive to the independent real CLI CI on macos-15; its new result is pending. The existing full runtime CI still defaults to macos-15-intel, and ARM64 version/status success alone will not establish full ARM64 runtime or inference acceptance.

On d9f91f0, CI 47237845434 passed all four real official CLI version/status jobs, including macOS 15 Apple Silicon native, and runtime CI 47237845489 passed all six jobs. This closes the ARM64 version/unauthenticated-status CI gap only; full native ARM64 runtime coverage, positive account validation, Gate C and Gate D remain separate and unverified.
