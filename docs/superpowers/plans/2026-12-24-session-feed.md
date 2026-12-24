# Rust live session inventory implementation plan

Origin parent: 8d5bfbd (experimental Rust migration). Preserve legacy Python behavior. Add a **read-only**, optional live Rust session inventory, without automatically attaching sessions or handing out SSH connection capabilities.

- Test direct `/api/sessions/events`: deny query key, unauthenticated and viewer; emit authorized snapshot for operator/admin; verify initial/closes/creation and revoked token ending stream against disposable PTY; no shell commands beyond fixture startup. Cap concurrent streams per owner globally, periodically re-check exact original authorization.
- Implement SSE as a bounded snapshot stream, deterministic sorted roster and heartbeat, with no unbounded event queue or historical credentials. Connection drop frees admission; no writes, no redirects, no persistent query secret. Admin local terminal visibility and operator own SSH visibility match existing GET inventory.
- Add incremental parser contract: fragmented frames, CRLF, malformed/oversized payloads, forbidden fields, duplicate rows and unknown event fail closed. UI subscribes via fetch with exact-origin, credential-free health gate plus header auth, abort on changed origin/key, inactivity timeout or unmount. Manual refresh remains; no implicit backend fallback or automatically opening another terminal.
- Re-run full Rust/API test suite, browser and TS contract tests; verify real snapshot stream and web UI if suitable. Commit independently; do not merge/ship.
