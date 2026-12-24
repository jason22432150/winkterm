## Web sessions and static content security

The supported Rust Web frontend exchanges the existing access key for a
30-minute, process-local session. An HTTPS same-origin browser receives a
host-only HttpOnly, SameSite=Strict, Secure cookie and a nonsecret generation
marker; only loopback HTTP is exempt from Secure for local development and
the embedded desktop. The proxy must preserve Host and configure the exact
public HTTPS origin in WINKTERM_ALLOWED_ORIGINS. Do not expose plain HTTP
to remote clients. Sign-out and replacement login revoke the old session;
expiry, parent-key rotation and restart invalidate it. Existing ticket,
lease and stream authorization verifies the session generation live.
The CLI X-Access-Key contract stays intact. Cross-origin native clients
exchange the key for a short-lived bearer kept only in current page memory.
Old localStorage credentials are discarded, not silently migrated; rotate
previously exposed keys. Legacy Python remote mode is not supported by
this frontend and should not be published.

The production static server hashes inline scripts in its immutable startup
snapshot rather than allowing arbitrary inline scripts, prohibits inline
event handlers and JavaScript eval, limits connecting origins and frames,
and retains inline CSS for React/xterm layouts. Keep the static export tree
trusted and read-only. This is defense in depth and not an XSS sanitizer.

> Origin migration: upstream [Cznorth/winkterm](https://github.com/Cznorth/winkterm) and prior [Rust draft PR #1](https://github.com/jason22432150/winkterm/pull/1) at `9854de1ca042499bcc241cdf29e19742ece16151`. The historical CI and milestone records below refer to the old draft, not acceptance of this Origin branch. Preserve the repository LICENSE and prior MIT notices.

# WinkTerm Rust backend — experimental Alpha

> **Not a drop-in replacement for the Python backend.** The original
> deployment and master branch remain untouched. This implementation must
> not be exposed directly to the public Internet or merged until it reaches
> feature parity and passes a security review.

Branch: `rewrite/rust-backend-modernization`
Draft PR: https://github.com/jason22432150/winkterm/pull/1

## What works

- Rust Axum HTTP service and local PTY, with xterm-compatible raw text WebSocket.
- Explicit WebSocket Origin and browser CORS allowlists.
- Mandatory access key, 30-second **single-use session-scoped** WebSocket tickets.
- Bounded terminal session counts, output replay, input queues and SSH worker loops.
- SQLite WAL metadata, AI model routing *settings* and basic audit events.
- SSH host-key probe and independent-fingerprint confirmation; unknown and
  changed host keys are rejected before any SSH credentials are sent.
- Native ssh2 password, in-memory PEM private key, and key-file authentication, PTY and SFTP library primitives.
- Rust SSH HTTP session creation with password or transient in-memory PEM private key, and reconnectable WebSocket PTY transport.
- An optional React Alpha SSH form that probes/pins keys, logs in with passwords or transient PEM keys, opens a terminal and browses SFTP home folders.
- GitHub Actions Rust/React/Docker jobs and a real loopback OpenSSH fixture
  covering host-key trust, password auth, remote Shell, resize and SFTP.

- Owner-bound SSH/SFTP, optional RBAC and API token rotation/revocation.
- Encrypted SSH credential vault, optional native key sources and offline
  backup/restore tools.
- Bounded upload/download and resumable 32 MiB SFTP transfers, including
  persisted checkpoints and terminal-intent crash recovery.
- Real Linux OpenSSH/browser E2E and native credential-source CI for
  Linux, macOS and Windows.

## Experimental Rust VNC

The Linux real OpenSSH/Chromium/x11vnc graphical test and negotiated
synthetic resize test have passed. The feature remains opt-in; use the
[isolated VNC deployment and acceptance guide](../docs/vnc-rust-deployment.md).
Native VNC admission coverage is separate from positive native graphical
acceptance. Do not treat this as a release or Python migration.

## Remaining personal-use features

- Complete AI Chat/Craft/Ask inference, per-task providers, Reviewer/Codex
  integration, user-approved terminal tool execution and VNC parity.
- Native/Android packaging, real-device PTY validation and migration from
  the existing Python deployment.
- Practical frontend credential/transport checks and review of known
  runtime dependency vulnerabilities.

The experimental backend is for a trusted personal environment: use
loopback by default, or authenticated HTTPS/WSS over a trusted private
network. Existing optional security features remain available, but no
enterprise identity provider, compliance reporting, SBOM service or
centralized audit service is required. See the roadmap's personal-use
scope for the remaining work. Historical milestone notes below describe
the state at the time of each change; later sections supersede them.

## Development

**Why these steps?** They start the *isolated* Rust service, use a random
authentication key, and point the experimental React UI to it. They do **not**
flash firmware, overwrite the Python backend or modify existing user data.

1. Generate a random key in the local shell and export it to the Rust process:
   `export WINKTERM_WEB_ACCESS_KEY="$(openssl rand -hex 32)"`.
   This key is used to authorize protected APIs; do not put it in Git.
2. Inside `backend-rust/`, run:
   `WINKTERM_BIND=127.0.0.1:8001 cargo run --locked`.
   This compiles the Rust app and binds it only to localhost, on an independent
   port from the original Python backend.
3. For the React frontend, set these variables **before starting the
   development server or creating a static production build**:

   ```dotenv
   NEXT_PUBLIC_API_URL=http://127.0.0.1:8001
   NEXT_PUBLIC_WS_URL=ws://127.0.0.1:8001/ws/terminal
   NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH=1
   ```

   The last variable replaces the SSH sidebar *only in this test build*.
   Existing Python deployments continue using the original SSH panel.
4. Run `cargo test --locked --all-targets` from `backend-rust/` to verify local unit
   and HTTP API tests. The OpenSSH E2E test runs automatically inside CI using
   its own disposable SSH host/user.

> SSH passwords entered in the Alpha form are used for connection setup and
> are not written to the Rust SQLite database. They still transit the browser
> and API, so HTTPS/WSS is mandatory away from loopback. The frontend rejects
> plain HTTP to remote addresses, but a trusted TLS reverse proxy is still
> needed for real network access.

## SSH connection flow

1. `POST /api/ssh/host-key/probe` with `{"host":"server.example","port":22}`.
   Observe the server's SHA-256 fingerprint. **Do not trust this result
   alone:** verify against a trusted server console or its administrator.
2. `POST /api/ssh/host-key/trust` with the host, port and
   `"expected_fingerprint_sha256":"SHA256:..."`. The server re-checks the
   fingerprint, and can only insert a new pin; changed keys fail closed.
3. `POST /api/ssh/sessions` with an HTTP `X-Access-Key` header and JSON:
   ```json
   {
     "session_id": "ssh-test1",
     "host": "server.example",
     "port": 22,
     "username": "alice",
     "auth_type": "password",
     "auth_type": "password",
     "password": "YOUR_PASSWORD_NOT_SAVED",
     "cols": 80,
     "rows": 24
   }
   ```
   This authenticates and starts the SSH PTY in its own worker.
   Alternatively use "auth_type": "key" with a PEM "private_key" string
   and optional "passphrase"; never supply both a password and a private key.
   The API rejects arbitrary server-side "private_key_path" requests.
   The Alpha UI reads a chosen PEM file in browser memory for this request.
   JavaScript cannot guarantee immediate secret zeroization, so avoid using
   valuable long-term private keys with untrusted browsers or extensions.
4. `POST /api/auth/ws-ticket` with `X-Access-Key` and:
   ```json
   {
     "session_id": "ssh-test1",
     "terminal_type": "ssh",
     "connection_id": "conn-test1"
   }
   ```
   The token expires in 30 seconds, works once and is bound to these IDs.
5. Connect to
   `/ws/terminal/ssh-test1?type=ssh&connection_id=conn-test1&ticket=<ticket>`.
   Text is PTY input/output, and `ESC[8;rows;colst` resizes the terminal.
   A disconnected browser can reattach using a **new** ticket.
6. `DELETE /api/sessions/ssh-test1` closes the SSH worker. Avoid retaining
   sensitive terminal content in browser logs or screenshots.

All protected HTTP calls require `X-Access-Key`. The Rust server **never**
accepts long-lived WebSocket query-string access keys. The legacy Python
server still does and must not be confused with the experimental Rust backend.

## Runtime configuration

- `WINKTERM_BIND`: `127.0.0.1:8000` by default.
- `WINKTERM_WEB_ACCESS_KEY`: mandatory, at least 16 characters.
- `WINKTERM_ALLOWED_ORIGINS`: comma-separated list of exact browser Origins.
- `WINKTERM_DB_PATH`: `winkterm-rust.sqlite3` by default.
- `docker-compose.rust.yml`: isolated non-root container on
  `127.0.0.1:8001`, requiring an externally provided access key.

## Security constraints

- Unrecognized, altered or spoofed SSH host keys cannot be used.
- The backend does not automatically overwrite trust pins.
- At most 8 SSH sessions and 16 local PTYs; SSH input and replay are bounded.
- No automatic AI tool execution, no implicit trust for localhost, and no
  automatic migration of existing Python credentials or configuration.
- A separate SQLite database is used; keep your original data untouched.

CI now tests in-memory RSA private-key authentication against its disposable loopback OpenSSH server, in addition to password auth and SFTP. No private keys are committed.

## Read-only SFTP directory listing (Alpha)

`POST /api/ssh/sftp/list` requires `X-Access-Key`, a pinned SSH host key, and credentials supplied with the request. Use `host`, `port`, `username`, `auth_type`, either `password` or a PEM `private_key` with optional `passphrase`, and `path` (default `.`). For example:

```json
{"host":"server.example","port":22,"username":"alice","auth_type":"password","password":"TEMPORARY_SECRET","path":"Documents"}
```

Only home-relative directory paths are accepted. Absolute paths, `..`, control characters, symlinks and reserved staging names are refused. Responses contain up to **200 directory entries**, plus a `truncated` flag. Separate authenticated transfer APIs described below support upload/download; directory listing itself is read-only.

Both passwords and PEM private keys are transient and are not stored in SQLite. A browser cannot guarantee immediate zeroization of secrets held in JavaScript memory, so avoid sensitive long-term keys until a native credential vault is available. OpenSSH CI uses disposable test credentials to validate private-key authentication, directory browsing and symlink escapes.

## SFTP download / exclusive upload (experimental)

`POST /api/ssh/sftp/download` accepts the same credentials and `path` fields as the read-only list route; it returns `{ "file": { "relative_path", "size", "sha256", "data_base64" } }`. Files are capped at **1 MiB**, including when the SSH server lies about their length. The Alpha browser validates the returned SHA-256 before offering a download.

`POST /api/ssh/sftp/upload` accepts the same fields plus `data_base64` and the lowercase hex `sha256` digest of the raw file. The server validates content and checksum **before SSH access**, allows only a path within the authenticated account's canonical home, and uses SFTP `EXCLUSIVE` creation with `0600` mode. Existing files are never intentionally truncated or overwritten. Example:

```json
{"host":"server.example","port":22,"username":"alice","auth_type":"password","password":"TEMP_PASSWORD","path":"notes.txt","data_base64":"aGVsbG8=","sha256":"2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"}
```

An interrupted direct upload can leave a **partial file**; the backend does not automatically unlink it because the path might have been replaced. Inspect before deleting. The separate chunked API supports resumable transfers with owner checks, durable checkpoints and bounded size, but SFTP cannot guarantee atomic cross-system transactions or eliminate host-side path races. HTTPS/WSS is required outside loopback. The `DefaultBodyLimit` is 2 MiB per HTTP request.

## Experimental 32 MiB chunked SFTP transport

The existing small-file upload/download endpoints remain available with
their 1 MiB limit. The opt-in Rust Alpha UI also supports chunked transfers
with a **32 MiB** file cap, **256 KiB** chunks, a maximum of **four active
uploads**, and a **30-minute** transfer lifetime.

Each mutating HTTP request needs `X-Access-Key` **and** transient SSH
credentials. The registry stores only host/port, SSH username, target file
path, upload UUID, expected size, final SHA-256 and acknowledged offset.
It does not store SSH passwords, private keys or passphrases.

### Chunked upload API

- `POST /api/ssh/sftp/chunk/start`: supply host/port, username, auth type,
  password **or** PEM private key, target `path`, `total_bytes` and the
  full-file lowercase hex `sha256`. Response:
  `{"upload":{"upload_id":"...","offset":0,"chunk_bytes":262144,...}}`.
  The server creates a random `.winkterm-upload-<UUID>.part` file with
  exclusive creation in the destination directory, not the final path.
- `POST /api/ssh/sftp/chunk/write`: supply connection identity and credentials,
  `upload_id`, the last acknowledged `offset`, `data_base64` and the
  chunk `sha256`. Chunk hashes are validated before opening SSH.
  Identical replay of an already accepted complete chunk is idempotent.
- `POST /api/ssh/sftp/chunk/status`: supply host/port, username and
  `upload_id`; returns last confirmed offset from in-memory state.
- `POST /api/ssh/sftp/chunk/finish`: supply connection identity, credentials
  and `upload_id`. The server rereads the staged file, verifies whole-file
  SHA-256 and promotes it with an explicit `RenameFlags::empty()`.
  **Do not pass None to libssh2 rename**: its default includes OVERWRITE.
- `POST /api/ssh/sftp/chunk/abort`: supply the same identity and credentials.
  Deletes the staging file after revalidating SSH host trust. Works on an
  expired but still registered upload so that temporary files can be cleaned.

**Durable resume scope (Alpha):** new uploads store **metadata only**
(upload UUID, SSH target, username, destination, size, SHA-256, offset and
creation time) in the isolated SQLite `sftp_upload_checkpoints` table. Rust
reconstructs the registry on startup using those records. With the same
SQLite database, remote staging file and original source bytes, a user can
resume even after a process restart. The Docker Compose example persists
SQLite in the named `rust-data` volume. Without that volume, container
recreation may discard the records.

The frontend offers `POST /api/ssh/sftp/chunk/list` and a "search unfinished
uploads" control. It requires a *fresh SSH authentication* to list the
requested remote account's checkpoints. The UI will only reattach a file
whose relative destination path, total size **and whole-file SHA-256**
match exactly. No credentials are saved. It also offers explicit,
SSH-authenticated cleanup for registered remote staging files, even when
the upload has expired or that stage was already removed.

**Crash reconciliation:** if an entire chunk reached the remote staging file
but SQLite did not acknowledge it, resending the **exact same chunk**
verifies the remote bytes before the offset can advance. Partial or
conflicting remote writes fail closed and must be cleaned or investigated.

**Remaining caveat:** a crash between creating the remote temporary file and
recording its SQLite checkpoint can still leave an **unregistered orphan**
`.winkterm-upload-*.part`. The backend will not blindly delete unknown
remote files. Administrators may need to examine them via a trusted SSH
session. Resume records expire after 30 minutes, but registered expired
stages remain available for explicit authenticated cleanup; automatic
garbage collection is not yet enabled. Database access rights must be
protected because file paths and SSH usernames are metadata. No password,
private key or passphrase is ever stored there.

Rename atomicity/no-overwrite behavior still depends on the SFTP server
and does **not** provide a universal atomic transaction guarantee.

### Chunked download API

`POST /api/ssh/sftp/download/range` takes the normal SFTP connection
parameters, a home-relative `path`, `offset` and optional
`expected_total` / `expected_modified` from a prior response.
It returns `{"range":{"offset","length","total_bytes","modified",
"data_base64","sha256","relative_path"}}`. Each reply contains at most
256 KiB and requires a regular file under the authenticated remote home
whose total size is no more than 32 MiB. The React Alpha UI checks each
chunk SHA-256 and metadata before saving the reconstructed file.

Remote file timestamps may have limited precision: per-chunk hashes and
size/mtime checks do **not** guarantee a consistent snapshot if another
process rewrites the file during transfer. A snapshot-consistent full-file
digest protocol remains future work.

### Remaining production blockers

- Automatic garbage collection of unregistered orphan staging files,
  global per-user quotas and identity-bound session ACLs.
- Server-independent atomic no-clobber promotion and race-resistant remote
  filesystem checks.
- Hardened desktop/OS credential store instead of browser-managed PEM
  private keys (JavaScript cannot guarantee immediate secret zeroization).
- Large-file streaming beyond 32 MiB, load tests, browser E2E,
  Windows/macOS/Android acceptance tests, and signed releases.


### Checkpoint recovery tests

GitHub Actions runs an OpenSSH integration scenario that starts a staged
upload, writes the first 256 KiB chunk, destroys the old Rust
`UploadRegistry` and SQLite handle, constructs new instances from the same
database, and then resumes and completes the original upload. It verifies
that checkpoint rows are removed on successful finalization and that the
full remotely stored file matches the original bytes. Additional cases
cover SSH account filtering and missing-stage cleanup.

The SQLite journal and the remote SFTP file are separate systems and
cannot participate in a single atomic transaction. This Alpha uses
full-chunk byte comparison to reconcile the most common interrupted write;
it does not silently infer validity from a staging file's length alone.


## SSH Session capability boundary (Alpha)

The REST `/api/sessions` list no longer discloses the SSH `connection_id`.
The `/api/auth/ws-ticket` endpoint checks that the SSH session and
connection ID are an active matching pair before issuing a single-use ticket.
The client retains this capability within its active tab state.

Remote `DELETE /api/sessions/{id}` requires both `X-Access-Key` and the
matching `X-SSH-Connection-ID` HTTP header. Local PTY close semantics are
unchanged. The experimental React tab-close code supplies the capability in
an HTTP header, not in a URL.

SSH connection reservations are tied to their IDs: stale completions or
cancellations cannot replace a newer reservation using the same session ID.

SFTP upload progress (`/api/ssh/sftp/chunk/status`) now requires fresh,
host-key-verified SSH authentication before revealing remote upload metadata,
not just the shared web access key.

**This is capability-based hardening, not true multi-user RBAC.**
`WINKTERM_WEB_ACCESS_KEY` is still one global principal. Per-user accounts,
scoped authentication, owner authorization and logout revocation remain
required for secure multi-user deployment.


### Server-minted SSH attachment capability

On a successful `POST /api/ssh/sessions`, Rust generates a random
`conn-<32 lowercase hexadecimal characters>` connection ID using a new
UUID v4 and returns it with the public session ID in the JSON response.
Client-supplied `connection_id` is ignored (Alpha API migration).
The React Alpha panel uses **only the returned value** for its terminal tab.

This prevents an HTTP client from accidentally choosing a predictable
attachment/deletion capability. Do not log or place this ID in shared
session discovery responses. It remains sensitive even though it is
not a password or SSH private key.


## Optional multi-user authentication and owner-bound SFTP — RBAC Alpha

The existing Python implementation and default Rust configuration are
unchanged: when `WINKTERM_RBAC_USERS_JSON` is **absent**, the Rust backend
accepts the original `WINKTERM_WEB_ACCESS_KEY` as the single
`legacy-admin`. This compatibility mode **does not isolate users**.

To opt in to isolated API identities, configure an array of 1–32 users
via the *server process environment* `WINKTERM_RBAC_USERS_JSON`:

```json
[
  {"id":"administrator","role":"admin","token":"<individually_generated_random_token>"},
  {"id":"developer1","role":"operator","token":"<another_random_token>"},
  {"id":"auditor1","role":"viewer","token":"<third_random_token>"}
]
```

Replace **every** placeholder with its own unpredictable secret consisting
of at least 32 and at most 256 non-whitespace ASCII characters.
For example, run `openssl rand -hex 32` locally *once for each user*:
it prints 64 hexadecimal characters derived from 32 random bytes. Do
not copy the printed tokens into Git, issue trackers, chat messages or
frontend build variables. Keep the JSON in a restricted deployment secret
store, **not in committed configuration files**. The Rust process
hashes each user token with SHA-256 and keeps only the digests in its
configuration; secrets still exist in the process environment and
the user's browser storage and this is **not** a credential vault.

The experimental `docker-compose.rust.yml` passes this variable through
from the host environment only when set. When RBAC is enabled, the old
`WINKTERM_WEB_ACCESS_KEY` is **rejected for authentication**, even if still
configured. A RBAC admin token must be used instead; at least one admin
is required. Account IDs and API tokens must be unique and invalid
configuration fails on startup. Remove the RBAC variable entirely to
return to single-key compatibility mode, not to create a new user.

### Role policy (this incremental milestone)

| Route or operation | admin | operator | viewer |
| --- | --- | --- | --- |
| View AI route configuration / authentication status | yes | yes | yes |
| Discover SSH host fingerprints | yes | yes | no |
| Start / list / attach / close SSH PTYs | all | **only owned SSH sessions** | no |
| Pin SSH host keys / update AI route settings | yes | no | no |
| Local PTY access | yes | no | no |
| SFTP file/list operations | yes | with SSH credentials | no |
| SFTP resumable upload checkpoints | all | **owned uploads only** | no |

SSH session IDs and attachment capabilities are separate. A session is
owned by the token identity that created it. Operators cannot enumerate,
attach to or close other identities' sessions. The server generates a
random connection capability; WebSocket ticket issuance validates both
that capability and the owner. Existing SSH sessions are **in-memory**
and are not restored after a Rust process restart.

### Owned SFTP checkpoints and database migration

The SQLite `sftp_upload_checkpoints` table now contains `owner_id`, which
always comes from the **authenticated WinkTerm API token identity**, never
from a browser-provided JSON field. The owner survives Rust restarts.
Operators may start, list, query, write, finish and abort **only their own
upload checkpoints**. Admins can list and recover all checkpoints on a
remote SSH account, but must still authenticate that SSH account and
validate its pinned host key. Viewers cannot use SFTP.

Existing SQLite databases are migrated in place: records from before this
change receive the reserved owner ID `legacy-admin`. In RBAC mode,
ordinary users cannot claim or access these legacy rows; a current admin
can clean up or finish them with legitimate remote SSH authentication.
The upgrade is idempotent and retains existing upload IDs, sizes, hashes
and resume offsets. Make a backup of the experimental Rust SQLite database
before any real deployment migration.

**Critical isolation boundary:** one remote SSH account is one remote
filesystem security identity. If two WinkTerm users provide credentials
for the **same SSH account**, both may read or alter that SSH account's
*ordinary files* as allowed by that server. Web-level upload checkpoint
ownership does **not** isolate their remote directories or prevent
someone with remote shell access from changing staging files. Use
different remote SSH users, remote filesystem ACLs and independent
home directories for meaningful file isolation.

A transfer involves both a WinkTerm API identity and fresh, independently
authenticated SSH credentials. No SSH password, PEM private key,
passphrase or per-user API token is stored in upload checkpoints.
`owner_id` is metadata, not secret material.

This feature does not yet include true per-user transfer quotas,
transactional cross-system staging and SQLite updates, or guaranteed
atomic no-overwrite rename on arbitrary SFTP implementations.

### Security and limitations

- The account API keys remain bearer credentials. Basic rotation and
  revocation endpoints now exist; user enrollment, MFA, automatic
  expiration, per-user API throttling and an admin UI remain absent.
- Rotation/revocation changes take effect immediately for subsequent
  HTTP requests and WebSocket upgrades. Owned SSH connection reservations
  are removed and active SSH terminal actors are signaled to stop.
  Pending one-use WebSocket tickets are purged. Already attached
  WebSockets detect revocation (or the actor shutdown) promptly, with
  periodic token rechecks every second. SFTP calls now cooperatively
  revalidate the original token between bounded I/O operations; a
  single blocking SSH call or a close-in-time remote commit may still
  finish. Remote SSH processes can outlive a local stop request.
- Shared local PTYs are still admin-only; they cannot yet be safely
  exposed to multiple operators.
- The original `WINKTERM_WEB_ACCESS_KEY` must be kept secure in
  legacy mode, and is never a multi-user authorization mechanism.
- Reverse-proxy TLS, protected server environment variables, browser
  token storage and an external deployment review remain necessary.


## M1.8 — API token rotation and revocation (Alpha)

Management requires RBAC mode enabled with `WINKTERM_RBAC_USERS_JSON`
and an **active admin token** in the `X-Access-Key` header. No sensitive
token value is accepted in URL query strings. Legacy single-key mode
deliberately **does not** expose this management API.

- `GET /api/admin/accounts` returns the configured user IDs, roles,
  `rotated` and `revoked` flags. It **never** returns any token or token hash.
- `POST /api/admin/accounts/{user_id}/rotate` generates a fresh 64-character
  hexadecimal token (two independently OS-random UUID v4 values), stores
  only its SHA-256 digest and returns the new plaintext **once**, with
  `Cache-Control: no-store`. The old token is immediately invalid. A
  previously revoked account is re-enabled by rotation.
- `POST /api/admin/accounts/{user_id}/revoke` disables the account's token,
  including a previously rotated token, without restarting Rust. Repeated
  revocation of the same non-admin user is safe. Revoking the last active
  admin is refused.

The changes persist in the **experimental Rust SQLite database**
`api_token_overrides`; the database contains digests and flags, not
plaintext API tokens. A restart preserves token status. Server-provisioned
users and roles still come from `WINKTERM_RBAC_USERS_JSON`. Rotating a
token overrides the original startup key even if the old environment
variable remains set. A backup of this database protects both SFTP
checkpoints and token override status; losing the DB while reusing the
original environment keys can **reactivate old startup credentials**.

**Operational sequence:** an admin calls the rotate endpoint over HTTPS,
copies the returned token into the intended user's secure credential
manager, and updates that user's browser/client access key. Do not call
rotate on your only active admin unless you can capture and store the
one-time replacement token. A revoked user can be restored by an
authorized admin rotating that user's key again.

**WebSocket invalidation:** new tickets are bound to the SHA-256 digest of
the API key used at issuance. At upgrade, the exact digest and account
must still be current. Existing WebSockets revalidate their credential
against SQLite once per second (and before replaying output) and close
when revoked or rotated. This does **not** automatically kill the remote
SSH process, clear the browser's saved token, cancel a long-running
in-flight SFTP request, revoke independently held SSH passwords, or
provide atomic global-session logout. Do not treat this Alpha as a
fully reviewed enterprise identity provider.

A security review should still address HTTPS reverse proxies,
host-level access to environment variables and SQLite, true
user enrollment, refresh-token handling, revocation propagation to
long-lived jobs, rate limiting and malicious administrator actions.


## M1.9 — Owner resource reclamation and fair-use caps (Alpha)

Each WinkTerm account may hold at most **three** SSH remote-terminal
reservations (connecting and ready combined) and **two** resumable SFTP
staged-upload records at a time. Existing global caps remain eight SSH
sessions and four staged uploads. Stale upload records restored from
SQLite count toward the quota until completed or explicitly cleaned up.
A user cannot bypass the quota by trying a different remote SSH login.
The SFTP registry keeps owner metadata alongside the per-upload lock so
quota enforcement does not need to acquire locks in the opposite order.

Successful admin token `rotate` or `revoke` requests now perform three
actions after the SQLite token-state commit: (1) remove that user's
connecting SSH reservations and active terminal entries; (2) request
all associated SSH actor threads stop, closing their sockets when the
actors process the request; (3) purge that user's unconsumed
WebSocket tickets. An SSH handshake started with the old key is checked
again *before* it can become a ready session; if its token has
changed, the connection is stopped instead. No other user's SSH
sessions or pending tickets are removed.

The management response includes `ssh_sessions_closed`,
`pending_tickets_purged` and `cleanup_complete`. Here
`cleanup_complete` means *the in-process registry and ticket cleanup
calls succeeded*, **not** that the remote operating system killed
every child process. Remote SSH shells may continue briefly or
retain detached child processes depending on the SSH server.
SSH credentials already sent to the remote machine are a separate
identity and are not revoked by disabling a WinkTerm API token.

**SFTP cancellation is cooperative rather than instantaneous.** An
in-progress SFTP call rechecks its original API token at network
boundaries and between 16 KiB transfers. A blocking libssh2 call
cannot be interrupted safely by revocation, and a rename already
initiated at the server may still commit. A partially written stage
can differ from the last acknowledged SQLite offset; never adopt it
without validating an exact retry. A current administrator may use
fresh SSH credentials to abort and clean the stage.

No changes are made to the legacy Python backend or to the global
`WINKTERM_WEB_ACCESS_KEY` single-user compatibility mode.


## M1.10 — Cooperative SFTP cancellation on RBAC token changes

All experimental Rust SFTP API entry points now bind the original
WinkTerm token digest, creator identity and required Operator role to
a per-request `ApiLease`. The lease never contains plaintext API tokens,
SSH passwords or PEM private keys. Before and during blocking SSH/SFTP
work, each operation checks the current SQLite token override state and
fails closed if the original key has rotated or been revoked. A new
token cannot authorize work initiated with a superseded one.

The guard covers directory enumeration (each entry), single-file and
ranged downloads (16 KiB reads), single-file uploads (16 KiB writes),
staging-file creation, each resumable chunk write, final remote digest
verification (32 KiB reads), staged-file promotion and authenticated
cleanup. All HTTP entry points additionally check the original token
after the blocking work completes, preventing stale-key responses.

On a canceled single-file upload, the new exclusively created partial
destination is removed best effort. On initial staging creation,
cancellation before recording the checkpoint prompts best-effort
staging-file removal. For an existing resumable stage, however, a
canceled partial write is deliberately **not** automatically deleted,
because the registered checkpoint must remain available for verified
reconciliation or authorized administrative cleanup.

The CI fixture exercises a simulated revocation after 16 KiB of a
32 KiB SFTP chunk write, showing that the persisted offset is not
acknowledged and a current administrator can remove the partial stage.
Additional live OpenSSH tests cover old-key denial, new-key resume
after rotation, and administrator cleanup after user revocation.

**Limitations:** This is cooperative cancellation. An individual
blocking libssh2 call is not forcibly interrupted and authorization
revocation cannot be atomically synchronized with a remote `rename`.
Some remote operations may therefore race revocation. A partially
written staging file may diverge from its SQLite offset; a future
retry must verify exact remote contents or fail closed. Remote SSH
credentials, remote shell processes and filesystem ACLs are independent
from WinkTerm API tokens. This Alpha is not a guarantee of hard
cancellation or transactional SFTP commit.


## M1.11 — Encrypted SSH credential vault (opt-in Alpha)

The Rust backend now supports optional **AES-256-GCM encryption at rest**
for saved SSH passwords and PEM private keys. This is a server-side
encrypted SQLite vault, **not** native macOS Keychain, Linux Secret
Service, or a reviewed external KMS integration.

### Activation and key management

The feature is disabled by default. It requires multi-user RBAC
(`WINKTERM_RBAC_USERS_JSON`) and `WINKTERM_VAULT_KEY_FILE` pointing
to a restricted, regular, non-symlink file containing **exactly 32
cryptographically random raw bytes**. Configure the file path in the
Rust server environment; never supply the master key itself as an
API argument or plaintext environment-variable value.

To create a development-only vault key on Linux/macOS:

```bash
umask 077
openssl rand -out winkterm-vault.key 32
chmod 600 winkterm-vault.key
```

- `umask 077` prevents new files being accessible to other local users.
- `openssl rand -out ... 32` writes 32 cryptographically random binary
  bytes, the required 256-bit encryption key (not hex or a passphrase).
- `chmod 600` restricts access to the file owner. For a container,
  mount the key **read-only** and give the process owner read access.
  Group/other permissions, symlinks and invalid lengths fail startup.

For Docker, use a **local uncommitted Compose override** to mount the
key read-only and set `WINKTERM_VAULT_KEY_FILE` to its path inside the
container. The default Compose config deliberately does not enable
the vault. Do not put host key-file paths or secret bytes in Git.

**Back up the key separately and securely from SQLite.** Losing it
makes the saved SSH credentials unrecoverable. Replacing the key file
without re-encrypting records makes them undecryptable; automated
master-key rotation is not yet implemented. If an attacker obtains
both the database and unlocked key, they can decrypt stored secrets.
Use HTTPS/WSS for network clients.

### Saved credential API

Endpoints require an active WinkTerm admin or operator API token in
`X-Access-Key`. Viewers and deployments without an enabled vault are
denied. Each identity may save up to **12 credentials**. Admins do not
have implicit permission to decrypt another user's vault entries.

| Endpoint | Action |
| --- | --- |
| `POST /api/ssh/credentials` | Encrypt a password or PEM key; return ID and metadata only |
| `GET /api/ssh/credentials` | List only your own non-secret saved credential metadata |
| `DELETE /api/ssh/credentials/{id}` | Delete only your own saved record |
| `POST /api/ssh/sessions` | Connect using `credential_id` instead of inline secrets |

To save a password, POST JSON:

```json
{
  "label": "Lab Server",
  "host": "example.org",
  "port": 22,
  "username": "operator",
  "auth_type": "password",
  "password": "<the-SSH-password>"
}
```

For a PEM private key, use `"auth_type":"key"` with
`"private_key":"-----BEGIN ... PRIVATE KEY-----"` and optional
`"passphrase"` instead of `"password"`. The response never contains
password, private key or passphrase; avoid putting them in command-line
history, logs or plaintext client-side storage.

Use a saved credential by sending this SSH session request:

```json
{
  "session_id": "ssh-example-1",
  "host": "example.org",
  "port": 22,
  "username": "operator",
  "credential_id": "<returned-credential-uuid>"
}
```

Do not combine `credential_id` with `password`, `private_key`,
`passphrase` or `auth_type`. Only the owner can decrypt and use a
saved credential, and the original canonical SSH host, port and
username must match. Decryption happens inside the Rust server and
secret values are never sent back to the browser. SSH host-key
pinning is still mandatory **before remote authentication**. Inline
credentials continue to work unchanged.

Each record uses a fresh AES-GCM nonce and authenticates its UUID,
owner ID, label, host, port, username and authentication type as AAD.
Changes to any of these fields or ciphertext invalidate decryption.
Tests cover tampering, wrong keys, persistence across restart, owner
separation and real OpenSSH authentication with a saved credential.

### Limitations

- Saved credential IDs are supported across all Rust SFTP endpoints.
  The opt-in React Alpha panel now supports saved credential management.
- Native macOS Keychain / Linux Secret Service, hardware-bound master
  keys, key rotation, secure export/recovery and full browser E2E
  remain future development.
- Deletion removes the live SQLite row, but cannot guarantee secure
  erasure from backups, WAL pages, snapshots or SSD copies.
- Saving a secret does not prove that the remote credentials are valid
  or bypass host-key trust checks.


## M1.12 — Saved SSH credentials across all SFTP endpoints

Each Rust SFTP API accepts an optional `credential_id` instead of
inline `password`, `private_key`, `passphrase` and `auth_type`.
This works with `POST /api/ssh/sftp/list`, `download`, `download/range`,
`upload` and the six `/chunk/*` operations (start, write, status, list,
finish and abort). The existing transient-password/private-key request
formats still work unchanged.

Provide the **same host, port and SSH username** originally associated
with the saved credential. For example, after saving an SSH credential
for `example.org:22` and SSH user `operator`:

```json
{
  "host": "example.org",
  "port": 22,
  "username": "operator",
  "credential_id": "<your-credential-uuid>",
  "path": "."
}
```

Send this JSON to `POST /api/ssh/sftp/list` using the active WinkTerm
`X-Access-Key` over HTTPS. For SFTP uploads, downloads and chunk
operations, retain the normal operation-specific fields (path,
checksums, data, upload ID, offsets) while replacing only the
transient SSH authentication fields with `credential_id`.

**Ownership and validation:** a saved credential can be used only
by the currently authenticated WinkTerm account, including for
administrators. A valid but foreign UUID, an unknown UUID or a
mismatching SSH host/port/username returns HTTP 404, without
disclosing whether another account owns it. If the encrypted vault
is disabled, saved-credential requests are rejected. A request mixing
`credential_id` with any inline authentication field is rejected
even when the values would otherwise appear compatible.

The existing SSH host-key pin and trust checks remain mandatory.
The Rust backend decrypts the saved credential only while handling
the request, never returns it over HTTP, and retains the
revocation-aware `ApiLease` checks for long-running SFTP work.

The CI suite tests cross-user access and conflicting authentication
fields on all ten SFTP routes. A disposable OpenSSH server validates
real credential-ID use for directory listing, one-shot file upload,
full and ranged download, resumable upload start/status/list/write/
finish, and explicit staging-file abort.

**Lifecycle limit:** deleting a saved credential prevents *new*
requests using its UUID. It does **not** retroactively cancel an SSH
session or SFTP request that has already decrypted a copy of the
secret. API token revocation/rotation provides separate request
cancellation checks. Saved credentials are bound to the individual
WinkTerm user but are still the actual remote SSH account's
authentication material; avoid sharing remote accounts when file
isolation is required.


## M1.13 — React Alpha credential manager

Open the experimental Rust SSH panel and choose **Refresh my credentials**
(the UI labels are currently Traditional Chinese). An enabled vault and
admin/operator token are required. A disabled vault does not disable the
legacy transient SSH authentication workflow.

1. To create a credential, probe the host and independently verify its
   fingerprint, enter the SSH username and password or PEM key, refresh
   the vault list, then provide a label and explicitly save the credential.
2. Select a stored entry to fill its host, port and username. Probe the
   host key again before use; the saved ID does not bypass host-key pins.
3. Verify the credential by listing an SFTP directory or opening a shell.
   Saving alone does not prove remote authentication works.
4. Delete an entry only after confirming the prompt. Existing sessions
   are not stopped by deletion; new requests cannot use the deleted ID.

The request builder refuses unknown/mismatched saved IDs and emits only
`credential_id` for saved authentication, never inline secrets. The panel
clears inline fields after save/session attempts, but browser memory
zeroization is not guaranteed. Credential metadata and SSH secrets are
not written to local storage by this panel. Remote API requests require
HTTPS; HTTP is restricted to loopback development, and the configured API
base must match the actual Axios base. The existing browser access-key
storage policy is unchanged. This is still Alpha; browser E2E and security
review remain required.

The Rust CI workflow also includes a headless Chrome test against a real
loopback Rust server and disposable OpenSSH fixture, using the existing
Puppeteer lockfile. It exercises password and PEM credential creation,
owner isolation, viewer denial, deletion, re-selection, host trust, SFTP
listing and SSH session creation. Browser-wide secret erasure and full
file-transfer UI parity are outside this test. This browser gate passed in CI run 46179251732 on commit cadd1d9.


## M1.14 — macOS Keychain master-key source (Alpha)

The server can explicitly load its existing 256-bit vault master key from
macOS Keychain instead of a raw key file. This is **server-side** storage:
it applies to the OS that runs Rust, not the browser's OS. File mode and
disabled-by-default behavior are retained. No native item is created,
updated or deleted automatically.

For macOS, provision a generic password item using Keychain Access in a
local, unlocked keychain owned by the server's OS user. The item service
must be `org.winkterm.vault.master-key.v1`, its account must be a unique
instance identifier (1–64 ASCII letters, digits, hyphens or underscores),
and its password must be exactly 64 hexadecimal characters encoding the
32-byte master key. For an existing database, encode the **same** original
key; do not generate a replacement. Keep an independent secure backup.
Configure these non-secret environment variables:

- `WINKTERM_VAULT_KEYCHAIN_ACCOUNT`: item account identifier.
- `WINKTERM_VAULT_KEYCHAIN_PATH`: absolute path of the designated keychain.

Unset `WINKTERM_VAULT_KEY_FILE` when selecting Keychain; simultaneous or
incomplete sources are rejected. RBAC remains required. The process uses
macOS's absolute-path `/usr/bin/security` utility with no shell, and the
secret is not passed in arguments or environment variables. Lookup is
read-only and has a ten-second deadline; missing/locked/unauthorized items
or invalid values stop startup. Keychain access may require OS user approval;
this Alpha integration is not an unattended service or data-protection
Keychain guarantee. The key is held in process memory while the vault runs.

Before enabling either source, startup authenticates every existing vault
record, refusing a wrong key or corrupted data rather than accepting a
mixed-key vault. This is not rotation or recovery. Deploy only one server
process per database. The isolated macOS runner and existing Linux regression suite passed in
CI run 46179951154. Automated safe provisioning remains pending.


### Linux Secret Service master-key source (Alpha)

On Linux, select the existing native master-key item using the non-secret
`WINKTERM_VAULT_SECRET_SERVICE_ACCOUNT` environment variable. Unset both
Keychain settings and `WINKTERM_VAULT_KEY_FILE`. Exactly one complete
source is accepted, and RBAC is still mandatory.

The server requires an existing user D-Bus session (`DBUS_SESSION_BUS_ADDRESS`)
and a Secret Service provider with the item accessible. Install the
system `secret-tool` utility (Debian/Ubuntu: `libsecret-tools`). The item
must use attributes `service=org.winkterm.vault.master-key.v1` and
`account=<unique-instance-id>`, and contain the same 64 hexadecimal
characters encoding the existing 32-byte master key. Use one unique item
per deployment; the lookup utility returns a matching item, not an
enumeration or duplicate check. Do not place key bytes in command-line
arguments or environment variables. Provision the item separately through
the OS secret manager. Lookup uses the absolute `/usr/bin/secret-tool`
path and shares the ten-second deadline and strict decoder with macOS.
Missing tools, missing or locked items, invalid content and unavailable
session buses fail startup; no key-file fallback occurs.

GNOME Keyring is the CI fixture, not a guarantee for every Secret Service
implementation. The runner uses a private temporary HOME and D-Bus
session. Headless servers and containers without an unlocked user secret
service should keep using the restricted key-file mode; automatic unlock,
provisioning, rotation and recovery are not implemented. Linux native-store
and all existing CI gates passed in run 46180396717.


### Windows Credential Manager master-key source (Alpha)

Set `WINKTERM_VAULT_WINDOWS_ACCOUNT` to a unique lowercase deployment
identifier (1–64 ASCII lowercase letters, digits, hyphens or underscores).
Unset all other key-source settings. The generic credential target is
`org.winkterm.vault.master-key.v1/<instance-id>` in the Windows account
running the Rust backend. Its application-defined credential blob must
be the original 32-byte key encoded as 64 hexadecimal characters in
UTF-16LE, optionally ending in one UTF-16 NUL. Provision through a
trusted OS credential manager that writes this exact format; the server
never creates, updates or deletes the item. Do not pass key material to
command-line programs or environment variables.

The server directly calls the OS CredReadW API and frees the returned
buffer with CredFree. No shell, plaintext command arguments or new Rust
dependencies are involved. Missing or inaccessible items and invalid
blobs fail startup; existing ciphertext must authenticate with the key.
Windows uses the calling logon session's credential set. A Windows service
running under another identity must provision its own accessible item;
unattended service deployment and UI provisioning are not yet validated.
Unlike the Unix file mode, Windows file ACL enforcement is not implemented;
use Credential Manager rather than relying on the file-mode Unix permission
checks on Windows. The native API lookup is synchronous, not subject to the
Unix helper-process timeout. Key bytes are held in server process memory;
OS-managed buffers are released but not guaranteed to be zeroized by Windows.
The Windows CI uses disposable unique session-only test credentials, not
personal or deployment credentials. All six CI jobs passed in run 46217764239.

Windows builds enable ssh2's `vendored-openssl` and `openssl-on-win32`
features for the existing in-memory PEM authentication API; the default
Windows libssh2 crypto backend does not provide this API. This adds
Windows-only OpenSSL source build dependencies and requires a working
MSVC toolchain and Perl. It does not write plaintext SSH private keys to
temporary files or disable key authentication. Unix build features are
unchanged. The repository currently ignores Rust Cargo.lock; reproducible
Rust dependency locking remains a separate release-hardening task.
Windows runtime SSH authentication still needs a real Windows/OpenSSH E2E.


## M1.15 — Offline master-key rotation (Alpha)

Do not use this on your only copy of a real vault. Before rotation, stop
all servers (including older binaries), make a consistent SQLite backup
with the old key retained separately, and securely provision an independent
new 32-byte master key. Keep both key sources until recovery and restart
have been verified. The program does not modify or delete either source.
Use the same trusted local database directory and canonical path; do not
hard-link the database, remove the lock sidecar, or use an untrusted shared
filesystem. The server and maintenance CLI now use a cooperative OS file
lock (`.winkterm.lock` suffix, Rust >=1.89). It cannot fence old binaries or
external SQLite tools; those must be stopped separately. The lock is released
by the OS when its handle closes; the empty sidecar remains by design.

Set an explicit `WINKTERM_DB_PATH` for the existing database, and the current
source using the existing WINKTERM_VAULT_* settings. For rotation, set the
corresponding independent replacement source with the `WINKTERM_VAULT_NEW_`
prefix (for example `WINKTERM_VAULT_NEW_KEY_FILE`, or NEW_KEYCHAIN_ACCOUNT
plus NEW_KEYCHAIN_PATH, NEW_SECRET_SERVICE_ACCOUNT, or NEW_WINDOWS_ACCOUNT).
Only one complete old source and one complete new source are accepted.
Neither key is supplied in CLI arguments or raw environment values.

From the directory containing the built Rust executable:

- `winkterm-rust vault-verify` authenticates all existing encrypted rows
  using the configured current key, without running the HTTP server.
- `winkterm-rust vault-rotate --confirm-offline` requires explicit offline
  confirmation. It verifies the old key, rejects an identical replacement,
  re-encrypts every record using fresh nonces and the same metadata, verifies
  the replacement key against all records and commits together with an audit
  entry. SQLite rolls back on pre-commit errors; FULL synchronous mode is
  requested. No key or credential contents are printed.
- After success, change the **normal** key-source configuration to the new
  source and run `vault-verify` again before restarting. If interrupted around
  commit, try verification with the retained old and new sources to determine
  which key authenticates all rows; do not guess, overwrite a key or re-run
  rotation blindly. If neither verifies, preserve the DB and restore a known
  consistent backup with its matching key.

An empty vault cannot prove key identity in the existing schema; verification
and rotation refuse it. Old encrypted pages, WAL and backups may remain;
rotation is not secure erasure, and does not change remote SSH passwords or
keys. Initial rotation unit tests passed on all three OS platforms in CI
run 46218978267. Added process-level tests launch the real server and
maintenance executable, reject concurrent maintenance and a second server,
kill the server, rotate offline and verify both key files remain unchanged.
A separate test-only child process is killed after its first real rotation
update, before commit; the parent checks original ciphertext, audit rollback,
OS lock release and a successful retry. No crash hook is exposed by the
production binary. These tests passed in all six CI jobs (run 46219958050). Process kill
is not a simulated physical power loss or a guarantee against faulty storage.
Automated backup and restore are introduced in M1.16 below.


## M1.16 — Verified offline backup and restore (Alpha)

Stop the server and all external database writers. Set WINKTERM_DB_PATH to
an existing database and configure its matching master-key source. Use an
existing, trusted local destination directory with hard-link support (such
as NTFS, APFS or ext4); the snapshot path must be UTF-8. On Windows, restrict
the destination directory's ACL yourself; Windows ACL validation is not yet
implemented. Unix staging uses 0700 directories and 0600 files.

- `winkterm-rust vault-backup --output /path/to/new-backup.sqlite3` creates
  a verified standalone database snapshot, including committed WAL data.
- `winkterm-rust vault-verify` with WINKTERM_DB_PATH set to the backup
  verifies SQLite integrity, supported schema and every credential envelope.
- `winkterm-rust vault-restore --output /path/to/new-restored.sqlite3 --confirm-offline`
  with WINKTERM_DB_PATH set to the backup restores a verified copy to a NEW
  database. It never replaces the current database or its SQLite sidecars.

The existing database schema version (1) is required. Unsupported versions,
structural damage, wrong keys, empty vaults and existing destination files
or SQLite journals are rejected. The verified snapshot is staged privately,
flushed and published with a no-replace hard link; on Unix the destination
directory is also synced. If publication succeeds but directory sync fails,
verify the existing destination before use. A forced interruption can leave
an orphaned private staging directory; do not remove lock sidecars while a
process is running. No key files or native-store items are copied. Keep the
matching key securely backed up **separately** and never use the backup as
the only copy. After restoration, verify the new path, then explicitly point
the stopped server's configuration at it; retain the previous database.

This is a full SQLite snapshot, not an encrypted archive of the entire DB:
SSH secrets are AES-GCM encrypted, but labels, host pins, API token digests,
audit and other metadata may be visible. SQLite integrity checks and per-row
GCM verification do not authenticate all database contents, detect deletion
of valid rows, or prove backup provenance. Restore only trusted backups.
The backup and restored database may represent an older authorization state;
review account revocations, token overrides, pinned hosts and staged SFTP
checkpoints before bringing a restored database online. Snapshot tests have
been added to cross-platform CI; results are pending.

The backup/restore CLI tests passed on Linux, macOS and Windows in run
46220451284. The unrelated browser gate failed with an execution-context
navigation error during administrator host pinning. Browser CI now builds
and serves the production static export on loopback, avoiding development
HMR and on-demand compilation, with a fresh disposable database and cleanup.
No browser security assertions or live SSH checks were removed. Full CI
confirmation of this change is pending.

Run 46220907501 built the static frontend successfully but timed out at
its activity bar. The existing production API resolver intentionally
prefers same-origin when a baked loopback API uses a different port.
The static browser fixture now sets the supported runtime backend URL
before application initialization and asserts the actual Rust auth-status
URL, authenticated identity and RBAC role on each navigation/reload.
The production resolver and desktop same-origin policy are unchanged.

Full static browser E2E and all six jobs passed in run 46221345573.

### Authenticated encrypted archive (M1.16.2, Alpha)

For off-device backups prefer the new encrypted archive over a raw SQLite
snapshot. Provision a dedicated random 32-byte backup key independently of
all SSH vault and rotation keys, using WINKTERM_VAULT_BACKUP_KEY_FILE or
WINKTERM_VAULT_BACKUP_KEYCHAIN_ACCOUNT plus KEYCHAIN_PATH with the same
BACKUP_ prefix, BACKUP_SECRET_SERVICE_ACCOUNT or BACKUP_WINDOWS_ACCOUNT.
The usual WINKTERM_VAULT_* source must still load the master key matching
that snapshot. The archive key must differ from the current master key.
Never reuse it as a future rotation key. Keep both keys securely backed up
separately from the archive; no key is included or automatically changed.

With the server and external database writers stopped:

- `winkterm-rust vault-backup-encrypted --output /path/to/new.wkb`: set
  WINKTERM_DB_PATH to the live SQLite path; create a verified encrypted archive.
- `winkterm-rust vault-verify-encrypted`: set WINKTERM_DB_PATH to the archive;
  authenticate the entire archive, then verify SQLite and every SSH envelope.
- `winkterm-rust vault-restore-encrypted --output /path/to/new.sqlite3 --confirm-offline`:
  set WINKTERM_DB_PATH to the archive and restore only to a new database.

Format v1: ASCII WINKBK01 (8 bytes), unsigned big-endian SQLite byte length
(8 bytes), random 96-bit nonce (12 bytes), AES-256-GCM ciphertext of the
standalone SQLite snapshot and 16-byte tag. All 28 header bytes are AAD.
Reject invalid format, length, trailing bytes, or authentication failure.
A dedicated key is used directly for this archive domain, not passwords.
The 64 MiB plaintext limit is an Alpha memory bound, not a streaming
format; peak memory exceeds that limit because encryption and verification
hold multiple buffers. No unverified plaintext reaches SQLite. Private
staging uses plaintext SQLite metadata temporarily on local disk (SSH
credentials remain encrypted). A process crash can leave that staging
folder; use trusted encrypted storage and restrictive directory ACLs,
especially on Windows. This is not secure erasure. Windows ACL validation
is pending. The archive authenticates bytes to holders of the backup key,
not backup freshness or origin identity; a valid older archive can restore
revoked authorization state. Review restored tokens, host pins and upload
checkpoints before starting a server. All new tests are pending CI.

Encrypted backup tests and all six CI jobs passed in run 46222035495.

### Restore quarantine and recovery activation (M1.16.3)

Both restore commands now publish a quarantined database. The Rust server
refuses to start with that database until the offline recovery activation
succeeds. Backups and verification do not activate it. This is a new Alpha
restore policy; already-created older raw database copies are not retroactively
marked, and older binaries do not honor the guard.

Keep the original archive and old database offline. Set WINKTERM_DB_PATH to
the NEW restored database and the matching master key source. Replace the
startup RBAC configuration with exactly one new administrator identity and a
fresh random token; leave WINKTERM_WEB_ACCESS_KEY unset or empty. Never reuse
an old token or identity. With all services stopped, run:

`winkterm-rust vault-recovery-activate --confirm-fresh-admin-reset-trust`

This verifies the vault, checks the pending marker, rejects an admin identity
or token digest already present in the relevant snapshot records, and in one
transaction revokes all old stored token overrides and known credential/upload
owners, resets SSH host pins and discards SFTP upload checkpoints, records the
new admin digest and clears the pending marker. Existing encrypted SSH secrets,
owner identifiers, model routing and audit history are retained. This does not
remove any remote staged SFTP file; inspect and clean such files manually after
verifying remote host identity. It cannot detect historical tokens or accounts
absent from the snapshot or prove token freshness; use only newly generated
tokens and reconstruct the current account allowlist from trusted records.
Keep the new recovery admin as the only configured account initially, then
explicitly re-provision approved users with fresh tokens and verify host keys
again. Do not import an old RBAC configuration wholesale. A revoked known
owner remains revoked even if reintroduced in configuration, until explicitly
rotated by the administrator. Do not reassign old owner IDs to different people.
These changes do not affect the original backup. The new recovery activation
and guard are pending CI. Windows ACLs and interrupted snapshot cleanup remain
separate tasks.

Recovery quarantine and all six CI jobs passed in run 46222495986.

### Memory-only archive snapshot and verification (M1.16.4)

Encrypted backup now copies committed SQLite pages (including WAL) into an
in-memory database using SQLite's Backup API. A pinned read transaction
bounds and validates the source before copying. SQLite serialization is
limited to 64 MiB, and the archive image is validated through a read-only
in-memory SQLite connection. The SQLite read/write format bytes are normalized
from WAL to rollback mode if necessary, after copying all committed pages.
Only the encrypted WINKBK01 file is staged on disk during backup. Encrypted
verification creates no plaintext database staging file. Existing WINKBK01
archives remain compatible. Restore authenticates and verifies in memory
before writing its quarantined database to a private destination staging
folder; raw backup/restore still stages a database file. No archive format
change or new crate is introduced; rusqlite backup/serialize features are
enabled. The size check counts SQLite pages, including free pages, so a
sparse database that formerly fit after VACUUM may now exceed the limit.
Peak memory exceeds the 64 MiB snapshot limit. Rust-owned plaintext buffers
are zeroizing, but SQLite internal allocations, swap, core dumps and OS
memory are not guaranteed erased or locked. A killed restore can still
leave a plaintext-metadata staging database; Windows ACL hardening and
interruption tests remain pending. These changes require CI validation.

Memory-only snapshot and all six CI jobs passed in run 46223400532.

### Windows private staging and interrupted archive publication (M1.16.5)

Windows staging directories now use a protected DACL at creation, allowing
only the process user and SYSTEM, with inheritable file/directory ACEs.
The inherited child file DACL is verified before writing and before
hard-link publication. Unsupported or unexpectedly broad ACLs fail closed.
Use a trusted local NTFS destination parent with restricted ACLs; a parent
owner or administrator may still delete or modify files, and future SQLite
WAL/SHM files use the database directory's policy. This does not validate
existing Windows key files or live database ACLs, prevent privileged access,
or protect against a hostile local process with the same identity.
A test-only observer stops the real encrypted backup immediately before
publication; a separate test process kills it and verifies the orphan
contains only the authenticated encrypted archive, no public partial output,
released OS locks and a successful retry. Do not blindly remove orphaned
staging directories; confirm all maintenance processes are stopped and
preserve any necessary recovery evidence. These tests are pending CI.

Windows private staging and interrupted backup passed all six jobs in CI
run 46224422655. See [vault disaster recovery](../docs/vault-disaster-recovery.md)
for the complete offline procedure. M1.16.6 adds interrupted restore and
late destination collision regression tests; CI is pending. A killed restore
can leave a private SQLite staging image containing readable metadata; a
successful retry does not automatically delete that orphan. Do not start a
staging image, remove lock sidecars, or replace a live database in place.

Interrupted restore and all six CI jobs passed in run 46225130851.

### Windows live storage permissions (M1.16.7)

Windows Rust server and offline maintenance require a dedicated protected
parent directory with inheritable full access for the process user and
no allow ACEs other than the user and SYSTEM. Existing DB, WAL, SHM,
rollback journal and lock files must pass the private file ACL policy;
key files also require a private parent and ACL validation on the actual
opened handle. Existing file/parent ACLs are never automatically changed.
Final-component reparse points and unknown owners are rejected. The process
user, SYSTEM and built-in Administrators are accepted as owners (privileged
administrators can take ownership anyway). For a NEW directory, use:

    winkterm-rust vault-init-private-dir --output NEW_PRIVATE_DIRECTORY

This creates a directory with protected inheritable ACLs before any data
is written; it refuses an existing path. Parent must already exist and
be trusted. Use this directory for your database and key files (separate
key storage remains recommended); encrypted archives used with the CLI
also require private storage. Existing installations must stop the server,
make a verified backup and prepare a separate safe directory/configuration
before moving data. Do not recursively rewrite permissions or move a live
SQLite database. Ancestor directories and local same-identity/privileged
processes remain part of the trust boundary. This is not continuous ACL
monitoring. CI validates disposable Windows fixtures; deployment testing
is still required. New policy is pending CI.

Windows live-storage ACL and all six CI jobs passed in run 46226043346.

### Request admission limits (M1.17.1)

The Rust router now applies per-TCP-peer and aggregate request admission
before JSON parsing and authentication, with independent 60-second fixed
windows. Login/setup: 20 per IP / 300 aggregate; auth status: 120 / 1200;
WebSocket upgrade: 60 / 600; other API: 600 / 6000. These are accepted
attempts, not successful authentications. Health/root and CORS preflight
are excluded. Exhaustion returns HTTP 429, Retry-After (whole seconds),
Cache-Control: no-store and RATE_LIMITED. Each class keeps at most 1024
peer counters; active counters are not evicted. The real accepted socket
address is used, with IPv4-mapped IPv6 normalized. Forwarded and
X-Forwarded-For are deliberately ignored. A reverse proxy therefore shares
one peer quota across its clients; use independent proxy admission limits
and plan trusted-proxy support separately. Missing connection metadata
uses a shared fallback bucket. No tokens or request bodies are retained.
Limits are fixed Alpha defaults, reset on process restart, and permit bursts
across window boundaries. They are not a DDoS firewall, do not rate-limit
WebSocket frames or authenticated identities yet, and are not distributed.
CI validation is pending.

Pre-authentication admission and all six CI jobs passed in run 46226848609.

### Authenticated operation quotas (M1.17.2)

A second admission layer resolves a live account via the existing token
lookup, before body extraction for expensive POST routes. Per-account
60-second windows: SSH host-key probe/trust and session creation share
30 attempts, all SFTP operations share 240 attempts, and WebSocket ticket
issuance has 60 attempts. Counts are keyed by authenticated user ID, not
token, target or IP; token rotation does not reset quota. Invalid/revoked
credentials do not allocate identity counters. Valid credentials consume
quota even if the payload is malformed or the handler rejects the role.
The original handler RBAC, token checks and leases remain authoritative.
The pre-auth IP/global quota still applies first; identity-level 429 uses
the same Retry-After/no-store response, now exposed through CORS. The map
is bounded to 33 identities and the Alpha defaults are process-local,
not configurable yet. This duplicates live token lookup on selected
valid requests; bounded concurrency and pending-ticket limits remain
separate. CI validation is pending.

Identity request quotas and all six CI jobs passed in run 46227464979.

### Pending WebSocket ticket capacity (M1.17.3)

Each authenticated account can hold at most eight unused, unexpired
WebSocket tickets, across session scopes and token digests. The existing
256-ticket global cap, 30-second TTL and one-use consumption remain.
The cap check and insertion share one mutex, and expired entries are
reclaimed on issuance or consumption. Consuming, purging or discarding
an exact ticket releases a slot. Capacity exhaustion returns HTTP 429
with Retry-After based on the earliest eligible expiry (a consumed ticket
may release capacity sooner); malformed scopes still return 400, registry
failure 503. Successful ticket responses are no-store. A second live
authorization check discards a known-stale ticket before returning it;
upgrade and socket rechecks remain mandatory. This is not an atomic
transaction spanning SQLite and the registry. The registry is process-local
and expiration cleanup is opportunistic, not a background scheduler.
The limits are fixed Alpha defaults, and active WebSocket/SSH concurrency
is a separate policy. CI validation is pending.

Pending ticket limits and all six CI jobs passed in run 46227859038.

### Blocking work admission (M1.17.4)

All seven blocking worker entry points for SSH/SFTP share a non-queuing
budget of eight jobs globally and two per authenticated owner. It covers
host probe/trust, session establishment, SFTP list/range/one-shot and
resumable operations. A full budget returns 429 with Retry-After: 1
(a retry hint, not a promise of capacity). Existing rate, session and
upload quotas remain independent. The RAII permit is moved into the
blocking task, so cancellation of its HTTP waiter cannot release capacity
while blocking I/O is still running. An exact reservation guard cancels
an abandoned SSH connection slot; the last dropped unpublished remote
terminal handle stops the actor. This does not cancel a running libssh2
call or roll back a remote SFTP operation when a client disconnects.
It bounds queued/running blocking jobs, not active terminal actors,
HTTP body parsing, or response buffers. Defaults are process-local and
fixed; no new crate. Full regression CI is pending.

Blocking work admission and all six CI jobs passed in run 46228355037.

### Terminal session reclamation (M1.18.1)

A single maintenance task sweeps the local and SSH registries every 30
seconds. Dead ready sessions are removed; live sessions without extra
Arc handles are eligible after a 30-minute detached grace period. The
registry owns one handle; active WebSocket upgrades/sockets and other
holders conservatively protect a session. Lookup refreshes the grace,
and periodic observation refreshes it while held. The measured detached
period is approximate (up to one sweep early relative to actual last
handle drop); a connected but quiet shell is not idle-expired. A detached
shell running a long job may be terminated after grace; use an independent
remote job supervisor for durable jobs. SSH connecting slots still belong
to their exact reservation guard; sweeping does not abort libssh2 calls.
Local PTY child status is polled and removed children killed/reaped outside
the registry lock in the background blocking sweep. This does not guarantee
termination of independently detached descendants. Dead sessions are
excluded from lists. This is not a per-socket heartbeat or lifetime cap;
slow/blocking I/O and real deployment lifecycle tests remain separate.
CI validation is pending.

Terminal reclamation and all six CI jobs passed in run 46229464540.

### Expired SFTP checkpoint retirement (M1.18.2)

The 30-minute upload lifetime is still measured from creation, not last
activity. A sweep every 30 seconds and admission of a new upload retire
expired checkpoints only when no other handle holds the upload. Retirement
frees active capacity (2 per owner / 4 global), but preserves checkpoint
metadata in memory and SQLite for authenticated abort. Expired uploads
remain visible to their authorized owner/admin in the listing with zero
seconds remaining; status/write/finish reject expiration. Restart derives
retirement from persisted creation time. No background SSH connections,
credential retrieval, or remote unlink are performed. To prevent an
unbounded cleanup backlog, total retained checkpoints (active plus
expired) are capped at 4 per owner and 16 globally. If full, authenticate
to the original remote account and use Abort on an expired checkpoint
before creating more. Successful abort performs the existing remote
stage validation and removes its metadata; there is no automatic remote
file deletion or indefinite orphan eviction. A clock change across restart
can affect wall-clock age. Retained records include remote path metadata;
this is deliberate cleanup evidence. Tests are pending CI.

SFTP retirement and all six CI jobs passed in run 46229788944.

### WebSocket lifecycle limits (M1.18.3)

Authenticated upgrade attempts reserve a socket slot before retrieving
or creating a terminal. Upgrading and active sockets share a four-per-owner
and 32-global cap across local/SSH sessions. A full cap returns 429 with
Retry-After: 1, consuming the one-use ticket; retry with a new ticket.
The slot is held by the upgrade closure/socket future and released on drop.
A server Ping carries a random 16-byte challenge approximately every 20
seconds; a matching Pong must arrive before the 15-second deadline.
Unsolicited, incorrect or late Pongs do not renew liveness. Browser-native
WebSocket implementations reply automatically. Existing one-second live
credential rechecks continue. Replay, output, lagged snapshots and heartbeat
sends have a five-second deadline; a timed-out sink is abandoned. Incoming
message/frame size is capped at 64 KiB and tungstenite write buffer at
512 KiB. Timeouts are approximate: synchronous local PTY writes/resizes,
SQLite lookups and scheduling delays can delay the socket loop; this does
not bound those operations or provide a separate input-frame rate limit.
No new dependencies. Real socket pressure and heartbeat integration tests
remain separate; this change awaits full regression CI.

WebSocket lifecycle and all six CI jobs passed in run 46230205445.

### Real WebSocket lifecycle regression (M1.19.1)

Linux CI starts a disposable backend with nine fixture admins, a temporary
SQLite database and one local PTY on loopback. The standard-library test
opens 32 real WebSockets and checks both owner and global caps, ticket
consumption, and absence of an extra PTY on denied upgrade. Raw masked
control frames verify matching Pong across two heartbeats and a wrong
Pong timeout. Abrupt TCP close and heartbeat expiry must free socket
capacity. Test deadlines are bounded; the backend is terminated afterward.
This is a functional capacity regression, not a throughput benchmark or
real slow-reader/backpressure test. No new production dependencies; full
CI validation is pending.

Real WebSocket capacity and heartbeat and all six CI jobs passed in run 46230559270.

### Local PTY input isolation (M1.19.2)

Local terminal writes and resizes are enqueued to one dedicated FIFO input
worker, not executed on the WebSocket task. A queue holds at most 16
operations, each input at most 16 KiB (256 KiB queued plus one running
operation). Full/disconnected queue errors close the submitting socket,
not silently accept new input. For WebSocket commands, the worker checks
the exact live credential and attachment flag before executing; queued
commands from closed or revoked sockets are discarded. Already executing
OS writes cannot be cancelled or rolled back. Worker-group capacity is
16 including removed sessions whose reader/writer is still blocked; an
uninterruptible worker consumes capacity rather than permit unbounded
replacement threads. This change does not guarantee interruptible PTY
I/O or eliminate synchronous PTY spawn/child kill/wait and SQLite checks
from every async path. Real blocked-writer/backpressure and cross-platform
PTY tests remain separate. CI pending.

Bounded PTY input and all six CI jobs passed in run 46231147286.

### Local PTY creation and child supervision (M1.19.3)

Local WebSocket acquisition uses the existing two-per-owner/eight-global
blocking job budget. The exact credential and request cancellation flag
are checked before and after creation. A reserved local ID is visible to
conflict checks while the OS spawn runs outside the registry mutex;
concurrent creation of the same ID is rejected, and closing that pending
slot prevents late publication. Close now acknowledges registry removal
and a stop request, not synchronous process exit. Each local PTY has one
child supervisor in addition to reader/input threads; the supervisor
polls every 100 ms, kills and reaps the child outside Tokio. Worker-group
capacity remains occupied until the handle and all three threads exit.
Uninterruptible OS calls can hold a group indefinitely. Cancellation or
revocation can race with final publication; a detached shell may remain
until the existing grace-period sweep, and socket authorization remains
mandatory. SSH/local registries still do not share an atomic namespace.
This does not guarantee termination of detached descendants or remove
synchronous SQLite checks. Unix cancellation tests and full CI pending.

PTY creation and child supervision and all six CI jobs passed in run 46231571215.

### Cross-registry session ID admission (M1.19.4a)

The HTTP service uses the local registry's short namespace mutex for
both SSH and local ID reservations and close routing. It is released
before OS spawn, SSH handshake, or await. A dead local slot continues to
own its ID until removed; pending creations of either kind exclude the
other. Existing exact reservation checks reject late publication after
cancellation. DELETE with x-ssh-connection-id is SSH-only, even if the
old SSH ID has been reused by a local PTY; it never falls back to closing
local shells. DELETE without the header may close a local PTY only as an
admin. Local deletes still identify by public ID, not a generation token;
a delayed admin local-only delete can target a newer local incarnation.
Direct library callers must use the paired guarded admission methods
when mixing registries; this is an HTTP service invariant, not a global
cross-process namespace. CI pending.

Cross-registry session admission and all six CI jobs passed in run 46232020595.

### Real slow-reader regression (M1.19.4b)

A separate Linux CI fixture constrains a raw TCP client's receive buffer
before connection, stops reading after upgrade, and requests a finite
paced 32 MiB terminal output. Three healthy attachments occupy the same
account's other slots on a separate PTY. The test requires the actual
five-second send-deadline diagnostic and reuse of the slow client's slot
before its first heartbeat, then checks healthy command output again.
The diagnostic logs only a static message. Command assertions use unique
split markers so old replay/echo cannot satisfy them. The test uses a
60-second outer deadline and an isolated disposable server. It checks
functional isolation, not throughput, RSS, arbitrary network conditions
or blocked-input behavior. Full CI pending.

Slow-reader regression and all six CI jobs passed in run 46232477455 (actual slot reuse 5.69 seconds; wrong Pong 15.00 seconds).

### Linux resource baseline (M1.19.5)

Linux CI measures the disposable debug backend process through /proc at
approximately 100 ms intervals. It opens 16 real local PTYs with 32
WebSockets across eight fixture accounts, measures idle and interactive
phases, then closes all sessions and checks descriptor/thread recovery.
The JSON artifact contains sampled RSS, thread and FD counts, CPU time
and utilization relative to one core (may exceed 100%), and client-side
median/p95/max latency. Ticket-and-upgrade includes HTTP ticket issuance.
Terminal latency includes the actual shell output marker. This baseline
excludes child processes, kernel socket buffers and client memory/CPU;
peaks are sampled, not exact. Structural FD/thread budgets are generous
regression checks; RSS/CPU/latency are reported, not gated. Cached blocking
threads and allocator memory need not return exactly to baseline. Runner
variation and debug builds prohibit direct production-performance claims.
The report is retained for 14 days and contains no credentials or terminal
output. CI pending.

Linux resource baseline and all six CI jobs passed in run 46233182497.
Debug measured 15292 KiB baseline, 21628 KiB sampled peak and 17028 KiB
post-recovery RSS; thread and descriptor counts returned to 6 and 14.
Loaded-idle CPU was 1.67% of one core; terminal roundtrip median/p95
3.260/3.546 ms; ticket plus upgrade median/p95 10.664/30.262 ms.
These are one debug run on a four-logical-core Linux runner.

### Paired Debug/Release baseline (M1.19.6)

CI now builds the optimized binary using the existing Cargo release
profile and runs the same isolated workload sequentially on the same
runner. Both reports identify their binary size and SHA-256; the comparison
requires the expected profiles, matching scope/platform/load, complete
latency sample counts and successful resource recovery. The artifact
contains the raw debug/release JSON and a comparison JSON with signed
absolute and percentage changes (null percentage for a zero baseline).
The existing structural limits still gate both tests. CPU, RSS and latency
remain observational; no speedup is required. The comparison is not a
statistical benchmark: fixed ordering, compilation/cache effects, shared
runner scheduling, short CPU sample windows and excluded shell/kernel
resources can affect results. Release does not replace the default Python
backend and no release binary is published. Full CI pending.

Paired Debug/Release baseline passed all six CI jobs (run 46233661516).
Release binary 5914288 bytes vs debug 81660328; sampled peak RSS
15768 vs 21224 KiB; loaded idle CPU 1.00% vs 1.67% of one core.
Both recovered to six threads and fourteen descriptors. One paired run.

### Strict post-recovery authorization (M1.20.1)

An activated recovery marker now selects stored-token-only RBAC for that
database, including earlier activated restores. Startup requires the vault
master key, RBAC without a legacy global key and an explicitly active
configured admin. Configuration-only accounts are inactive until explicit
rotation by an authorized admin; last-admin protection and account status
use the same policy. Normal unmarked databases retain the old fallback
policy. This is not protection against hostile local SQLite modifications,
older binaries, or operator-controlled role changes. See the recovery
runbook. Cross-platform CI pending.

Strict restored-database authorization and all six CI jobs passed in run 46234592254.

### Transactional token mutation (M1.20.2)

The HTTP rotation and revocation handlers carry the original authenticated
administrator ID and token digest into a SQLite immediate transaction.
The exact current authorization is checked before modifying any account,
under the same database lock and transaction as the final-admin check.
A stale administrator receives 401, not a successful mutation. New token
hashes must differ from configured and currently retained hashes; ambiguous
live RBAC matches fail closed. Self-rotation remains possible, with the
new token returned once. Existing public storage-only methods are trusted
in-process helpers, not HTTP authorization boundaries. This is not a
complete historical token denylist: superseded hashes no longer retained
cannot be detected. Ticket/SSH cleanup follows commit and is not atomic
with new session creation; a newly authorized session may be swept during
that interval. Already authorized unrelated operations and remote effects
are not rolled back. Full CI pending.

Transactional administrator token mutation and all six CI jobs passed in run 46235392298.

### SSH actor input authorization (M1.20.3a)

Each WebSocket SSH input/resize command carries its original attachment
and live credential check, even after it enters the actor queue. The
actor executes FIFO, retaining at most one in-flight operation and 16
queued operations of at most 16 KiB each (272 KiB payload upper bound).
Authorization is rechecked before each nonblocking write/resize attempt,
including partial writes and EAGAIN retries. Unstarted stale input is
discarded. If a previously attempted operation loses authorization, the
actor closes rather than resume the write or reuse ambiguous libssh2
protocol state. This can disconnect other attachments sharing the SSH
session. An OS/library call already underway and bytes already accepted
by the remote host cannot be revoked or rolled back. The smaller queue
and 4096-byte write chunks with one operation attempt per polling loop
can reduce burst throughput; full queues reject the submitting socket.
Public storage/library helpers remain trusted in-process interfaces.
Cleanup by owner after token mutation, output revocation latency and
remote effects remain separate concerns. CI pending.

SSH actor authorization and all six CI jobs passed (run 46236072554).

### Exact credential-generation cleanup (M1.20.3b)

Token mutations return the displaced effective SHA-256 digest from the
committed transaction. HTTP SSH reservations retain their issuing digest
through publication; post-commit cleanup matches owner and displaced digest
only. Pending tickets use the same matching rule. A newer credential's
resources are not removed by delayed cleanup of the previous digest.
SSH creation checks the exact reservation and live credential before
connect, authentication and shell creation, and after shell creation;
publication is checked again and a stale result closes only its original
connection capability. This cannot interrupt a blocking libssh2 call or
undo a remote effect. Publication and authorization are not fully atomic;
a transient stale ready slot may be visible to another authorized admin.
Trusted direct library reservations without a digest are not subject to
exact-generation cleanup. No permanent historical digest denylist exists;
SFTP checkpoints remain owner-scoped. Full CI pending.

CI run 46236889110 passed five jobs but two Linux security API tests
failed because their manually seeded reservations were unbound rather
than HTTP-style credential-bound slots. A trusted in-process
reserve_for_credential helper now models the actual generation in those
fixtures. The assertions still require exact cleanup counts and other
owner preservation; rotation followed by ID reuse and revocation also
checks the actual replacement digest and its pending ticket. Production
cleanup matching is unchanged. The helper is not an authentication or
cross-registry admission boundary. Full CI rerun pending.

Credential-generation cleanup and all six CI jobs passed in run 46237447537.

### Bounded asynchronous authorization reads (M1.20.4a)

Async HTTP and WebSocket credential checks now use a separate per-Store
64-permit blocking admission budget. There is no admission wait queue;
a two-second deadline bounds the async wait, not the SQLite operation.
A cancelled or timed-out waiter does not release the actual worker's
permit until the closure exits. Initial auth and identity middleware
return 503 AUTH_UNAVAILABLE on admission/deadline failure; subsequent
lease rechecks deny the operation or disconnect rather than trust stale
credentials. No token cache is introduced. Existing database failures
still fail closed. Dedicated blocking SSH/SFTP/PTY workers retain their
synchronous checks. At most 64 admitted auth jobs per Store can contend
for the same SQLite mutex; overload can deny legitimate requests or
close sockets. Non-authentication SQL and token mutations are not yet
fully offloaded, and the runtime cannot interrupt a blocked SQL call.
Authorization remains a point-in-time check, not atomic with unrelated
remote effects. CI pending.

Bounded async authorization reads and all six CI jobs passed in run 46238353796.

### Bounded administrator storage operations (M1.20.4b.1)

Account listing, token rotation and revocation now use a separate per-Store
eight-permit blocking budget. Saturated admission returns 503 STORAGE_BUSY
before scheduling the operation. Once admitted, await the actual result;
there is deliberately no async write deadline that could report rollback
while a transaction commits. The closure owns its permit and executes
post-commit exact-generation cleanup even if the HTTP waiter disconnects.
A disconnected rotation response can still lose the one-time new token;
self-rotation requires particular care. Neither cancellation nor an HTTP
failure guarantees rollback. Database mutex waits remain unbounded, so
stalled work can exhaust this budget (auth reads have a separate budget).
Account listing checks the exact lease before and after the query. Vault
CRUD, saved credential lookup and AI route storage still require isolation.
Full CI pending.

Administrator storage isolation and all six CI jobs passed in run 46239072517.

### Vault and AI route storage isolation (M1.20.4b.2)

Vault CRUD, saved credential lookup/decryption for SSH and all SFTP paths,
and AI routing policy reads/writes use the same eight-permit storage
admission budget. Reads and decryption check the original credential before
and after storage access; a failed recheck discards results. Vault create,
delete and AI route updates check the lease inside an immediate SQLite
transaction using current overrides and the recovery marker, without
reacquiring the database or vault mutex. Existing trusted library-only
helpers remain available. No new dependency or schema migration is
required. This does not cancel admitted mutations on disconnect, revoke
already returned read results, or atomically authorize remote effects.
SSH host-key pinning and transaction contention remain separate audit
items. CI pending.

Vault and AI route isolation and all six CI jobs passed in run 46240495063.

### Host-key pin transaction and SQLite contention (M1.20.4c)

Host inspection now checks the original operator credential around its
handshake and before disclosing the result. Host trust checks the original
admin credential before and after probing and inside an immediate SQLite
pin transaction. Pin and audit remain atomic; an existing changed host
key is never overwritten. Runtime Store transactions capture vault state
before the database lock and resolve the lease from the existing SQL
connection; only startup vault enable nests vault then database locks.
Store connections explicitly wait up to two seconds for SQLite file-lock
contention. The busy timeout does not bound Rust mutex acquisition, SQL
execution, DNS, or remote SSH calls. Contending external writers are a
test fixture, not a supported production deployment. A disconnected
client may still lose the response to an already committed pin. Full CI
pending.

Host-key transaction and SQLite contention tests passed all six CI jobs in run 46241287568.

### Upload publication and stale handles (M1.20.5a)

Pending upload reservations consume quota but cannot be listed or looked
up until exclusive remote staging and checkpoint persistence succeed.
Operations verify that their exact handle remains the published registry
entry after acquiring its upload mutex. A queued stale handle cannot
resume after finish/abort removes the record. Mutation operations recheck
the original lease after waiting for the upload lock. Successful remote
rename/unlink sets an in-memory cleanup-only marker before deleting the
checkpoint; if metadata cleanup fails, authenticated abort clears only
metadata without repeating the remote operation. Such records remain
listable with zero remaining lifetime and can retire from active quota.
The marker is not durable across process restart; remote success before
metadata commit, ambiguous remote failures and path substitution remain
limitations. No schema change or background remote deletion. Full CI pending.

Upload publication and stale-handle tests passed all six CI jobs in run 46242566878.

### Durable terminal intent (M1.20.5b)

The checkpoint table migrates in place with terminal_intent (0 or 1),
defaulting existing rows to 0. Before attempting remote rename/unlink,
commit intent to SQLite and mark the in-memory upload cleanup-only.
If the remote call fails or the process crashes, a restarted registry
restores the record as cleanup-only, not an active resumable upload.
Offset advancement is forbidden for terminal rows. After authenticating
to the pinned remote account, abort of such a record removes only the
local checkpoint; it does not retry rename or unlink. An uncertain
operation may have left the stage or published destination intact. Verify
both remote paths and checksum independently before clearing metadata;
never assume success or automatically delete either path. This deliberate
fail-closed tradeoff can require manual orphan-stage cleanup even if the
remote call never ran. SQLite and SFTP do not share an atomic commit.
No remote rollback or power-loss guarantee; older binaries ignore the
column and must not be used with the migrated database. The schema version
remains compatible with existing snapshot validation. Full CI pending.

Durable terminal intent and all six CI jobs passed in run 46243416494.

### Real SFTP terminal crash recovery (M1.20.5c)

The Linux isolated OpenSSH job now runs four process-kill cases against
actual remote staging files and on-disk SQLite: immediately before and
after finish rename, and before and after abort unlink. The private
observed helpers use no-op callbacks in production; no environment-driven
crash behavior is present outside the test binary. Each child signals
readiness only after the committed terminal intent, then the parent
SIGKILLs it and reopens the database. Recovery must deny write/finish,
retain the expected remote state and remove only metadata on authenticated
abort, preserving a deliberately recreated stage and any final file.
This tests backend process death, not machine power failure or SSH server
crash. The fixture is Linux loopback only. Full CI pending.

CI run 46244179976 confirmed all four real SFTP SIGKILL cases. Five
of six jobs passed; the native Linux Secret Service job failed before
testing because Ubuntu package downloads returned HTTP 503/socket errors.
The fixture installation now retries at most three times, with bounded
per-acquisition retries and connection timeouts. Repository signatures
and mandatory native credential tests remain unchanged. A full rerun is
required before closing the milestone.

All six CI jobs passed after the Secret Service package retry change (run 46244807356).

### Strict SFTP path handling (M1.20.5d.1)

Remote paths use POSIX text, not the backend OS's native join/prefix
semantics. Relative paths reject colons, backslashes and traversal, with
at most 32 components. Canonical home comes from the authenticated
server; every directory below it must be a real directory, and existing
files must be regular and canonical. In-home symlinks are now deliberately
unsupported. Opened file attributes are compared against path attributes
(size, mtime, ownership and permissions); downloads recheck on completion.
Creation requires an explicit missing-path response. Failed direct uploads
or incomplete stage initialization no longer automatically unlink a path:
exclusive creation does not establish its later identity. Inspect partial
files or orphan stages manually before deletion. This changes failure
cleanup behavior and does not provide inode identity or atomic no-follow
operations: SFTP v3 checks can race a concurrent rename or substitution,
and a malicious server or shared remote account is not a security boundary.
Use a dedicated remote account and trusted directories. Explicit staged
abort remains a path-based remote operation. Full CI pending.

Strict SFTP paths and all six CI jobs passed in run 46245622953.

### Reserved staging namespace and terminal rechecks (M1.20.5d.2)

Public SFTP paths cannot contain a component beginning with
.winkterm-upload- (ASCII case-insensitive). Directory listing omits
these names, unsupported special files and ambiguous names, with a
1024-entry scan limit. Only internal staging helpers may construct
reserved names. Existing checkpoints whose user-supplied destination
uses a newly reserved name fail closed at startup; reconcile them with
a trusted maintenance procedure before upgrading. Finish compares the
stage attributes before/after hashing and again after durable terminal
intent, and abort compares attributes before unlink. Detected replacement
retains cleanup-only intent; metadata-only abort does not touch the path.
SFTP v3 has no reliable inode identifier: equal-attribute replacements,
hard links, remote accounts shared outside WinkTerm and races after the
last check cannot be ruled out. No atomic no-follow or no-replace guarantee
is claimed. The new real OpenSSH regression replaces a stage with
visibly different attributes at the terminal observation point. Full CI pending.

Reserved staging namespace and terminal rechecks passed all six CI jobs in run 46247929548.

### Build input pinning (M1.20.6a.1)

The experimental Rust workflow pins its seven direct action references
and Docker base images to the exact revisions/digests observed in the
successful run 46247929548. Checkout no longer persists its token.
Native CI selects Rust 1.100.1 explicitly; the Docker builder still uses
the tested 1.99 image. The next CI run emits its Cargo.lock and checksum
for one-time bootstrap; Linux tests and clippy check that resolution
with --locked. The lock is not yet committed and other jobs may resolve
independently. This does not pin transitive action downloads, OS package
repositories, runner images, or Node patch releases, nor certify that
these inputs are free of vulnerabilities. The existing Python workflow
and deployment are unchanged. Full CI pending.

Pinned build inputs passed all six CI jobs in run 46251606714.

### Locked Cargo dependency resolution (M1.20.6a.2)

The committed Cargo.lock is the exact Linux CI-generated file from run
46251606714, independently verified against SHA-256
`6e87b4ecc23faed4ca4350498a549e83a0be4432b6ac7ee6bab12f0bb30f19d8`.
All Rust workflow Cargo checks, tests, clippy, builds and dependency-tree
inspection, plus the Docker release build, use --locked. Intentional
changes to Cargo.toml must update and review Cargo.lock together; do not
edit its generated checksums manually. The temporary lock export is removed.
The shared lock fixes Cargo resolution, not OS packages, compiler output
across targets or build-script network access. The Docker compiler remains
1.99, native CI uses 1.100.1. Full CI and advisory review pending.

All six CI jobs passed with the committed Cargo.lock (run 46253422663).

### Personal-use dependency maintenance (M1.20.6b)

The existing workflow reports known advisories for locked Rust crates
using the OSV public API and runs npm's built-in runtime dependency audit.
Reports do not block unrelated functional tests; an incomplete scan or
nonzero audit result remains visible as a failed advisory step and must
not be described as clean. Only public package names and versions are
queried. Review relevant runtime findings before personal deployment;
update dependencies deliberately with their lockfiles, not forced audit
fixes. Enterprise scanning infrastructure, SBOM and compliance reports
are deferred. Return to feature parity after practical frontend and
platform checks. No scan results are claimed until CI runs.

Advisory review of run 46254483329: all six functional CI jobs passed,
but the advisory reports exited nonzero. Bundled SQLite via libsqlite3-sys
0.30.1 is affected by RUSTSEC-2026-0459; rusqlite 0.41 uses the repaired
SQLite line. npm audit flagged seven package entries including Axios
1.15.0 and Next.js 14.2.35. Temporary isolated CI steps generate candidate
lockfiles for rusqlite 0.41 and Axios 1.21.1 plus selected transitives;
they do not change the tested project's dependency graph. Review generated
candidates and commit manifests and lockfiles together. Next.js server
vulnerabilities are not a reason to deploy the old server: use only the
static export on trusted local/private hosts, and handle the major framework
upgrade during M3. The remaining advisories have not been cleared.

Candidate resolution succeeded in run 46255246003. The exact generated
Rust and npm locks are now committed with matching manifests (SHA-256
Rust `0f6446e4092d559a3038dbfed198bdbd422d0221836919d836d122e703883742`, npm `27b656087266a4da22c7421b679df80e7248ee617234cd5899b3acc7067d1bd5`). rusqlite 0.41.1 resolves
libsqlite3-sys 0.39.1, and Axios is pinned to 1.21.1 with the selected
transitive updates. The temporary candidate-generation steps are removed.
The successful candidate-resolution run tested the old graph, not these
new versions; full locked CI and refreshed advisories are still required.
Do not serve the legacy Next.js server for the experimental Rust UI.

Run 46256472762 passed the frontend build with the new npm lock. Its
advisory report still flags Next.js and PostCSS (two affected package
entries, one high and one critical). Rust jobs failed on the rusqlite
0.41 API migration, not the lockfile. The backend now serializes with
MAIN_DB and explicitly converts signed SQLite INTEGER values to u64 with
range checks. Checkpoint writes also reject unrepresentable integers.
The existing WAL snapshot and recovery tests remain unchanged, and a
new integer boundary test rejects negative and noninteger results.
Full cross-platform CI and refreshed OSV output are pending. No schema
migration or dependency downgrade is introduced by this compatibility fix.

All six jobs passed after the SQLite compatibility change in run
46256906430. OSV matched no advisories across 161 locked Rust crate
versions; npm reported two affected packages (Next.js and PostCSS,
one high and one critical). This is a point-in-time advisory result,
not a guarantee of vulnerability-free software. Use static UI export,
not the legacy Next.js server; upgrade the framework in M3.

### Practical frontend safety closeout (M1.20.7)

Terminal diagnostics no longer print input/output, raw socket URLs,
server close reasons or raw socket connection exceptions. Native server
selection accepts an HTTP(S) origin without credentials, paths, queries
or fragments and clears the old stored Access Key before reloading.
Users must re-enter their key after changing or reselecting the server.
The Rust SSH credential form retains its existing HTTPS/loopback guard,
host-trust check and saved-credential request boundary. The shared legacy
frontend still persists the access key in localStorage and uses legacy
query-based authentication for some Python-only endpoints; these are not
XSS-resistant and should not be used over an untrusted network. Remote
HTTP is retained for legacy LAN compatibility, not recommended for
credentials. This is a small personal-use closeout, not a browser-wide
security audit. Full CI pending, then device acceptance and feature
migration.

All six CI jobs passed for frontend safety closeout (run 46283508438).

### Personal-use platform acceptance (M1.21)

The existing native macOS and Windows CI jobs now run a lightweight
loopback PTY smoke test; the container job loads and runs the built image
with a disposable data volume and loopback-only published port. These
checks exercise authentication, single-use tickets, shell round trips,
resize request followed by continued shell operation, session listing
and explicit close. They are not proof of physical-device acceptance,
all shell configurations, or exact PTY size. The container terminal is
inside the container, not the host OS. Linux OpenSSH and browser E2E
remain the automated SSH/SFTP/vault baseline. Full CI pending. Manual
acceptance on the intended personal devices is still required before
merging; it need not block implementation of M2 features.

First platform runtime smoke run 46285878182 passed three of six jobs.
macOS shell startup/input passed but post-resize input timed out; Windows
exited before readiness and Docker disconnected at first PTY command.
The smoke fixture had sent literal backslash-x1b text instead of ESC;
it now checks byte 27 and verifies actual Unix PTY dimensions using stty.
The Windows test uses the existing vault-init-private-dir command for its
isolated database parent. The Docker account remains non-root (uid 10001)
but has /bin/sh as its shell, with HOME=/data and SHELL=/bin/sh.
Failure diagnostics are bounded to disposable backend logs. Full CI
pending; the Windows and Docker diagnoses are not yet verified by rerun.
No ACL checks or existing test requirements were disabled.

Run 46321385427 passed five of six jobs: macOS and Docker both
verified actual 30 x 100 Unix PTY dimensions. Windows now starts with
its protected database directory and attaches a WebSocket but timed out
on the initial cmd command. The raw Windows fixture now waits for the
prompt, answers cursor-position queries, ignores common VT formatting
when matching results, and uses computed arithmetic output rather than
caret-escaped echo. No terminal payload is logged; failure reports give
byte/query counts. ConPTY startup handling remains a hypothesis until
CI confirms it. No production PTY implementation or ACL policy changes
in this iteration. Windows continued-I/O after resize remains pending.

M1.21 automated baseline passed all six jobs in run 46322226262;
physical-device acceptance remains pending. M2.1a adds a transport-independent
text chat protocol and bounded generation state. It does not contact any
provider or expose a chat endpoint yet. Craft/Ask and tool execution remain
unimplemented in Rust. Next is the OpenAI-compatible streaming adapter.

M2.1a passed all six jobs (run 46383986365). M2.1b.1 adds an
incremental OpenAI-compatible SSE decoder with bounded line/event/stream
sizes, text and reasoning deltas, usage, finish reason and explicit DONE.
It rejects provider errors, tool calls and premature EOF. A disposable
CI directory resolves the reqwest 0.12 Rustls/JSON/stream candidate lock;
normal builds retain the current locked dependencies. The next commit
will adopt the verified candidate and connect the HTTP adapter. No live
model calls or new API endpoint are implemented in this step.

M2.1b.2 adopts the independently verified reqwest 0.12.28 candidate
lock from run 46394418142 and adds a text-only HTTP/SSE client. Set a
trusted base URL including /v1 (or a custom version path); the adapter
appends /chat/completions. Plain HTTP without an API key is supported
for trusted LAN models; keys require HTTPS or explicit numeric loopback.
No redirects or implicit environment proxies; connect/read/total deadlines
are 10/120/600 seconds. Provider errors are sanitized. Dropping the future
or stopping the consumer closes local streaming, not necessarily remote
inference. Mock-provider tests require no paid keys. Full CI pending;
no chat WebSocket, persisted history, or actual device model test yet.

M2.1b.2 passed all six CI jobs (run 46426714121). M2.1c.1 adds an
opt-in text chat WebSocket. Configure WINKTERM_AI_BASE_URL (including API
version), WINKTERM_AI_MODEL, and optionally WINKTERM_AI_API_KEY in the
server environment. Do not commit real keys; a LAN plain HTTP endpoint
must be keyless. If none are set, chat is disabled. Partial/invalid config
fails startup. POST /api/auth/ws-ticket with X-Access-Key and JSON
{"session_id":"chat","terminal_type":"chat"}, then connect to
/ws/chat?ticket=... with an allowed Origin. Chat uses the existing operator
role and shared socket cap; at most four model requests globally, one per
socket. Stop/disconnect aborts local generation. This is a single-prompt
backend alpha; existing React UI, persisted history, real WebSocket E2E
and multi-provider settings are not yet migrated. Full CI pending.

M2.1c.1 passed all six CI jobs (run 46430921133). The next E2E
fixture tests the actual Rust binary and WebSocket against a loopback mock
provider, using disposable RBAC tokens and a temporary database. It checks
ticket/Origin/role denial, Chinese SSE events, incomplete/provider errors,
stop and new generation isolation, and operator revocation while streaming.
No internet or paid model key required; Linux CI result pending. This does
not verify remote model compute cancellation, browser UI, or real devices.

Run 46441808814 passed five jobs; the new Linux E2E fixture failed
before provider startup because its HTTP helper shadowed http.server.
The helper is now explicitly aliased as api_request and CI checks the
fixture import before launching the real test. Production Rust code and
E2E assertions remain unchanged. Re-run pending.

Live chat E2E passed run 46445024107. M2.1c.3a adds bounded
multi-turn context within one authenticated WebSocket. Up to 16 IDs,
16 successful turns per ID, 128 KiB UTF-8 content budget including the
new prompt. Oldest whole turns are omitted as needed. Oversized completed
turns clear that conversation context rather than retaining partial text.
Reasoning, failures and stopped generations are not retained. Send
{"type":"delete_conv","conv_id":"..."} to clear a conversation;
active generation for that ID stops. Disconnect clears all socket-local
history. Persistent SQLite history and React integration remain pending.

M2.1c.3a passed run 46537419743. M2.1c.3b replaces socket-local
context with owner-scoped SQLite history. Completed turns survive reconnect;
16 conversations per account (including empty reservations), 16 turns and
128 KiB text per conversation, oldest whole turns trimmed. Concurrent
writes/deletes are checked with unique revisions; stale completions fail.
The authenticated lease is checked in the storage transaction. Chat text
is stored in ordinary plaintext SQLite, not the encrypted SSH vault, and
may be included in database backups. Avoid pasting passwords or secrets;
OS file permissions still apply. No automatic tool or reasoning history.
Full CI and actual backend restart test pending; conversation list/read/title
REST APIs and React integration are not yet implemented.

M2.1c.3b passed run 46539030831. The owner-scoped history REST API now
supports GET /api/chat/conversations, GET or DELETE /api/chat/conversations/{id},
and POST /api/chat/conversations/{id}/title with a title of at most 256
UTF-8 bytes. Operator access key required; admin does not bypass ownership.
List includes bounded completed messages and title; usage counters are
zero placeholders and individual message timestamps are not persisted.
Existing SQLite files gain title/updated_at columns on startup. CI now
includes an actual backend restart with the same database; results pending.
React AI Panel integration remains pending.

M2.1c.3c passed run 46541039816, including actual restart history E2E.
The shared React panel now detects the backend via health, loads Rust
history before opening a one-use ticket socket, and limits Rust to text
chat and the configured server model. Manual rename/delete use REST.
Python-only titles/suggestions/settings/tool switching are disabled in
Rust. Trusted LAN HTTP remains supported, but use HTTPS on untrusted
networks. Partial messages are not durable; reconnect restores completed
turns. Unknown context limit is not displayed as a fake token capacity.
Full CI and real browser E2E pending.

M2.1c.3d passed run 46550676896, including frontend typecheck/build and
transport tests. M2.1c.3e adds a real Puppeteer browser test using the
existing static build, temporary SQLite DB, disposable RBAC tokens and
loopback mock provider. It verifies the actual chat socket ticket,
streaming, multi-turn, rename, cancellation, reload, deletion and identity
isolation. Browser CI result pending; no real API/model needed.

Run 46555712632 passed five jobs; browser E2E timed out at the first
rendered answer. Exact cause was not established by the original log.
Rust text events now use immutable snapshots and authoritative end text,
with unique message IDs. Browser checks distinguish input, outgoing chat
frame, response events and rendering; failure diagnostics contain counts,
booleans, event types and status codes only. CI re-run pending.

Run 46566868478 confirmed the first browser chat request was never sent
although Rust mode/model initialization succeeded. Disable unsupported
legacy session EventSource for Rust after a credential-free health check;
only verified Python retains the legacy stream. This also prevents the
reconnect notifications and permanent query key on that Rust route.
Browser E2E now checks pointer hit targets, keyboard submit and absence
of the legacy stream, with bounded sanitized diagnostics. The specific
click obstruction is not yet proven; new CI pending.

M2.1 browser acceptance passed run 46585653661. M2.2a adds native Ollama
text chat via WINKTERM_AI_PROVIDER=ollama and WINKTERM_AI_BASE_URL set to
an Ollama base such as http://127.0.0.1:11434 (without /api/chat or /v1),
plus WINKTERM_AI_MODEL. Default provider is openai (openai-compatible
also accepted), with the existing /v1 base and /chat/completions path.
Both use the same transport policy and event interface. Ollama NDJSON
supports text, thinking and available token usage; tool/image output is
rejected. A configured bearer key requires HTTPS or numeric loopback.
No automatic model pull, no new dependency. CI pending; only one configured
provider/model per process until routing and settings are implemented.

M2.2a passed run 46589002874. For native Anthropic text chat set
WINKTERM_AI_PROVIDER=anthropic, WINKTERM_AI_BASE_URL=https://api.anthropic.com/v1,
WINKTERM_AI_MODEL to the desired supported model, and WINKTERM_AI_API_KEY
 to a workspace-scoped developer API key (do not commit it). The adapter
uses bearer authentication, pinned anthropic-version 2023-06-01 and a
4096 output-token ceiling. It accepts text blocks only; extended thinking,
tools, organization-scoped keys requiring a workspace header and other
cloud platform authentication are not supported yet. No new dependencies.
CI and actual provider acceptance pending; one provider/model per process.

M2.2b passed run 46591694077. Multi-profile mode is enabled by setting
WINKTERM_AI_PROFILES_JSON instead of all four legacy WINKTERM_AI_* single
model variables (BASE_URL, MODEL, API_KEY, PROVIDER). Example:

```json
[{"provider":"openai","model":"local-model","base_url":"http://127.0.0.1:8080/v1","default":true},
 {"provider":"anthropic","model":"your-model-id","base_url":"https://api.anthropic.com/v1","api_key_env":"WINKTERM_AI_KEY_CLAUDE"}]
```

Set WINKTERM_AI_KEY_CLAUDE separately in private server configuration.
Do not commit keys. Up to 16 profiles, exactly one default, unique
canonical provider/model pairs (custom aliases OpenAI-compatible).
The existing admin PUT /api/ai/routes/chat selects a configured provider
and model on the next generation; missing explicit routes fail closed.
Other task modes (including ask) are reserved and require explicit routes
when implemented. All profiles share four generation slots. Changing a
Chat route may transmit the existing bounded conversation context to the
new provider; change only to an endpoint you trust with that history.
The profile list itself is startup configuration, not yet editable in UI;
API keys are not stored in SQLite. Full CI and actual provider acceptance
pending.

M2.2c.1 passed run 46593764733. GET /api/ai/models now returns authenticated
model inventory (provider/model/is_default only), enabled flag, and five
mode records with implemented, configured, effective and status fields.
Status is configuration validity, NOT a provider connectivity check. No
endpoint or credentials are returned and no inference is triggered.
Admin DELETE /api/ai/routes/{mode} explicitly removes a saved route; Chat
then uses the startup default (which may be a paid provider), other modes
remain unconfigured. This is idempotent and checked against the live
admin credential inside SQLite. PUT still permits staged unavailable
routes, which cannot generate until matched to a configured profile.
CI pending. Frontend settings and encrypted key persistence not yet added.

M2.2c.2 passed run 46594925307. M2.2d.1 introduces dedicated AI key
AES-256-GCM envelopes, additive SQLite storage and combined SSH/AI vault
startup verification and offline rotation/snapshot validation. Metadata
(provider, model, endpoint and UUID) is authenticated but not encrypted.
No runtime API or profile key reference yet; existing environment keys
remain unchanged. Older snapshots without the AI table are accepted by
updated maintenance tools; never run older maintenance binaries after
AI envelopes exist. CI pending.

M2.2d.1 passed run 46599413192. Profile specs may use
`"api_key_vault_id":"<canonical-uuid>"` instead of `api_key_env`.
This requires RBAC and the configured vault master key. Admin GET
/api/ai/keys returns only id/provider/model/status; PUT /api/ai/keys/{id}
accepts {"api_key":"..."} for a configured profile only; DELETE removes
stored keys including orphaned records. No plaintext response, no provider
probe on save. Vault keys resolve anew per generation; missing or deleted
key fails closed. An active request may finish with its prior credential.
Use HTTPS or trusted loopback for credential administration; do not log
request bodies. Startup profile changes still require restart. Inventory
reports routing validity, not live provider or key status. Run 46606857072
attempt 3 passed all six jobs.

M2.2d.3 adds `tests/ai_vault_live.py` to the existing Linux CI. It starts
and stops the actual backend using a temporary mixed vault and local mock
provider, exercises both backup formats and explicit recovery activation,
then rotates the original master key offline. Successful inference after
restart, restore and rotation must use the persisted AI key with no
environment API key or re-entry. Offline verification authenticates both
SSH and AI records; SSH metadata and separate existing SSH tests cover
regressions. The pre-rotation encrypted archive still needs the original
master key. External profile configuration and key-source files are not
included in backups. Lifecycle CI passed run 46635555650; no paid inference or external
network access is required.

M2.2e.1 introduces a backend-aware settings screen in the shared React UI.
Rust exposes the startup model inventory, explicit per-mode routes and
administrator-only vault key management using the existing APIs. It
does not retrieve plaintext keys or use the legacy Python settings API.
An unavailable model is shown as unavailable, not as connected. Editing
provider endpoints, startup default and running a provider probe remain
pending. Profile configuration still lives in WINKTERM_AI_PROFILES_JSON
or the legacy startup variables. Use HTTPS or local loopback for settings.
Browser CI pending.

### Managed model registry (M2.2e.2b.1, experimental)

Set `WINKTERM_AI_MANAGED=1` in the service configuration and unset
WINKTERM_AI_PROFILES_JSON and the four legacy single-model variables
(WINKTERM_AI_PROVIDER, WINKTERM_AI_MODEL, WINKTERM_AI_BASE_URL,
WINKTERM_AI_API_KEY). Configure RBAC and the existing vault master key.
Initial opt-in requires a restart; subsequent registry changes do not.
No automatic import from startup configuration occurs.

Administrator GET /api/ai/profiles returns {revision, profiles}. PUT
accepts the same shape and atomically replaces the registry if its
revision is current. Each profile has provider (openai, ollama, anthropic),
model, base_url, default, optional api_key_vault_id. An empty array
disables inference; otherwise exactly one default is required. Only
trusted administrators may select endpoints. Metadata is plaintext;
never embed secrets in URLs. The existing encrypted key API stores keys;
no plaintext key or environment-key reference is accepted by the registry.
Changing a bound endpoint/model requires a new UUID or explicit removal
of the obsolete key; removing profiles does not delete stored keys.
Existing routes may become unavailable; there is no automatic fallback.
In-flight requests may finish using the earlier selected configuration.
Changing endpoints/defaults may send subsequent conversation context to
another service.

Profiles are included in database snapshots; the mode flag and key-source
configuration are external. Review restored endpoints before recovery
activation. Do not downgrade to a binary unaware of managed profiles.
The backend fixture passed CI run 46791456571.

M2.2e.2b.1 passed CI run 46791456571. M2.2e.2b.2 adds a managed
profile editor in Rust Settings. After initial managed-mode opt-in,
administrators can add, edit and remove models, choose the default and
save metadata without restarting the service. Changes to a bound
endpoint/model receive a new vault UUID; enter the replacement key in
the encrypted key section after saving. Old keys remain until explicitly
deleted. Canceling the editor does not change the server. Startup-mode
profiles remain read-only. Browser fixture now uses managed mode; CI
validation for the editor passed run 46795292660.

M2.2e.2c extends the managed-registry loopback fixture to two independent
providers and vault keys. It exercises a live default switch, explicit
route override, missing key denial, removed route denial, restart, raw
and sealed backup restore with fresh administrator activation, and
master-key rotation. The expected provider request lists verify that
blocked requests do not fall back or cross credential boundaries.
CI validation of the extended fixture is pending. No external provider
or physical-device test is implied.

M2.2e.2c passed all six CI jobs in run 46797153534.
M2.3a.1 adds a standalone terminal-command proposal and one-shot approval
state machine. It does not execute commands or expose a new HTTP/WS
operation. Future integration must own one slot per authenticated socket,
bind the exact live terminal instance, invalidate on stop/disconnect or
mode/target/authorization changes, and recheck the live lease and target
immediately before dispatch. Tool output and command text are untrusted;
no approval or command content is persisted by this module. CI pending.

M2.3a.1 passed CI run 46806812708. M2.3a.2 adds an opt-in OpenAI-compatible
native function-calling round with one server-defined terminal_exec
proposal, 60-second deadline and 64 KiB response cap. This is a separate
non-streamed request, not the text Chat SSE protocol. It returns text or
an untrusted validated proposal, never executes or grants approval.
Native Ollama/Anthropic tool support and socket integration remain
pending; unsupported providers fail explicitly. Compatibility with
individual OpenAI-compatible servers has not been validated beyond the
loopback fixture. CI pending.

M2.3a.2 passed CI run 46819814814. M2.3a.3 adds a native Ollama
proposal round using /api/chat, stream=false, tools and object arguments.
The same 60-second/64 KiB bounded JSON transport is shared with OpenAI.
Only completed stop responses containing one validated proposal or plain
text are accepted. Models that emit mixed content, multiple tools or
omit the completion reason fail closed. Ordinary streaming Chat is
unchanged. No command execution, public route or automatic model pull.
Real Ollama models are not yet tested; CI run 46826702105 passed.

M2.3a.4 adds native Anthropic tool proposals using Messages API typed
content, input_schema and disabled parallel calls. Only a single completed
text or terminal_exec block is accepted; mixed blocks, thinking, server
tools and incomplete responses are rejected. All three adapters share
the bounded non-streaming proposal contract. This is not yet a
user-facing Craft/Ask mode or an execution path. Real provider tests and
CI validation for the Anthropic adapter remain pending.

M2.3a.4 passed CI run 46840766061. M2.3b.1 introduces the experimental
authenticated WS request {"type":"preview_tool","mode":"ask","conv_id":"preview-1","content":"..."}.
Only explicit Craft/Ask routes with ask policy can make a proposal request.
No stored chat history, terminal output, target identifier, or approval
credential is included. The terminal preview event is inert; no command
can execute. Existing text Chat and Python UI are unchanged, and mode
switches/implemented flags remain disabled until full integration.
CI pending.

M2.3b.1 passed run 46849946085. M2.3b.2 adds optional target to
preview_tool: {"type":"local","session_id":"..."} or
{"type":"ssh","session_id":"...","connection_id":"..."}.
Only an existing live local session (admin) or owned SSH session is
eligible. Tool approvals are bound to the exact weak terminal handle and
connection-owned context. tool_decision accepts only approval_id and
approved; the result approved_not_executed intentionally performs no
terminal write. Current route and managed registry revision are checked
again; prior route changes that have already been reverted are not tracked.
No terminal output is sent to a provider. CI and SSH integration tests
remain pending; the existing UI is unchanged.

M2.3b.2 passed CI run 46895947750. M2.3c.1 adds a standalone local
executor foundation for Linux/macOS. It consumes a one-shot approved
command and runs a separate /bin/sh process with null stdin, a cleared
environment and fixed system PATH, explicit server-selected absolute cwd,
30-second timeout and up to 32 KiB per output pipe. A shared executor
limits direct-child concurrency to two. It never types into an
interactive terminal, and it does not share that terminal's working
directory, environment or shell state. This is not a filesystem or
network sandbox; a command has the service account's permissions.
Timeout/error cleanup targets the direct child only. Descendant
containment, cancellation accounting, Windows support and integration
with live authorization must be completed before exposing execution.
The WebSocket still returns approved_not_executed; no new API or UI.
CI pending.

M2.3c.1 passed run 46899221918. M2.3c.2 adds Unix process-group
supervision and cancellation cleanup. Same-group children are signaled
before the leader is reaped, including after normal completion. A
supervisor retains capacity until direct-child wait completes even if the
caller drops its future. This is not a sandbox or complete descendant
containment: processes can escape the group, and runtime shutdown is
best effort. Windows and WebSocket execution are still disabled.
CI pending.

The waitid polling helper keeps native siginfo_t entirely within a
synchronous call; the async supervisor carries only its boolean result.
This preserves the Send bound without changing process-group cleanup.
The full Linux/macOS validation is still required.

Windows lifecycle foundation (M2.3c.3a): an unnamed Job Object with
KILL_ON_JOB_CLOSE and a creation-time PROC_THREAD_ATTRIBUTE_JOB_LIST.
No uncontained fallback is allowed. Requires Windows 10/Server 2016
or newer and an environment that permits nested jobs. The existing
Windows CI job exercises suspended fixture membership and cleanup.
The general Windows executor and WebSocket command dispatch remain
disabled until pipe inheritance, output, cancellation and authorization
are integrated. See Microsoft documentation:
https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects
and https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute .
CI pending.

### macOS CI runner policy

Routine PR validation uses `macos-15-intel`. For milestone/release
validation, add the PR label `macos-arm64` to select `macos-15` (ARM64),
and remove the label afterwards. Both labels reuse the same job and
native tests. Once the workflow exists on the default branch, manual
dispatch also offers the `macos_runner` choice. A runner architecture
and macOS 15 version check precedes the tests. Intel CI success is not
a substitute for native Apple Silicon validation. Infrastructure
retries are separate from test failures; no automatic retry service is
introduced. The workflow continues cancelling superseded runs using
its existing concurrency group.

M2.3c.3a and the Darwin fix passed CI 47013702478 (macOS Intel).
M2.3c.3b adds a standalone Windows local executor using the approved
command in an independent cmd.exe /D /S /V:OFF /C shell. The OS-selected
system directory and minimal Unicode environment replace inherited
service variables. Only three standard IO handles are admitted at
process creation; stdin closes immediately. Output is bounded raw
bytes, separate stdout/stderr, with actual numeric exit code.
The supervisor terminates remaining job members on completion,
timeout, output limit or caller cancellation. It retains its permit
until job accounting reports no active processes, except accounting
or termination errors where closing the job is a best-effort fallback.
Only ordinary absolute drive cwd is supported (not UNC). This is not
a sandbox, and unrelated inherited-handle behavior in other launchers
is not claimed to be isolated. WebSocket execution is still disabled.
Native Windows CI pending; Apple Silicon milestone acceptance pending.

CI 47018270748 passed all six jobs (macOS 15 Intel). The approval
protocol now defaults to preview_only and optionally accepts
scope=independent_local for existing local targets. Decisions must
echo the same scope; legacy decisions cannot elevate to execution.
LocalExecutor rejects preview-only grants. Approval notices expose
execution_available=false, and all socket approvals remain inert.
This is a protocol foundation only, not a newly enabled command
execution API. CI pending.

CI 47020732102 passed all six jobs. M2.3c.4b.1 accepts an optional
server-configured WINKTERM_AI_LOCAL_EXEC_CWD. It must identify an
existing absolute directory (ordinary drive path on Windows), and
requires AI configuration. Unset is disabled; empty is invalid.
Only targeted independent_local approval notices can expose
execution_cwd. The path is rechecked before consuming the approval.
This setting prepares the next milestone; execution_available
remains false and the WebSocket cannot execute any command yet.
A fixed starting directory is not containment: commands can access
other directories under the service account's permissions.

M2.3c.4b.2 activates independent local execution only when
WINKTERM_AI_LOCAL_EXEC_CWD is configured and the administrator's
targeted independent_local approval is echoed exactly. The
execution_available notice reflects that configuration. The initial
tool_approval_result status execution_started means process creation
succeeded, not successful command completion. Output arrives in
separate tool_execution_output events (stream stdout/stderr,
encoding base64, data), followed by tool_execution_result with
status completed/failed/invalidated/cancellation_requested and
nullable exit_code. Cancellation is a request, not proof of cleanup.
The result is not stored or sent to a model. One active command per
socket, two globally per runtime; stop or a new text request cancels
the active command, and a non-stop request must be retried.
Run only with a trusted dedicated service account and directory;
this is not a sandbox. Full E2E and UI integration remain pending.

The Linux live preview fixture also exercises enabled local execution
lifecycle, including exact-once side effects, separate outputs, nonzero
exit, denial/replay, cross-socket isolation, capacity, stop/disconnect,
route/target changes and administrator revocation. Delayed file
markers verify cancellation within the fixture observation window;
the mock provider receives only the expected prompts. CI pending.

M2.3d.1 adds a standalone independent SSH exec primitive on a verified,
authenticated transport. It consumes that transport, never injects
input into an interactive PTY, closes stdin, limits each output to
32 KiB and checks a 30-second deadline and cancellation predicate.
It is not exposed through WebSocket or the interactive SSH actor.
Transport closure on error/cancellation is not a remote kill guarantee;
libssh2 may return zero when the server does not supply exit status.
The existing loopback OpenSSH test covers this primitive. CI pending.

M2.3d.2 adds internal exclusive SSH actor execution on the existing
verified transport. No new credentials or PTY command injection.
The interactive terminal pauses while exec runs, up to the existing
30-second executor deadline; it resumes after a successful channel
close. Once exec has entered the SSH operation, any error/cancellation
closes the whole SSH actor rather than reusing a potentially ambiguous
libssh2 session. Remote process termination is not guaranteed.
One pending/active exec per actor, two per shared executor; requests
must enter within two seconds and consume the exact unexpired grant.
The new scope is internal only, and no WebSocket dispatch is enabled.
Loopback actor E2E is pending CI.

M2.3d.3 enables independent SSH execution only with
WINKTERM_AI_SSH_EXEC=1 and a configured AI runtime. Unset is disabled;
other values are invalid. Client scope independent_ssh requires an
existing owned SSH target and an exact echoed one-time approval.
An administrator cannot use another owner's SSH actor. The approval
notice describes the remote default directory, PTY pause and
possible connection closure. execution_queued acknowledges queue
admission, not remote process start. Results reuse the bounded
base64 output and result events; there is no model forwarding.
SSH and local execution have separate two-command global limits
and one active execution per chat socket. SSH errors may close the
terminal and yield cancellation or generic failure. CI pending;
full SSH WebSocket E2E and frontend integration remain outstanding.

The Linux CI now includes real SSH WebSocket lifecycle E2E using the
existing isolated loopback OpenSSH fixture and mock AI provider.
Checks cover opt-in, ownership, replay/denial, exact-once remote
side effect, isolated outputs and resumed PTY, cancellation,
disconnect, route invalidation and credential revocation.
Remote process termination is not asserted. CI pending.

M2.3e.1 adds the standalone result-analysis boundary: one completed result,
120-second in-memory lifetime, explicit consent and byte-range selection,
UTF-8 only, 8 KiB per selected stream and 32 KiB final prompt cap. Selected
data is JSON-quoted, not instructions; there is no automatic sharing or
history persistence. Socket/provider integration and CI verification are
pending. Output may contain sensitive data; selection is not redaction.

M2.3e.2 exposes explicit analyze_result on the original chat socket.
The selection object contains approval_id, question, optional stdout
and stderr byte ranges {start,end}, and consent=true. Only a previously
delivered completed result can be shared, once, within 120 seconds.
The original route and live target must still match. Other requests
discard retained results. Analysis uses the text-only provider adapter,
no tools/history; tool_analysis_start identifies provider/model and
tool_analysis_result returns completed text or a bounded failure,
cancellation or invalidation. The answer and reasoning share an 8 KiB
budget and a 60-second deadline. Results are not automatically forwarded.
Provider receipt/retention cannot be undone by local cancellation;
selected text may contain secrets. CI pending; full E2E/UI follow.

M2.3e.3 adds Linux WebSocket analysis E2E with actual local and
loopback OpenSSH command results, and a strict mock OpenAI-compatible
provider. The fixture checks the exact selected payload, no automatic
sharing, consent/ranges/replay/cross-socket isolation, route changes,
cancellation, bounded text-only responses and no history persistence.
The mock receives no tool definitions or unselected output. CI pending;
this is not live cloud inference or browser UI acceptance.

M2.3f.1 adds a typed frontend Rust tool protocol/state machine
(frontend/src/lib/rustToolProtocol.ts) and Node transport tests.
It validates explicit target/scope, approval identity, ordered bounded
base64 output, result lifetime and consent-based UTF-8 byte selection.
State is ephemeral; no history or localStorage integration. This is
the frontend protocol foundation only: existing React hook and UI
remain unchanged until the next milestone. CI pending.


### M2.3f.2 — Frontend socket integration
The shared React hook exposes separate Rust preview, decision, selected-output
analysis, clear and cancel operations on the authenticated chat socket. Tool
state is ephemeral and not part of conversation history. The socket-local
controller commits state before sending a request to prevent duplicate
decisions or output sharing during React batching. Active tool operations
block ordinary chat and conversation mutations. Cancellation closes the chat
socket to invalidate outstanding grants; reconnect is explicit and no remote
SSH process termination is guaranteed. UI controls and browser acceptance
remain pending in M2.3f.3.


### M2.3f.3 — Rust AI tool panel
The AI sidebar includes a separate command tool panel. Choose Ask/Craft and
request a preview; the default is targetless and cannot execute. A selected
local/SSH tab can request independent execution, subject to backend policy
and an explicit approval. The approval card displays the immutable command,
target, working directory or SSH notice and deadline. Completed results
show stdout/stderr and exit code. Select explicit UTF-8 byte ranges (end
exclusive), review the JSON payload and consent before asking the same AI
provider to analyze it. Tool results are ephemeral and never added to chat
history. Browser acceptance is pending; SSH execution remains opt-in.

Output analysis also supports highlighting text in the read-only stdout/stderr
view and applying that selection. Escaped control characters and Unicode
boundaries are mapped to original byte offsets; partial characters/escapes
are rejected. Selection changes require renewed consent.

The local browser acceptance passed CI 47084561749. The SSH browser fixture
uses the existing loopback OpenSSH server with a pinned host key and an
operator-owned terminal; it covers explicit denial, queued execution,
exact output, consent-gated partial analysis, and ephemeral history.
The real SSH browser path passed the Linux job in CI 47086185356;
production SSH execution is still disabled unless explicitly configured.

### M2.3f.5 — Personal-use setup and cancellation
Configure an AI profile and explicitly choose an Ask/Craft model route with
ask approval in the Rust AI settings. By default the tool panel only previews
commands. Local execution requires administrator access and an explicitly
configured absolute WINKTERM_AI_LOCAL_EXEC_CWD on the backend; this directory
is not a sandbox. Independent SSH execution requires WINKTERM_AI_SSH_EXEC=1
and an existing owned SSH terminal with a verified host key. Read the command
and target before approving. For output analysis, highlight only non-sensitive
text, review the exact outgoing JSON and explicitly consent. Cancel disconnects
the chat socket; use Reconnect to obtain a new ticket and choose a target again.
Cancellation does not guarantee remote process termination. A request already
sent to the model provider cannot be recalled. No production default changes.



CI 47089351770 passed all six jobs, including explicit lock release and SSH
approval cancellation/reconnect. In Rust AI settings, choose the Ask or
Craft model first, then explicitly select Require explicit approval in the
command proposal policy. Selecting or changing a model resets that policy
to Disabled. The setting authorizes proposals, not automatic execution.
Browser configuration acceptance for this final settings change is pending.
Reviewer and Codex account integration remain unimplemented.


### M2.4a.1 — Reviewer backend preview
POST /api/ai/reviewer accepts provider, model, question, material and
consent=true. It requires an authenticated operator or administrator,
an explicit reviewer model route with read_only policy, and a matching
expected provider/model. Only the submitted question and material are
sent to the selected provider; no terminal output or chat history is
automatically included. The question is limited to 2048 UTF-8 bytes and
material to 8192 bytes, with an additional encoded prompt limit. The
response is bounded completed text; errors are sanitized and responses
are no-store. The backend does not store review history or execute tools.
Frontend integration and CI verification remain pending.


### M2.4a.2 — Configure Reviewer in Rust AI settings
Backend CI 47098265044 passed. In Rust AI settings, choose an explicit
Reviewer model, then select Read-only review and confirm. Selecting or
changing the model resets the policy to Disabled. This only permits the
read-only task; it does not authorize execution or replace per-request
sharing consent. Non-administrators cannot change the route or policy.
The standalone Reviewer panel is still pending. No change to Python defaults.


### M2.4a.3 — Reviewer panel preview
Open Reviewer (read only) in the Rust AI sidebar. Paste only the intended
material, enter a question, inspect the displayed model and JSON, then
consent and start review. The panel does not access terminal output or
chat history. Input and results are ephemeral. Cancel aborts the local
request and discards the response; it cannot recall data already sent.
The initial panel and settings smoke tests passed CI 47101163372.

### M2.4a.4 — Configuration-bound review
GET /api/ai/models now returns reviewer_revision (a runtime epoch and
registry version, not a secret). POST /api/ai/reviewer additionally requires
that exact revision. Reopening or refreshing the panel loads it; registry
edits, including same-name endpoint edits, and backend restart invalidate
old consent. The browser also checks it before sending material. Changes
between observations that restore the same route are not detectable with
the current route schema. Cancellation discards local results, not data
already received by the provider. Full CI verification pending.


macOS cancellation follow-up: group cleanup now repeats signals and checks
that the pinned, unreaped leader is the sole exited member before reaping.
Verification is bounded; failure is reported rather than claimed as
successful cleanup. The regression gates the marker until after cleanup.
This is not a guarantee against descendants escaping the process group.
Reviewer acceptance passed Linux in CI 47103100264; full CI pending.


### M2.4b.1 — Codex CLI diagnostic (experimental)
All six jobs passed on 37c2743 (CI 47108024537). Codex integration uses
official local CLI authentication rather than private endpoint emulation.
The original implicit environment-inheriting diagnostic has been removed.
See M2.4b.4c below for explicit isolated diagnostic modes. It does not log in, install, read auth.json, open a web listener,
or invoke a model. Trust the selected executable; no remote path selection.
A failed login status is not proof of a particular reason. Windows requires
a native .exe, not a .cmd wrapper. The original direct-child probe was replaced by native supervisors. A bounded JSONL text-subset parser is included
for future work; not a sandbox and not wired into any model route.
Real CLI testing and execution isolation are pending. Do not enable
Codex for remote Chat/Reviewer users until the execution boundary is verified.


### M2.4b.2a — Offline Codex process boundary
CI 47109903065 passed. Unix tests now exercise fixed JSON CLI arguments,
stdin, minimal environment, a fresh private test root and the existing
group supervisor with synthetic processes. Output is capped at 32 KiB
per pipe. No actual Codex binary, credentials, or network inference
are needed for this fixture. Windows currently runs only the parser
and diagnostic unit tests; native agent process integration is pending.
The fixture is test-only; it is not a filesystem sandbox or a public
API. Real account/CLI interoperability remains a separate gate.


### M2.4b.2b — Windows native offline process fixture
CI 47111974513 passed. Windows tests now reuse the native CreateProcessW
and creation-time Job Object path, with fixed arguments and a tiny fixed
stdin prompt, a checked-in Rust fixture executable, explicit environment,
and isolated test directories. No cmd.exe wrapper is used for the Codex
fixture. The Windows CI step builds the fixture with rustc; no account
or network inference is used. This is test-only and directories inherit
host ACLs. It is not a credential store or filesystem sandbox. Real
Codex execution and Windows arbitrary stdin support are not enabled.

### M2.4b.4c — Explicit isolated login status
Use a trusted dedicated OS account or disposable VM. First create a fresh
private diagnostic directory using `codex-check --binary <absolute native executable> --offline-root <new absolute directory>`.
This executes only --version and creates HOME/CODEX_HOME/work/tmp. For an
existing private root with operator-managed CLI credentials, use
`codex-check --binary <absolute native executable> --login-root <existing absolute directory>`.
The command revalidates the root and all four directories, requires an empty
work directory, then runs fixed --version and login status commands using a
minimal environment, null stdin and the existing native process supervisor.
It reports credentials_present=true only for a successful CLI exit; other
numeric exit codes are unknown (null). It never prints raw login output or
reads auth.json itself. No environment-supplied API keys or access tokens
are inherited; the CLI may still access OS credentials or configuration.
No inference, login/logout, browser API or model registration. The old
implicit two-argument diagnostic now rejects the request. Directory checks
are not a sandbox and cannot exclude same-user races, privileged processes,
Unix ACLs or keychain access. Real account compatibility remains unverified.

### M2.4b.5 — Real upstream CLI compatibility
Version-only validation of official Codex CLI 0.173.0 passed on Linux x86_64,
macOS 15 Intel and Windows x86_64 (CI 47126489633). The next CI revision
also tests login status in a fresh private diagnostic root using disposable
file-mode configuration without credentials. A null credentials_present
means unconfirmed, not proof of logout. No real account, Apple Silicon,
model inference or complete OS isolation has been validated.
