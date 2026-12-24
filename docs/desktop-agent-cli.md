# Local agent CLI workspace (restricted first phase)

This feature belongs to the single-user desktop loopback sidecar only, not a
public Web/Docker/Android endpoint. It requires the live desktop administrator
credential and host/origin checks, plus an app-local registry.

1. Install the official CLI yourself: [Codex](https://developers.openai.com/codex/cli/),
   [Cursor CLI](https://cursor.com/docs/cli/overview), or
   [Claude Code](https://code.claude.com/docs/en/overview).
2. Select a provider and type the absolute executable path (not a command or
   argument list). Confirm that you trust the installed executable. Verify
   runs its fixed `--version` only, in a private HOME with a cleared environment.
   Matching name/version is a compatibility check, **not** a vendor signature.
   Some package-manager wrappers require additional runtimes on PATH; if the
   fixed system PATH is insufficient, use the official standalone install.
3. Select **Show isolated manual login**. If needed, copy the generated
   command into your trusted terminal. It uses `env -i`, app-specific HOME,
   CODEX_HOME, XDG dirs and TMPDIR. Login remains an explicit vendor-controlled
   interactive flow. The app does not read, copy, or return authentication files
   and does not attempt to inspect the OS keychain. Vendor credential storage
   outside HOME is controlled by the vendor. Never paste keys into the task.
4. Explicitly select one project directory and acknowledge that the provider
   may receive its contents. Root, home, hidden, app-data and project startup
   hook/config roots are rejected. No filesystem enumeration. Selection is
   bound to a canonical path and Unix directory identity, rechecked on launch.
5. Enter an exact supported model ID and prompt; confirm the model request
   (provider quotas/costs may apply). Codex uses fixed argv with
   `--ask-for-approval never exec --ignore-user-config --json --sandbox read-only
   --skip-git-repo-check --model MODEL -`. The prompt is stdin, not shell text.
   The vendor's read-only sandbox is the enforcement boundary; environment
   separation and process groups do not provide independent filesystem
   confinement. The known executable and selected project are trusted.
6. For Codex, the UI polls status, then displays only completed `agent_message` fields,
   not raw logs, stderr, reasoning or tool events. Max 32 KiB per output pipe,
   8 KiB prompt/answer, 120 seconds, one active task, 32 task/project records per
   app launch. Cancel stops the supervised process group and waits for cleanup.
   A task can finish while the UI is hidden; reopen and select it from Recent
   tasks. No approval prompt may be bypassed: a CLI failure or unavailable
   sandbox is a failed task.
7. Codex resume requires the **same** bound project, model, verified executable and
   recorded thread UUID. It uses the explicit session ID, never "last session".
   Unsupported flag combinations fail closed. The UI registry is memory-only;
   restarting WinkTerm clears the selection/history (vendor session storage
   may persist in app-private folders). To start a fresh turn, select Start.

An ordinary project such as `~/Projects/demo` can be selected even when the
operator has `~/.cursor`. The home itself, hidden directories (including
their resolved symlink targets), app data, and projects with unsupported
startup configuration at or above the project outside the operator-home
exception remain ineligible. Starting or resuming checks the project again;
selecting a folder alone does not start an agent.

## Capability and validation limits

- Unix (Linux/macOS): Codex restricted read-only adapter. Actual vendor login
  and paid model requests require manual real-device verification. No automatic
  CLI installation, credentials migration, unattended approval, raw JSONL
  streaming or remote shell command insertion.
- Cursor and Claude: version discovery, isolated manual login and live
  official interactive CLI; unattended headless execution intentionally
  unsupported until configuration/command-approval boundaries are verified.
  Official mode documentation: [Cursor Ask mode](https://cursor.com/changelog/cli-jan-16-2026)
  and [Claude Code CLI permissions](https://code.claude.com/docs/en/cli-reference).
- Windows execution/version discovery is unsupported in this first phase.
- An authenticated local user can inspect the selected project; read-only
  does not guarantee that no other readable system resources are accessible.
  Do not select a project containing secrets. Never rely on this feature as an
  untrusted executable sandbox. No programmatic tool approval is offered.
- Official [Codex CLI flags](https://developers.openai.com/codex/cli/reference/).
  The actual installed CLI must support the restrictive flags, or it fails.
  Tests use only a fake executable and synthetic JSONL; no external account,
  paid API, or real project execution is exercised.

## Interactive Cursor and Claude (Linux/macOS)

The new interactive mode opens a real 90×26 PTY, not a simulated console. For
Cursor it starts with `--mode=ask --model MODEL`; for Claude it starts with
`--permission-mode plan --model MODEL --no-chrome --session-id UUID`. The
initial text is not submitted automatically (it might accidentally answer a
login/trust/permission dialog). Copy the task and paste it when the vendor
prompt is ready, then press Enter. The vendor UI is responsible for tool
permissions and mode changes. The operator must explicitly decide on each
prompt. There is no `--trust`, `--force`, `--yolo`, approval bypass or
unattended write-mode launch. Ask/plan is the initial permission posture, not
an independent OS sandbox; enterprise managed configuration and CLI behavior
remain under vendor/administrator control.

Output is polled as bounded raw PTY bytes and displayed in xterm, with no raw
HTML, persisted log, clipboard addon or automatic action parser. It may include
private vendor messages visible to the user just as in a local terminal. The
input queue is bounded and accepts user terminal keystrokes only. Closing, unmounting or
disconnecting the terminal stops renewing its 20-second lease; the supervisor stops
the task on expiration. There is a 30-minute maximum lease duration. Cancellation
waits for the same process group to be verified cleaned before reporting
cancelled; an unverifiable failure blocks another task in this app session.
Deliberately detached processes or external cloud jobs are outside the
process-group guarantee. The UI only reports vendor terminal exit (status),
not the completion of each individual conversational turn.

Claude resumes an app-recorded exact UUID after successful exit with the same
binding, model and provider. Cursor's native `/resume` picker is available
manually inside its vendor terminal; no automatic unbound last-chat lookup.
Windows native PTY and current vendor login/paid model acceptance remain
unverified. No remote agent is automatically started.

WinkTerm lists only matching official executable names from absolute PATH entries and standard installation locations. This is a non-executing hint, not binary attestation; select an intended path and explicitly authorize its version probe. Custom or unsupported binaries require manual confirmation and may reject unsupported flags.
