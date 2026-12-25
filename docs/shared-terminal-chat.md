# Shared Terminal Chat (Rust desktop)
Ordinary Chat is still isolated. Expand **Shared terminal** in the right sidebar and choose a visible local or SSH tab. The badge names the terminal and selected AI destination. Only excerpts you select, review and explicitly send leave the terminal. Redaction is best effort: remove any remaining credentials and personal information yourself.

## Diagnosing the terminal you are using
For the first version, the AI can request three fixed, read-only operations: current working directory, OS name, and UTC time. They do not start a second shell, accept arbitrary shell strings, modify files or inspect your environment. Commands suggested in ordinary Markdown never execute. Changing directories yourself before launching the helper changes the directory the AI sees.
1. At an empty POSIX shell prompt, click **Prepare shared actions**. Inspect/copy the first command and run it in the indicated tab. It requires Python 3. Paste the one-time code only when the foreground helper asks for it, **not** at your shell prompt. The command itself contains no token.
2. Ask the selected AI for a diagnostic plan. Inspect the action names and approve. Alternatively, explicitly grant one batch of up to three fixed actions. Grants expire within two minutes and results appear in both the terminal and a review field. Nothing is forwarded until you choose **Send reviewed excerpt**.
3. Type in the terminal or choose **Stop / take over** to cancel. Already-completed actions are not undone. Disconnects, target changes and changing the AI source invalidate the pending offer; there is no automatic retry.

## Compatibility
Plain read-only excerpts work with visible supported terminal connections. Action execution requires a foreground POSIX Python helper on the target and a trusted loopback link to the desktop's dynamically assigned port. For an SSH target, an operator-managed reverse SSH tunnel to the same loopback port is necessary; the app does not open a tunnel or reuse SSH credentials. Native Windows PowerShell/ConPTY does not run this POSIX helper; use reviewed excerpts instead. Do not expose the desktop listener on the LAN. CLI accounts keep their existing verified provider/version restrictions. Unsupported CLIs stay interactive-only; no account or model capabilities are inferred.

## Maintainer checks
Run frontend policy/delivery tests, Python real-PTY helper tests, backend cargo tests, frontend typecheck/export, then the local HTTP/WS sidecar and browser acceptance scripts in test/shared-pty-accept*. Fixtures use synthetic inputs. Native macOS packaging is a separate gate.
