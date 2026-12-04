# Rust VNC — experimental personal-use deployment and acceptance

This guide is not release approval. Keep the existing Python service and its
data unchanged. The Rust VNC feature is opt-in, separate from production.
Use a trusted personal network, HTTPS/WSS outside explicit loopback, and
an independently verified SSH host key.

## Required flags and prerequisites

| Setting | Where | Purpose |
| --- | --- | --- |
| WINKTERM_VNC_EXPERIMENTAL=1 | Rust process environment | Mount the experimental VNC WebSocket route |
| NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH=1 | Frontend build environment | Select Rust SSH panel |
| NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC=1 | Frontend build environment | Expose Rust VNC tab creation in Rust SSH panel |
| WINKTERM_RBAC_USERS_JSON | Rust process secret environment | Unique admin/operator access tokens; required |
| WINKTERM_VAULT_KEY_FILE or supported native source | Rust process | Enable encrypted SSH vault; exactly one source |
| WINKTERM_DB_PATH | Rust process | Separate database, never the Python data path |
| WINKTERM_ALLOWED_ORIGINS | Rust process | Exact frontend origin, not wildcard |

The two NEXT_PUBLIC flags must be set before rebuilding the static frontend.
They are public configuration, not secrets. Backend and frontend origins
must match their respective HTTP/WS endpoints; the viewer rejects insecure
remote transport and mismatched origins. The backend flag controls the WS
route; the existing ticket endpoint may still mint short-lived tickets
with RBAC/vault enabled when that route is off, but cannot start transport.
Do not open VNC/SSH ports on a public interface for this guide.

For a first test use an isolated local account or VM and a new empty
Rust data directory. Follow the vault and RBAC setup in
[backend README](../backend-rust/README.md#activation-and-key-management):
generate distinct private account tokens and a new private 32-byte master
key or dedicated supported native source. Never overwrite an existing
key. For Windows use the documented Credential Manager source and its
native setup instructions; don't apply Unix chmod to Windows as proof of ACLs.

Example configuration for a separate local Rust instance (values are paths
or nonsecret flags only; inject RBAC secrets separately):
```dotenv
WINKTERM_BIND=127.0.0.1:8001
WINKTERM_DB_PATH=/absolute/private/test-dir/winkterm.sqlite3
WINKTERM_ALLOWED_ORIGINS=http://127.0.0.1:3000
WINKTERM_VNC_EXPERIMENTAL=1
```

In the frontend test environment:
```dotenv
NEXT_PUBLIC_API_URL=http://127.0.0.1:8001
NEXT_PUBLIC_WS_URL=ws://127.0.0.1:8001/ws/terminal
NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH=1
NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC=1
```

From the repository root, `cargo run --locked --manifest-path backend-rust/Cargo.toml`
builds and starts the Rust instance with the selected process environment and
locked dependencies. In a separate shell, `npm --prefix frontend ci` installs
locked frontend dependencies, and `npm --prefix frontend run dev` runs the
local Next development frontend with the configured flags. These commands
do not migrate Python data. Bind the frontend locally for the test; for a
static export use `npm --prefix frontend run build` and a loopback-only
static server. If a runtime backend override exists, select the intended
test origin using the backend UI and reload; don't reuse a production token.

Docker: the default Rust Compose file does not activate VNC or mount a vault
key. For a disposable test, use an uncommitted local override to set the
backend flag, provide the private key read-only with permissions for uid
10001, and supply RBAC through the secret environment. Keep the host port
loopback-only. The frontend is a separate build, not served by Dockerfile.rust.
Don't reuse an existing named volume or change production Compose settings.

## Operator acceptance

1. Start a VNC service bound to the SSH server's own loopback interface,
   with a dedicated test account and desktop. Ports 5900–5999 only.
2. Independently confirm and pin the SSH host key as admin. Sign in as
   the intended operator and save their own SSH credential. Select it
   and re-probe the trusted fingerprint. Do not use an admin's vault
   entry in another account.
3. Open Rust VNC tab, enter VNC password in the Viewer, connect manually.
   No SSH PTY is required; the verified SSH direct-tcpip channel targets
   remote 127.0.0.1 only.
4. Verify display changes after keyboard/pointer input, fit/native scale,
   read-only pointer/key suppression, explicit disconnect and fresh-ticket
   reconnect. Only request remote resize if the disposable server supports
   ExtendedDesktopSize and resizing that desktop is permitted.
5. Verify closing or deactivating tab disconnects, deleting the SSH credential
   or rotating the API token ends transport, and a reload doesn't restore
   Rust VNC tabs. Password must be re-entered; no automatic reconnect.
6. Stop the test processes and disable both VNC flags. Rebuild the frontend
   to hide the experimental tab. Retain the private DB/key only if wanted;
   don't delete or replace existing user data.

## Verification matrix

| Target | Automated evidence | Remaining acceptance |
| --- | --- | --- |
| Linux x86_64 | Real OpenSSH, RFB, Chromium, Xvfb/x11vnc password/input/rendering; synthetic ExtendedDesktopSize | actual resize-capable desktop and WAN test |
| macOS 15 Intel | Native compilation, PTY, Keychain; 12 VNC filtered units and native admission passed (47288129961) | positive native SSH/VNC browser run |
| macOS 15 ARM64 | macOS 15.8.2 ARM64; native PTY, 12 VNC units and admission passed (47290187390); Codex passed | positive native SSH/VNC browser run |
| Windows x86_64 | Native compilation, PTY and Credential Manager; 12 VNC filtered units and native admission passed (47288129961) | positive native SSH/VNC browser run |
| Android/native packaging | Not covered by VNC browser CI | real-device acceptance |

Keep macOS 15 (Intel daily job; native ARM64 milestone dispatch after the
default run completes, to avoid concurrency cancellation). The new native
route smoke uses only disposable RBAC with no vault and cannot dial SSH.
The native filtered tests explicitly exclude real_* Linux fixture tests,
so they are not a claim of a positive remote desktop connection.
Linux remains the only positive end-to-end platform as of the latest
verified run.

Record commit SHA, OS/architecture, browser, VNC server/version, result for
each step and a sanitized failure category. Never record tokens, passwords,
private keys, raw WebSocket URLs, actual remote desktop images or customer data.

## Current limitations

- Experimental, no release/merge approval, no change to Python defaults.
- 4 VNC workers globally, 2 per owner; shared WS and storage budgets.
- 16 KiB WebSocket message/frame cap; clipboard bursts may be rejected.
- Browser view-only is a client-side control, not an authorization policy.
- Remote resize is an opt-in request, not a guarantee; actual native resize
  server still needs acceptance. Legacy VNC authentication alone is weak;
  keep SSH tunnel and TLS boundaries.
- No claim of full resource isolation, hard blocking SSH/DNS cancellation,
  production throughput, complete desktop protocol compatibility, or
  native platform positive graphical E2E.

### Verified automated baseline

Commit `8fb8ee78a5be41f37b90c9334d9a27d77212e55d`:
- [Default Rust CI 47288129961](https://github.com/jason22432150/winkterm/actions/runs/47288129961): 6/6.
- [Native ARM64 Rust CI 47290187390](https://github.com/jason22432150/winkterm/actions/runs/47290187390): 6/6; verified macOS 15.8.2 and ARM64 from job log.
- [Codex CI 47288129867](https://github.com/jason22432150/winkterm/actions/runs/47288129867): 4/4.

These are automated baseline results, not positive remote desktop evidence on every platform. Real-device acceptance remains open. No production activation or Python migration.
