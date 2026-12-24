# Native Tauri shell and Rust sidecar implementation plan

Parent is verified secure Rust checkpoint 524e76d. The desktop application shall host the same React/xterm.js/noVNC static UI; no Python embedded launcher and no Node runtime. This is an opt-in native alpha, not a replacement until physical platform acceptance.

## Security and lifecycle contract
- A Tauri Rust-only launcher starts a known bundled adjacent sidecar; no JS shell/IPC permission or arbitrary executable/browser path. Use explicit private app data, generated access key and dedicated empty/private HOME for initial shell. No old `~/.winkterm` import or real AI provider secrets.
- Desktop backend accepts `WINKTERM_DESKTOP_READY=1`, `WINKTERM_BIND=127.0.0.1:0`, absolute dedicated database/static paths and strong key, not RBAC. Reject invalid config before touching data. The actual listener's OS-assigned loopback address becomes the sole browser allowlist.
- Backend writes exactly one JSON readiness record to stdout; diagnostics use stderr. Parent verifies exact origin, healthy Rust status and authentication before displaying webview. Key is injected only into trusted top-level same-origin document, never query or logs. Deny off-origin navigation/popups; no external IPC; desktop CSP constrains script/connection/frame/object/form origins. Next hydration requires trusted inline scripts/styles, not a general hostile-content sandbox.
- Parent's private stdin EOF is shutdown signal; no HTTP shutdown route. Backend stops accepting, prevents new local/SSH reservations, cancels pending reservations, signals current local/remote workers and waits bounded time for direct local PTY child supervisor cleanup. Remote termination is best effort. Force kill fallback is not a guarantee of child cleanup.
- No automatic host shell command or credential reuse. Separate app data/state. Runtime document exact missing Linux GTK/WebKit dev headers, Windows/macOS native acceptance and packaged app test.

## Tasks and tests
1. Write real isolated desktop readiness test (bound dynamic origin, auth, hostile origin denial, real local PTY PID, EOF process exit/child gone, invalid non-loopback fails before DB). Run against prior binary and observe missing readiness. Implement sidecar protocol and registry close; re-run positive/negative, original backend and PTY tests.
2. Write Rust launcher tests for readiness parsing, origin validation, no key logging, private environment and shutdown/abort. Implement Tauri v2 shell source/config with pinned lock, static bundle resource and sidecar packaging script. Run tests/check config, confirm native dependencies/runner; if absent, explicitly report no actual native package, do not label as release.
3. Wire Origin Linux sidecar fixture and optional native package gate only where actual toolchain and WebKit runtime exist; document native arm64/x64 Mac/Windows/Linux commands, Android separate remote client. No deploy or main merge.
