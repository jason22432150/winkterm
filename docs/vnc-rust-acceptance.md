# Rust VNC migration acceptance (M3.1)

Scope: personal-use parity with existing React/noVNC and Python SSH VNC transport. Do not change Python defaults. No Rust VNC route or UI availability until end-to-end acceptance. Codex manual login/inference remains independent.

## M3.1a — capability and authorization

- Dedicated single-use identity-bound tickets bind session ID, stored SSH connection ID, exact port and owner credential generation. Share the existing 30-second TTL, per-owner/global capacity, and revocation registry. No long-lived access key or VNC password in a URL. Initial conventional VNC port range 5900–5999; custom ports outside that range are deliberately unsupported pending an explicit policy decision.
- Before issuing and consuming, authenticate/authorize the current owner, stored SSH target and SSH credential; recheck principal, generation, connection revision/target and host trust before any dial. Do not grant arbitrary target hosts or ports. Revalidate current state for active sessions and close on revocation/target changes. Existing ticket registry alone does not implement those checks.
- Reuse existing origin policy, rate limits and capacity reservations. Never introduce unscoped VNC tickets. No plaintext credentials in logs or ticket data.

## M3.1b–d — transport

Use a dedicated authenticated SSH session with existing strict host-key checks and stored credential handling. Open only direct-tcpip to remote 127.0.0.1 at the authorized port, not an arbitrary TCP host. Use a bounded binary-only WebSocket data path, preserve byte order, handle partial reads/writes, cap frame size and queued bytes, handle heartbeat and slow peers, and reclaim workers/channels on timeout, disconnect, revocation or shutdown. No shell or PTY sharing. Test both directions with real loopback OpenSSH and a synthetic RFB endpoint before real desktop tests.

## M3.1e–g — UI and release

Reuse noVNC, with one-time ticket per connection/reconnect. Keep VNC password browser-side for RFB authentication; no password query parameter. Avoid stale event handlers and unbounded reconnect loops. Feature stays off until Rust routes are complete. Validate real RFB handshake, keyboard/mouse/display/resize, reconnect, wrong credentials, changed host key, invalid/reused tickets, owner isolation, backpressure and cleanup on Linux, macOS 15 and Windows. Separate Apple Silicon runtime verification remains pending. No automatic host trust or production exposure.

Current evidence: M3.1a.1 registry implementation and tests submitted, CI pending. No VNC connectivity claimed.

M3.1a.2: POST /api/auth/vnc-ticket accepts only session_id, credential_id (owner's saved SSH vault UUID, not an SSH PTY attachment ID), port. Require RBAC, configured vault and live Operator or Admin role; no cross-owner Admin override. Issue a port-bound ticket after metadata existence/validation, recheck lease and metadata after insertion, no-store result. Share existing ticket rate budget. Metadata is not cryptographic verification; future consumer must load and authenticate the encrypted credential record, validate exact target/host pin, and enforce authorization during lifetime. Initial scope is saved credentials only. There is still no VNC WebSocket endpoint, connection, or frontend activation. CI pending.

M3.1b.1: dedicated VncTunnel foundation uses the original ApiLease, caller-owned saved SSH UUID, authenticated encrypted record and fresh pinned host verification. Checks cancellation and live role/metadata before and after setup phases. Opens only SSH direct-tcpip to remote loopback at conventional VNC port. No shell sharing or generic destination. Linux fixture uses real OpenSSH and a synthetic RFB banner/binary stream, not a real desktop; cross-platform compile/unit coverage pending. No route or active transport lifecycle yet; setup is blocking and requires admitted worker ownership, bounded queues and periodic revocation checks in subsequent slices. DNS resolution is not bounded by the existing connect timeout. Metadata rechecks do not protect against out-of-band same-ID secret replacement. CI pending.
