# WinkTerm Rust rewrite — delivery roadmap

Branch: `rewrite/rust-backend-modernization`  
Source: `master` @ `5ce85168d6a04863193c9de872cdc2c601bbcdc4`  
Merge policy: **Draft PR until the intended personal-use feature set and platform validation are complete.**

## Personal-use delivery scope (2026-11-29)

This is a personal self-hosted tool, not an enterprise service. Keep the
existing SSH host-key checks, access keys, encrypted vault, bounded sessions,
SFTP safety and tests. Do not expand enterprise MFA, organizational RBAC,
compliance reporting, SBOM infrastructure, automatic disaster recovery or
central audit services. The built-in optional single-admin RBAC mode remains
available for the vault; no enterprise identity provider is required.

Remaining delivery sequence:

1. M1.20.6: lightweight dependency advisory report; address actionable
   runtime vulnerabilities without adding a separate scanning platform.
2. M1.20.7: practical frontend credential/transport checks, then stop the
   extended security-hardening track unless a concrete blocker appears.
3. M1.21: install/run and validate SSH, SFTP, terminal and vault on the
   intended personal devices. Automated tests do not replace hardware checks.
4. Resume M2 functional migration: AI Chat/Craft/Ask, configurable providers,
   Reviewer/Codex, user-approved terminal tools, VNC and existing UI parity.
5. M3: modernize the existing frontend as needed, build practical local
   Docker/native packages and Android compatibility, and document rollback.
   Do not require enterprise signing or SBOM gates for personal testing.

The original Python backend remains the fallback until the Rust version
actually meets the required feature set. The older milestone entries below
are historical; this scope takes precedence over their enterprise-style
future tasks. Do not expose the experimental terminal service directly to
the public Internet.

## Target architecture

React/xterm.js UI (Vite spike planned) + desktop/mobile shells
→ Rust Axum API + access-key auth + scoped WebSocket tickets
→ local PTY and SSH actor/session registry
→ SQLite WAL, approval engine and AI model provider adapters
→ VNC, SFTP, secure credential vault and native installers

The existing Python runtime is still the default. The Rust service uses an
isolated database, ports, Dockerfile and Compose stack.

## M0 — backend foundations (implemented and CI validated)

- [x] Rust Axum HTTP + local terminal and WebSocket protocol.
- [x] 30-second single-use WebSocket tickets scoped to session, terminal type
      and SSH connection ID.
- [x] Mandatory access keys, explicit Origin/CORS rules, no public key setup.
- [x] Bounded local PTY and SSH session resources, replay and worker queues.
- [x] SQLite WAL foundation, initial audit and per-task AI routing configuration.
- [x] Rust unit/API tests, React build and Docker release image CI.
- [ ] Per-user session ownership and role-based access control.
- [ ] Browser E2E, sequence-consistent PTY replay and memory/performance tests.

## M1 — SSH parity (in progress)

- [x] Probe SHA-256 host fingerprints without authenticating.
- [x] Confirm host keys independently; changed keys cannot overwrite pins.
- [x] Revalidate host keys before every Rust SSH authentication.
- [x] Native ssh2 password/key-file, Shell PTY and SFTP library primitives.
- [x] Dedicated SSH worker, bounded command queue, PTY resize and reconnect.
- [x] Authenticated SSH Session POST and scoped WebSocket connection.
- [x] Live loopback OpenSSH CI: host-key check, password, Shell, resize, SFTP.
- [x] Feature-flagged React Alpha form for key trust and SSH shell.
- [ ] Migrate the original saved-connection UI and secure its secrets.
- [ ] Implement full SFTP file transfers with path and size checks.
- [x] Support in-memory PEM private keys for HTTP SSH session startup and opt-in Alpha UI; no server-side key paths.
- [ ] Integrate OS keychain/vault and security-harden browser private-key handling before production.
- [ ] Handle session output backpressure/ordering with bounded snapshots.
- [ ] Test Windows/macOS PTY and real-world SSH server compatibility.

## M2 — security and functional parity

- [ ] Encrypted secret vault / OS credential store and reversible migrations.
- [ ] Per-user RBAC and per-tool permission policy with time-bound approvals.
- [ ] VNC, desktop integrations, tabs, file transfer and session event parity.
- [ ] AI Chat/Craft/Ask execution with streaming and trusted tool calls.
- [ ] Provider-specific model selection (OpenAI, Anthropic, Ollama, custom)
      plus Reviewer and Codex integration with supported auth methods.
- [ ] Audit/usage metrics and deployment rollback.

## M3 — frontend and delivery modernization

- [ ] Evaluate Vite + React + TS vs supported Next.js versions.
- [ ] Refresh ESLint/React/dependencies and complete API contract tests.
- [ ] Harden TLS/mixed-content policies for Android.
- [ ] Native Windows/macOS/Linux and Android packaging and smoke tests.
- [ ] Signed releases, SBOM, dependency and image security scanning.

## Current risk register

1. Rust Alpha is **not** a replacement for Python's complete AI, VNC,
   SFTP and saved connection APIs.
2. Reconnect replay is bounded but may duplicate bytes at attachment
   boundaries; UTF-8 chunking during replay remains imperfect.
3. One shared web access key has no per-user session ownership semantics.
4. SSH credentials are transient but still require TLS if sent remotely.
5. The legacy Python WebSocket retains permanent query-string key behavior.

Keep this project on its rewrite branch until the above items are addressed.

## Current incremental milestone — SSH credential and SFTP groundwork

- [x] Accept password or transient in-memory PEM private-key authentication via Rust HTTP SSH session startup.
- [x] Allow the opt-in React Alpha panel to load a chosen PEM key file without saving it to SQLite.
- [x] Add authenticated **read-only** SFTP directory listing with 200-entry limit, canonical home boundary and symlink escape checks.
- [x] Add disposable OpenSSH key-auth and SFTP path-traversal integration fixtures (CI outcome must be confirmed on latest commit).
- [ ] Complete secure SFTP upload/download with size controls, checksums and atomic updates.
- [ ] Replace browser-managed secrets with OS keychain / server-side encrypted vault and add per-user ACLs.

## SFTP transfer Alpha (current milestone)

- [x] 1 MiB bounded Base64 SFTP download with SHA-256 digest and browser integrity verification.
- [x] Exclusive-create upload with server-side checksum validation, 0600 mode and no intentional overwrite.
- [x] Path canonicalization within SFTP home plus traversal/symlink escape tests and OpenSSH roundtrip fixture.
- [ ] Atomic/resumable uploads with chunking, server-enforced quotas, race-resistant path authorization and per-user ACL.
- [ ] Browser E2E test for upload/download UI and larger cross-platform performance tests.

## M1.5 — Chunked SFTP prototype

- [x] 32 MiB file size and 256 KiB per-request chunks with bounded memory.
- [x] Staged remote temporary upload with session-scoped UUID and offset.
- [x] Per-chunk and whole-file SHA-256, duplicate-chunk idempotency.
- [x] Explicit no-OVERWRITE rename flag on SFTP finalization.
- [x] Authenticated cancellation, including expired-stage cleanup.
- [x] 256 KiB ranged downloads with size/mtime and SHA-256 checks.
- [x] Feature-gated React upload progress/resume/abort and ranged downloads.
- [x] SQLite-backed upload checkpoint restoration across Rust restarts.
- [x] SSH-authenticated checkpoint discovery after browser reload or lost Upload ID.
- [x] Remote chunk retry reconciliation when stage bytes landed before database acknowledgement.
- [x] Explicit authenticated cleanup of registered expired or missing remote stages.
- [ ] Recover unregistered remote staging files and implement safe garbage collection.
- [ ] Multi-user ACLs, cryptographic snapshot consistency, universal
      atomic no-clobber and remote path-race hardening.
- [ ] Streaming 100 MiB+ tests and real browser E2E coverage.


## M1.6 — SSH session capability hardening

- [x] Omit SSH connection capability from global session listing.
- [x] Require a live matching connection before minting a scoped WS ticket.
- [x] Require connection capability for SSH session deletion, while keeping
      local PTY close compatibility.
- [x] Protect against stale SSH connect/cancel races on session ID reuse.
- [x] Require fresh verified SSH authentication for SFTP progress queries.
- [ ] Distinct web identities and per-user role/ownership authorization.
- [ ] Revocation, browser E2E and robust credential vault integration.


## M1.6 integration checkpoint

- [x] Mint SSH connection IDs on the server using fresh random UUID v4
      instead of trusting user-supplied attachment capabilities.
- [x] Add live OpenSSH HTTP regression tests: creation, listing capability
      redaction, incorrect WebSocket ticket rejection, valid ticket issuance,
      missing close-capability refusal and capability-bound shutdown.


## M1.7 — Opt-in multi-user RBAC Alpha

- [x] Server-provisioned individual API token identities, SHA-256 digests,
      unique IDs and required admin; reject invalid/duplicate accounts.
- [x] Roles: admin, operator, viewer; legacy global key is rejected when
      the multi-user identity configuration is enabled.
- [x] SSH sessions retain creator identity in connecting and ready states.
- [x] Operators can issue scoped tickets, list and close their own remote
      SSH sessions; admin can oversee all sessions.
- [x] Restrict local PTYs to admin; allow operator SFTP with fresh SSH
      authentication and owner-scoped resumable upload checkpoints.
- [x] HTTP tests for cross-user SSH denial and role restrictions.
- [x] Add SQLite owner_id with idempotent legacy checkpoint migration.
- [x] Preserve ownership over backend restart and restrict status, listing,
      chunk writes, finish and abort to the authenticated user or admin.
- [x] Keep legacy checkpoints admin-only and require remote SSH credentials.
- [x] Exercise shared-remote-SSH cross-user denial in an OpenSSH E2E test.
- [ ] Add per-user remote filesystem isolation (separate SSH identities),
      quotas and owner-aware staging garbage collection.
- [ ] API-key lifecycle, rotation, revocation, login throttling,
      UI account management and authentication security review.
- [ ] Explicit per-user local PTY ownership and per-user rate limits.


## M1.8 — API Token rotation/revocation (Alpha)

- [x] Persist only replacement SHA-256 digests and revoked flags in a
      separate SQLite table; ensure repeated restart keeps status.
- [x] Re-evaluate every protected HTTP request against live token state
      and refuse original environment token after rotation.
- [x] Admin-only account listing without secrets, one-time replacement
      token response with no-store, and admin-guarded revoke.
- [x] Reject revocation of last active RBAC admin; allow re-rotation of
      revoked identities.
- [x] Bind WebSocket single-use tickets to exact issuing credential hash.
      Refuse ticket upgrades after rotation/revocation; revalidate active
      sockets every second.
- [x] Test role checks, old/new tokens, revocation, stale tickets and
      SQLite persistence.
- [x] Remove owner-bound connecting and ready SSH sessions, request
      actor shutdown and purge outstanding owner-bound WS tickets on
      both rotation and revocation.
- [x] Recheck original token digest before completing slow SSH handshakes.
- [x] Unit/API/OpenSSH tests ensure other accounts' sessions survive.
- [x] Cap each account to 3 concurrent SSH PTYs and 2 staged SFTP
      upload jobs, alongside existing global 8/4 limits.
- [ ] Guaranteed remote server-side process termination and
      cancellation of already in-flight SFTP requests on revocation.
- [ ] Self-service credential vault, token-expiration policy, per-user
      rate limits, MFA, audit retention and complete browser E2E.


## M1.10 — Revocation-aware SFTP operations

- [x] Request-scoped authorization lease binds original API token hash,
      authenticated owner and role to live SQLite token status.
- [x] Recheck before and between bounded SFTP reads/writes, remote
      stage creation, digest verification, rename and deletion.
- [x] Recheck authorization after blocking operations and refuse
      stale-key data or success responses.
- [x] Preserve checkpoints and forbid silent offset acknowledgement
      after partial writes; retain explicit administrator cleanup.
- [x] Add live OpenSSH tests for old-key denial, resumable uploads
      after rotation, revoked-user cleanup, and partial-write cancellation.
- [ ] Abort an individual libssh2 operation already blocked in the OS.
- [ ] Atomically coordinate revocation, database offsets and remote rename.
- [ ] Owner-aware remote orphan reconciliation and guarded cleanup.


## M1.11 — Opt-in encrypted SSH credential vault Alpha

- [x] AES-256-GCM authenticated envelopes for SSH passwords and
      PEM private keys with random nonce and metadata-bound AAD.
- [x] Separate 32-byte binary master-key file with Unix permission
      checks and fail-closed startup; vault disabled by default.
- [x] Save only encrypted secret payloads to SQLite; return only
      metadata from HTTP, with owner-only save/list/delete APIs.
- [x] Enforce a 12-credential limit per WinkTerm user.
- [x] Use a saved `credential_id` when creating SSH terminal
      sessions, while rejecting mixed inline credentials.
- [x] Include crypto, SQLite persistence, HTTP ownership and
      live OpenSSH integration tests.
- [x] Saved credential references for every SFTP route, including
      per-chunk status/list/finish/abort and ranged/full file transfers.
- [x] Enforce owner and remote-target binding; reject mixed inline
      secrets or disabled vaults before attempting remote SSH.
- [x] Test all SFTP routes for foreign UUID denial and verify full
      saved-credential SFTP lifecycle on a real OpenSSH fixture.
- [x] React credential manager and browser E2E (M1.13).
- [x] Native Keychain/Secret Service/Credential Manager read-only integration (M1.14).
- [ ] Master-key rotation and robust recovery/backup workflow.


## M1.12 — Saved credentials in SFTP APIs

- [x] Single shared credential resolver for all ten SFTP endpoints.
- [x] Preserve backwards-compatible inline password/PEM behavior.
- [x] Never allow a foreign vault entry or mixing reference and
      raw authentication data; enforce exact host/port/username.
- [x] Continue token-lease revocation checks and SSH pinned-host checks.
- [x] API isolation tests and live OpenSSH transfer/continuation tests.
- [x] Saved-credential selector, create/delete forms and explicit
      secret-handling UX in experimental React frontend.
- [ ] Ensure server-side access audit, rate limits and full client E2E
      before production use.


## M1.13 — Experimental React credential manager

- [x] Explicit opt-in listing, creation, selection and confirmed deletion of saved credentials.
- [x] Use saved IDs for terminal and all SFTP operations without raw authentication fields.
- [x] Reset transfer view and re-probe host keys when changing saved targets.
- [x] Display vault availability, limits and generic authorization/validation failures.
- [x] Verify remote authentication through the existing SFTP list or SSH session API.
- [x] Add request-boundary regression tests for host trust, exact target binding,
      authentication exclusivity and configured/actual API transport agreement.
- [x] Request-boundary regression gate passed in GitHub Actions.
- [x] Browser E2E with real Rust backend and disposable OpenSSH fixture passed (CI 46179251732).
- [ ] Native secret-store support and master-key lifecycle (M1.14/M1.15).


## M1.14 — Native master-key sources (server-side)

- [x] Explicit, mutually exclusive key-file and macOS Keychain configuration.
- [x] Read-only macOS Keychain lookup with an explicit item account and keychain path;
      no implicit creation, replacement, fallback or secret command arguments during lookup.
- [x] Reject invalid key material and fail startup if any existing encrypted record cannot authenticate.
- [x] Add isolated macOS Keychain CI fixture and configuration/encoding regressions.
- [x] macOS Keychain and existing Linux CI passed (run 46179951154).
- [x] Linux Secret Service read-only provider, explicit account and session bus;
      no implicit fallback, provisioning or new Rust dependency.
- [x] Isolated Linux D-Bus/GNOME Keyring CI fixture and missing/malformed item tests.
- [x] Linux Secret Service and all existing CI gates passed (run 46180396717).
- [x] Windows Credential Manager read-only Win32 generic credential provider.
- [x] Strict UTF-16LE hex decoder, unique target and mutually exclusive configuration.
- [x] Windows runner check and disposable session-only native credential tests.
- [x] Fix Windows-only ssh2 in-memory PEM feature selection after CI 46217402607 (E0599).
- [x] Windows native-store and all platform regression gates passed (run 46217764239).
- [ ] Exercise real Windows SSH password and PEM sessions (no private-key file fallback).
- [ ] Native-store provisioning, migration/rotation, recovery and real deployment validation.


## M1.15 — Offline vault master-key rotation

- [x] Explicit CLI-only verify and rotation with independently provisioned key sources.
- [x] Cooperative OS-level database lock held by the server and maintenance CLI.
- [x] Verify all existing records, reject wrong/same keys and empty unverifiable vaults.
- [x] Atomic SQLite IMMEDIATE transaction, FULL synchronous mode, fresh nonces,
      metadata preserved, post-write authentication and audit record in the transaction.
- [x] Regression tests for owner/PEM/password persistence, injected SQL failure,
      corrupted records, empty vault and lock contention.
- [x] Initial rotation unit tests and all six CI jobs passed (run 46218978267).
- [x] Process-level CLI/real server lock contention, wrong-key rejection,
      forced server exit, successful rotation and unchanged key-file tests.
- [x] Deterministic test-only child process termination after the first
      actual rotation update; verify original ciphertext and audit rollback.
- [x] Cross-platform process/crash E2E passed in all six CI jobs (run 46219958050).
- [ ] Safe backup/restore workflow and recovery runbook (M1.16).
- [ ] Native secret provisioning, Windows file ACLs and multi-process legacy migration.


## M1.16 — Verified offline backup and restore

- [x] Consistent standalone SQLite snapshot using VACUUM INTO, including committed WAL data.
- [x] Verify schema version, SQLite integrity and all saved SSH envelopes with the original key.
- [x] Private staging directory, file sync and no-overwrite publication; reject existing SQLite sidecars.
- [x] Restore only to a new database path; no automatic key copying or source mutation.
- [x] CLI regression tests for WAL, wrong key, corrupt/incompatible snapshots and existing targets.
- [x] Backup/restore CLI tests passed on Linux, macOS and Windows (run 46220451284).
- [x] Full static browser and cross-platform regression CI passed (run 46221345573).
- [x] Use production static frontend export instead of Next.js dev/HMR in browser CI.
- [x] Explicit runtime backend override for the separate loopback API and
      verify authenticated identity/role before interacting with the UI
      (run 46220907501 exposed the production same-origin routing conflict).
- [ ] Extend backup authenticity, recovery runbook, interrupted snapshot and storage-failure tests.


## M1.16.2 — Authenticated encrypted backup archive

- [x] Dedicated, independently configured backup key; reject current vault key reuse.
- [x] Versioned AES-256-GCM archive (WINKBK01), random nonce and authenticated header/length.
- [x] Bounded 64 MiB one-shot encryption and full authentication before SQLite parsing.
- [x] Offline encrypted backup, verify and restore commands with no-replace publication.
- [x] CLI tests for wrong/missing/same keys, modified header/nonce/ciphertext/tag,
      truncation, trailing bytes, repeated nonce generation and existing destination.
- [x] Encrypted backup cross-platform and full browser CI passed (run 46222035495).
- [ ] Interrupted archive tests and recovery runbook.
- [ ] Windows ACL enforcement, rollback/revocation review and secure staging review.


## M1.16.3 — Recovery authorization quarantine

- [x] Mark raw and encrypted restores pending before publication; block normal server startup.
- [x] Explicit offline activation with one new RBAC admin and independently provisioned fresh token.
- [x] Revoke known historical identities, discard old token overrides, host pins and SFTP checkpoints atomically.
- [x] Preserve encrypted credentials, ownership, historical audit and original backup bytes.
- [x] CLI regression tests for startup rejection, snapshot identity/token reuse, reset and one-time activation.
- [x] Recovery quarantine and all six CI jobs passed (run 46222495986).
- [ ] Crash/staging cleanup, Windows ACL hardening and deployment recovery drill.


## M1.16.4 — Minimize plaintext archive staging

- [x] SQLite Backup API into a bounded in-memory database, including committed WAL pages.
- [x] Authenticate and verify the archive image in memory before SQLite parsing or restore output.
- [x] Encrypted backup stages ciphertext only; encrypted verification stages no SQLite file.
- [x] Keep WINKBK01 format compatible and retain atomic quarantined restore publication.
- [x] WAL and memory snapshot regression tests; enable existing rusqlite backup/serialize features.
- [x] Memory snapshot and all six CI jobs passed (run 46223400532).
- [ ] Interrupted archive publication tests and Windows ACL protection (M1.16.5).


## M1.16.5 — Private Windows staging and archive interruption

- [x] Create protected user/SYSTEM-only Windows staging ACL at directory creation.
- [x] Verify inherited file DACL before writing and publishing; fail closed.
- [x] Kill test-only child after authenticated archive staging, before publication; verify no partial output, encrypted-only orphan, OS lock release and successful retry.
- [x] Windows staging and interrupted backup passed all six CI jobs (run 46224422655).
- [ ] Existing Windows key-file/live DB ACL checks and trusted destination-parent protection.


## M1.16.6 — Interrupted restore and disaster recovery procedure

- [x] Kill a test-only child after authenticated recovery staging and quarantine, before final publication.
- [x] Verify staged DB permission policy, pending marker, source archive immutability, lock release and successful quarantined retry.
- [x] Test a destination collision after preflight: no overwrite and normal-error staging cleanup.
- [x] Publish a recovery runbook covering key separation, interruption, reauthorization and rollback.
- [ ] Confirm cross-platform CI; actual deployment drill remains pending.
- [ ] Existing Windows key-file/live DB ACL and destination-parent policy hardening.


## M1.16.7 — Windows live storage and key ACL policy

- [x] M1.16.6 restore interruption and all six CI jobs passed (run 46225130851).
- [x] Require protected inheritable user/SYSTEM-only DACL for Windows storage parent; reject final reparse points and untrusted owners.
- [x] Validate opened key/lock handle DACL and existing database/WAL/SHM/journal before opening; recheck after server database initialization.
- [x] Add Windows-only new private-directory CLI; no automatic ACL mutation of existing storage.
- [x] Test broad parent and key DACL and unsafe hard-linked WAL refusal with disposable fixtures.
- [x] Windows live storage ACL and full regression CI passed (run 46226043346).
- [ ] Actual deployment and ancestor-path trust remain separate.


## M1.17.1 — Bounded pre-authentication request admission

- [x] TCP peer IP and aggregate fixed 60-second windows; separate login, auth-status, WebSocket upgrade and general API budgets.
- [x] Enforce before JSON extraction and credential lookup; 429 with Retry-After and no-store.
- [x] Bound each category to 1024 peer entries; expire counters without evicting active peers; normalize IPv4-mapped IPv6.
- [x] Ignore untrusted proxy forwarding headers; missing ConnectInfo shares one fallback bucket; preserve health checks and CORS.
- [x] Deterministic counter and middleware regression tests.
- [x] Pre-authentication admission and all six CI jobs passed (run 46226848609).


## M1.17.2 — Authenticated identity request quotas

- [x] Separate per-account SSH handshake/session (30/min), SFTP (240/min), and ticket issuance (60/min) attempt budgets.
- [x] Resolve only live authenticated identities before body extraction; account ID survives IP and token changes; preserve handler RBAC and leases.
- [x] Bounded identity map; no quota entries for invalid/revoked tokens; CORS exposes Retry-After.
- [x] Deterministic counters and real router tests, including token rotation and IP switching.
- [x] Identity quotas and all six CI jobs passed (run 46227464979).


## M1.17.3 — Pending WebSocket ticket admission

- [x] Cap outstanding tickets at eight per authenticated owner, 256 global, under one mutex; keep existing 30-second single-use TTL and per-minute issuance quota.
- [x] Reclaim expired/consumed/purged tickets without evicting live capabilities; reject capacity with 429 and calculated Retry-After.
- [x] No-store ticket responses, post-issue live digest check, discard known-stale capability; retain upgrade authorization checks.
- [x] Owner/global capacity, expiry, token/scope independence, concurrent issuance and real router 429 tests.
- [x] Pending ticket limits and all six CI jobs passed (run 46227859038).


## M1.17.4 — Blocking SSH/SFTP work concurrency

- [x] Shared no-wait budget of eight blocking jobs globally, two per authenticated account, across host probes/trust, session creation and all SFTP operations.
- [x] Move RAII permit into actual blocking closure; release on completion/error/panic, not HTTP future cancellation.
- [x] Cancel abandoned exact SSH reservations and stop an unpublished actor when its last handle drops.
- [x] Unit tests for global/user capacity, cancellation, panic, exact reservation and handler 429 before network I/O.
- [x] Blocking work concurrency and all six CI jobs passed (run 46228355037).


## M1.18.1 — Terminal lifecycle reclamation

- [x] Sweep local PTYs and SSH sessions every 30 seconds; reclaim dead sessions and detached-idle sessions after 30-minute grace.
- [x] Protect held live session handles including upgrades; refresh grace on lookup and periodic observation; preserve connecting SSH reservations.
- [x] Poll local child exit, kill/reap removed local shells outside registry lock, stop removed SSH actors; filter dead session listings.
- [x] Run one non-overlapping blocking maintenance worker and stop task on server exit.
- [x] Deterministic clock, remote registry and Unix local PTY tests.
- [x] Terminal reclamation and all six CI jobs passed (run 46229464540).
- [ ] Actual deployment tests remain.


## M1.18.2 — Expired upload retirement and bounded cleanup backlog

- [x] Release active quota for expired, unheld upload sessions during sweep or admission; never wait on a busy upload lock.
- [x] Retain expired checkpoint and authenticated abort flow without contacting remote hosts in background.
- [x] Keep active limits 4 global / 2 per owner; separate total retained limits 16 global / 4 per owner, fail closed if cleanup backlog is full.
- [x] Restore expired/active classification on startup; avoid subtracting wall-clock age from monotonic clock.
- [x] Test busy-work protection, expiry, owner visibility, persistence and quota recovery after metadata removal.
- [x] SFTP retirement and all six CI jobs passed (run 46229788944).
- [ ] Actual remote orphan cleanup remains separate.


## M1.18.3 — WebSocket lifecycle admission and heartbeat

- [x] Reserve authenticated socket capacity before terminal acquisition (4 per owner, 32 globally); RAII release on upgrade failure, cancellation or socket exit.
- [x] Ping every 20 seconds, require matching random nonce Pong within 15 seconds; one outstanding heartbeat; preserve live token checks.
- [x] Bound individual socket sends to 5 seconds, frame/message to 64 KiB, write buffer to 512 KiB; abandon timed-out sink.
- [x] Deterministic capacity/heartbeat tests and stalled sink/cancellation regression.
- [x] WebSocket lifecycle and all six CI jobs passed (run 46230205445).
- [ ] Slow-peer network stress and blocking local PTY I/O hardening remain.


## M1.19.1 — Real WebSocket admission and heartbeat regression

- [x] Run a disposable Rust server on loopback with nine fixture admins and one real local PTY.
- [x] Real HTTP upgrade admission: four per owner, 32 globally, 429/Retry-After, rejected ticket single-use, no unwanted PTY creation.
- [x] Raw masked WebSocket control frames: matching nonce Pong across two heartbeats, wrong Pong timeout, abrupt TCP close and permit reuse.
- [x] Bound test deadlines and terminate fixture; standard-library Python, no added runtime dependency.
- [x] Real WebSocket admission and heartbeat and all six CI jobs passed (run 46230559270).
- [ ] Real slow-reader backpressure and cross-platform PTY integration remain.


## M1.19.2 — Bounded local PTY input worker

- [x] Move local writes/resizes to a dedicated FIFO worker; enqueue without waiting, bound input to 16 KiB and 16 queued operations per PTY.
- [x] Revalidate exact live credential and attachment lifetime before executing queued input; discard stale operations.
- [x] Retain worker-group capacity until both threads and terminal handle exit; cap 16 groups including closed-but-blocked workers.
- [x] Nonblocking child lock polling and worker failure liveness; deterministic queue/revocation/slot tests and real local shell command regression.
- [x] Bounded PTY input and all six CI jobs passed (run 46231147286).


## M1.19.3 — Local PTY creation and child supervision

- [x] Route local PTY acquisition/spawn through existing bounded blocking admission; check exact credential and cancellation before/after spawn.
- [x] Reserve exact local creation slot, release registry mutex before OS spawn, reject concurrent same-ID creation and prevent late publication after close.
- [x] Dedicated child supervisor polls exit, kills and waits outside Tokio; close/Drop signal only; retain worker group capacity through child supervisor exit.
- [x] Test stale reservation isolation and real cancelled creation cleanup on Unix.
- [x] PTY creation and supervision and all six CI jobs passed (run 46231571215).


## M1.19.4a — Cross-registry session ID admission

- [x] Serialize HTTP SSH and local PTY reservations with a short shared namespace mutex; OS spawn, handshake and authorization checks stay outside the mutex.
- [x] Preserve exact creation guards; pending local IDs exclude SSH, and pending SSH IDs exclude local creation.
- [x] Serialize close routing with admission; SSH capability-bearing deletes never fall back to local close, operators never close local PTYs.
- [x] Tests for both reservation orderings, unrelated ID progress and real router stale-capability rejection.
- [x] Cross-registry session admission and all six CI jobs passed (run 46232020595).


## M1.19.4b — Real slow-reader backpressure regression

- [x] Separate disposable loopback backend; constrained TCP receive buffer, no post-upgrade reads, finite paced 32 MiB PTY output.
- [x] Require an actual socket send deadline log and reclaimed owner slot before first heartbeat; reject excess slots and prove healthy PTY remains responsive.
- [x] Use unique output markers to avoid old replay/echo passing command assertions; no new dependencies.
- [x] Slow-reader regression and all six CI jobs passed (run 46232477455); measured recovery 5.69 s, wrong-Pong expiry 15.00 s.


## M1.19.5 — Linux resource baseline

- [x] Measure disposable debug server using Linux /proc, 16 real local PTYs and 32 WebSockets across eight admins; phases baseline/opening/loaded idle/interactive/recovery.
- [x] Report CPU time and one-core utilization, RSS, thread and FD samples, median/p95/max HTTP and terminal latency; no secrets in report.
- [x] Assert bounded descriptor/thread growth and post-close recovery, upload JSON artifact even on failure if generated.
- [x] All six CI jobs passed (run 46233182497): debug baseline RSS 15292 KiB, sampled peak 21628 KiB, recovery 17028 KiB; threads 6/54/6, FDs 14/94/14; loaded-idle CPU 1.67% of one core; terminal median 3.260 ms, p95 3.546 ms; ticket+upgrade median 10.664 ms, p95 30.262 ms.


## M1.19.6 — Paired Debug/Release resource comparison

- [x] Build optimized release binary with existing Cargo release profile; run identical 16-PTY/32-socket benchmark in the same Linux job.
- [x] Identify binaries by profile, byte size and SHA-256; compare matched successful reports and emit absolute/percentage changes without division by zero.
- [x] Upload both raw reports and comparison JSON; preserve structural resource recovery gates and 14-day retention.
- [x] Paired comparison and all six CI jobs passed (run 46233661516): debug/release binary 81660328/5914288 bytes, peak RSS 21224/15768 KiB, loaded-idle CPU 1.67/1.00% of one core; both recovered threads 54→6 and FDs 94→14.


## M1.20.1 — Strict restored-database authorization

- [x] Treat existing activated recovery marker as permanent explicit-token mode; pending/malformed markers fail closed.
- [x] Forbid legacy or vault-disabled recovery startup and require an explicitly active configured admin.
- [x] No configured-token fallback in restored mode; account status and last-admin protection use the same effective-token policy.
- [x] Explicit admin rotation enables configured accounts; real CLI/startup and live auth regression tests for stale/unknown identities and missing keys.
- [x] Strict recovery authorization and all six CI jobs passed (run 46234592254).


## M1.20.2 — Transactional administrator token mutations

- [x] Verify exact administrator ID and original credential digest inside the same SQLite immediate transaction as rotation/revocation and final-admin protection.
- [x] Share effective RBAC digest resolution with live authentication; ambiguous effective digests fail closed, reject rotation collisions with configured or retained digests.
- [x] Regression tests for stale/incorrect actor, self-rotation, mutual concurrent revocation, duplicate and ambiguous tokens.
- [x] Transactional token mutation and all six CI jobs passed (run 46235392298).


## M1.20.3a — SSH actor input authorization

- [x] Preserve per-attachment authorization on each queued input/resize; avoid merging unrelated input into one unauthenticated byte buffer.
- [x] Recheck the exact live digest and attachment flag before each actual nonblocking write/resize attempt, including EAGAIN and partial-write retries; discard unstarted stale input, close actor on stale in-flight input.
- [x] Bound queue to 16 operations of at most 16 KiB plus one in-flight command; FIFO, read servicing, no new dependencies.
- [x] Tests for queue saturation, independent leases, revocation before execution and during retry, actual SQLite token rotation.
- [x] SSH actor authorization and all six CI jobs passed (run 46236072554).


## M1.20.3b — Credential-generation resource cleanup

- [x] Return displaced effective digest from committed token mutation; bind HTTP SSH reservations/ready slots and purge tickets by exact owner/digest.
- [x] Recheck live credential and exact reservation around handshake, authentication and shell creation; final publication recheck closes only the original connection.
- [x] Test delayed cleanup with newer generation, other owner, ready/pending slots, and displaced digest across successive rotations.
- [x] CI run 46236889110 passed five jobs, but two Linux security API fixtures used unbound trusted-library reservations; update fixtures to bind actual credential digests without weakening cleanup assertions, and verify rotate/reuse/revoke across generations.
- [x] Corrected generation-bound fixtures and all six CI jobs passed (run 46237447537).


## M1.20.4a — Bounded asynchronous authorization reads

- [x] Offload async HTTP/WS live credential reads to independent per-store blocking budget (64 admitted queries, two-second waiter deadline, no admission queue).
- [x] Keep permits in actual blocking closures; no token cache or fallback on overload. Middleware returns 503 rather than bypass identity admission.
- [x] Route initial and follow-up authorization, SFTP lease checks and WebSocket heartbeat checks through the async path; dedicated SSH/PTY workers retain synchronous checks.
- [x] Test cancellation, live rotation and actual SQLite mutex contention against a current-thread runtime and health endpoint.
- [x] Bounded asynchronous authorization and all six CI jobs passed (run 46238353796).


## M1.20.4b.1 — Bounded administrator storage operations

- [x] Separate eight-permit storage budget; offload account listing and token mutation, with no false write timeout.
- [x] Keep exact-generation cleanup in the same blocking worker as committed rotation/revocation, even when its HTTP waiter is cancelled.
- [x] Test cancellation retaining admission capacity, actual committed revocation and ticket cleanup; account listing rechecks original credential before and after query.
- [x] Administrator storage isolation and all six CI jobs passed (run 46239072517).


## M1.20.4b.2 — Vault and AI route storage isolation

- [x] Offload credential CRUD, saved credential decryption for SSH/SFTP, and AI route reads/writes to bounded storage jobs; check original lease around reads/decryption.
- [x] Check exact credential inside immediate SQLite transactions for vault create/delete and AI route writes; retain trusted storage-only helpers.
- [x] Test stale lease after token rotation cannot create/delete credentials or update model routes; fresh lease succeeds.
- [x] Vault and AI route storage isolation and all six CI jobs passed (run 46240495063).


## M1.20.4c — Host-key pin transaction and SQLite contention

- [x] Verify original operator lease around SSH probe and before response; check original admin lease around trust handshake and inside immediate host-pin transaction.
- [x] Preserve immutable host pins and atomic audit row; stale requests cannot add or change trust.
- [x] Explicit two-second SQLite busy timeout; real second-connection write contention test checks no partial pin/audit and successful retry.
- [x] Review Store mutex order: startup vault -> database, runtime capture vault state first, transaction lease checks use existing connection without reacquiring locks.
- [x] Host-key pin transaction and SQLite contention tests; all six CI jobs passed (run 46241287568).


## M1.20.5a — Upload publication and stale handles

- [x] Count pending reservations against capacity but hide them until remote exclusive creation and checkpoint persistence complete.
- [x] Revalidate exact published handle under upload mutex for list/status/write/finish/abort; reject stale queued operations after removal and recheck credentials before SSH.
- [x] Mark successful remote rename/unlink as cleanup-only in memory before deleting the checkpoint; authenticated retry abort removes metadata only, and retirement releases active quota.
- [x] Test pending visibility/capacity, deterministic stale handle after removal and cleanup-only state.
- [x] Upload publication and stale handle regression tests; all six CI jobs passed (run 46242566878).


## M1.20.5b — Durable terminal intent

- [x] Migrate upload checkpoints with a constrained terminal_intent column; existing rows default to active.
- [x] Commit terminal intent before remote rename/unlink, reject further advancement and restoration as active; authenticated abort of uncertain records removes metadata only.
- [x] Test registry restart, intent persistence, offset rejection, quota retirement and failed intent before remote mutation.
- [x] Durable terminal intent and all six CI jobs passed (run 46243416494).


## M1.20.5c — Real SFTP terminal crash recovery

- [x] Linux opt-in test executes real OpenSSH finish/abort in a subprocess; observation immediately before/after rename/unlink, after committed intent and before metadata removal.
- [x] SIGKILL each of four phases, reopen on-disk SQLite, deny write/finish, verify remote contents and metadata-only abort preserves a recreated stage and any published destination.
- [x] All four real SIGKILL cases passed in Linux CI run 46244179976; five of six jobs passed. Secret Service dependency installation failed on transient Ubuntu mirror errors (HTTP 503 / socket wait).
- [x] Bound package download retries and preserve mandatory Secret Service validation.
- [x] All six CI jobs passed after retry improvement (run 46244807356).


## M1.20.5d.1 — Strict SFTP path handling

- [x] Treat remote paths as POSIX text rather than native OS path components; reject drive/colon ambiguity, bound depth to 32, disallow directory and file symlinks even inside home.
- [x] Check regular-file handle and path attributes around opens; require explicit missing destination; compare metadata after reads and direct uploads.
- [x] Remove unsafe automatic path-based unlink on failed direct upload or staging initialization; leave partial/orphan files for manual inspection.
- [x] Real OpenSSH fixtures for in-home directory/file links, downloads, range and uploads.
- [x] Strict SFTP paths and all six CI jobs passed (run 46245622953).


## M1.20.5d.2 — Reserved staging namespace and terminal rechecks

- [x] Reject reserved staging prefix (ASCII case-insensitive) at every public path component, hide staging entries from listing, bound listing scan even when filtering entries.
- [x] Compare stage attributes after final checksum and after durable intent before rename/unlink; deny visible substitution, retain cleanup-only intent.
- [x] Real OpenSSH tests for namespace isolation and deterministic stage replacement at finish/abort observation points.
- [x] Reserved staging namespace and terminal rechecks: all six CI jobs passed (run 46247929548). Equal-attribute replacement, shared remote accounts, final syscall TOCTOU and orphan cleanup remain unsupported security boundaries.


## M1.20.6a.1 — Build input pinning and lock bootstrap

- [x] Pin the seven direct Rust CI action references to the exact commits recorded in successful run 46247929548; disable checkout credential persistence.
- [x] Pin native CI Rust toolchain to the tested 1.100.1 and Docker base images to the two digests recorded in the same successful run (Docker compiler remains 1.99).
- [x] Export CI-generated Cargo.lock with SHA-256 and lossless JSON lines for one-time bootstrap; initial Linux tests and clippy use --locked.
- [x] All six CI jobs passed with pinned inputs (run 46251606714).


## M1.20.6a.2 — Commit and enforce Cargo.lock

- [x] Reconstruct exact Cargo-generated lock from successful run 46251606714; independently verify SHA-256 6e87b4ecc23faed4ca4350498a549e83a0be4432b6ac7ee6bab12f0bb30f19d8 (160 package records).
- [x] Commit backend-rust/Cargo.lock, remove one-time log export, require --locked for every Rust workflow check/test/clippy/build/tree and Docker release build.
- [x] All six CI jobs passed with the shared lock (run 46253422663).


## M1.20.6b — Lightweight personal-use advisory review

- [x] Add a standard-library OSV query for locked Rust crate versions and npm's built-in runtime dependency audit in existing CI. Reports are non-blocking but visible, and scan failures are distinct from clean reports.
- [x] Document reduced personal-use scope and resume functional parity after practical frontend/platform checks.
- [x] Reviewed run 46254483329: six functional jobs passed, but OSV flagged bundled SQLite (RUSTSEC-2026-0459) and npm audit reported seven vulnerable package entries including Axios and Next.js. Reports exited nonzero despite continue-on-error.
- [x] Add temporary isolated candidate resolution for rusqlite 0.41 and Axios 1.21.1 plus targeted npm transitive updates. Preserve current manifests and lockfiles until generated candidates are reviewed.
- [x] Restore both CI-generated candidate locks from run 46255246003 and verify their exact SHA-256 checksums; commit rusqlite 0.41.1 / libsqlite3-sys 0.39.1, Axios 1.21.1 and selected npm transitives, with matching manifests. Remove temporary candidate steps.
- [x] Locked CI run 46256906430 passed all six jobs after the rusqlite compatibility fix. OSV reported zero matches across 161 locked crate versions; npm still reported two affected package entries (Next.js and PostCSS). Next.js major upgrade belongs to M3; static export only in the interim.


### M1.20.6b — rusqlite 0.41 compatibility

- [x] Run 46256472762: frontend passed; npm audit reduced from seven affected package entries to two (Next.js and PostCSS). Five Rust jobs failed to compile because rusqlite removed DatabaseName and u64 FromSql.
- [x] Use MAIN_DB and explicit checked conversion from SQLite INTEGER; reject negative/noninteger values and overflow when persisting checkpoint fields. Add regression test.
- [x] Full CI passed and OSV reported zero matches (run 46256906430).


## M1.20.7 — Practical frontend security closeout

- [x] Review existing Rust SSH credential request boundaries, HTTPS/loopback guard, trusted host and saved reference matching. Existing unit tests and browser E2E pass. AI Markdown uses ReactMarkdown without raw HTML support.
- [x] Remove terminal payload, raw WebSocket URL, close-reason and URL-bearing exception diagnostics; keep counters and generic errors only.
- [x] Validate native backend selection as an HTTP(S) origin without embedded credentials/query/fragment/path and clear the prior stored Access Key before switching/reloading.
- [x] Add small regression tests for URL validation, key clearing order and log source guards. Preserve existing Python compatibility; legacy access-key storage and query-based auth remain until the Rust feature migration replaces those paths.
- [x] All six CI jobs passed (run 46283508438). Close the extended security-hardening track; remaining framework upgrade belongs to M3.


## M1.21 — Personal-use platform smoke tests

- [x] Add lightweight native PTY WebSocket smoke mode to the existing Linux test harness, and run it on macOS, Windows and the actual built Docker image in existing CI jobs. No additional workflow.
- [x] Check unauthorized listing rejection, one-use tickets, shell input/output, resize request followed by continued input/output, and explicit session removal.
- [x] First runtime smoke run 46285878182: Linux core, Linux vault and frontend passed; macOS initial PTY round trip passed but post-resize command timed out; Windows server exited before readiness; Docker shell disconnected after upgrade.
- [x] Correct the double-escaped resize fixture (actual ESC byte 27), assert real Unix dimensions using stty, initialize a protected Windows database directory through the existing CLI, and configure the container's non-root terminal account with /bin/sh instead of nologin. Add bounded fixture failure diagnostics.
- [x] Run 46321385427: five of six jobs passed. macOS and Docker both proved real 30-row x 100-column PTY dimensions. Windows private directory, server startup, auth and WebSocket upgrade passed; first shell command timed out.
- [x] Adapt raw Windows WebSocket fixture to wait for cmd prompt, answer ConPTY cursor-position queries, strip common VT controls when matching output, and verify arithmetic output absent from command echo. Report byte counts and query counts on timeout, not terminal content.
- [x] All six jobs passed in run 46322226262, including Windows command/resize/close. Windows resize remains a continued-I/O smoke check; runner tests are not personal-device acceptance.
- [ ] Keep a short manual acceptance checklist for real devices; proceed with M2 migration after automated baseline, with manual acceptance still required before merge.


## M2.1a — Text chat protocol foundation

- [x] Add transport-independent typed requests/events matching the existing React text chat wire format, bounded prompt/output and generation-ID isolation, with four unit tests.
- [x] Run 46383986365 passed all six jobs. The module is not yet exposed over HTTP/WebSocket and performs no model calls. Unsupported tool modes and model switches fail explicitly.
- [ ] Next: OpenAI-compatible HTTP/SSE adapter, then authenticated chat transport and frontend integration; keep Python fallback. No enterprise agent framework required.


## M2.1b.1 — OpenAI-compatible SSE decoding and HTTP dependency candidate

- [x] Add incremental SSE byte decoding with split UTF-8, CRLF, multiline data, reasoning, text, usage, finish reason and DONE; distinguish truncated model output from an interrupted stream. Reject unsupported tool calls and malformed/error events. Five unit tests.
- [x] Resolve reqwest 0.12 with rustls TLS, JSON and streaming in a disposable CI directory seeded with the current lock. Export the exact candidate lock with SHA-256 and JSON lines. The checked-in manifest and lock remain unchanged.
- [ ] Verify CI and review the candidate dependency delta; commit the verified lock and actual HTTP adapter with mock-provider tests. No live paid model or API key required. SSE decoder is not wired to a network client yet.


## M2.1b.2 — OpenAI-compatible HTTP adapter

- [x] Run 46394418142 passed six jobs, including SSE tests and HTTP dependency candidate. Reconstruct 56,215-byte candidate lock, verify SHA-256 7f465c69ebe4b339f112b7953f2cba605aa0d5a4a7ee910b6115f19ac4a03c5f, review 230 package records (no original version removed). Adopt reqwest 0.12.28 and exact candidate lock; remove disposable resolution step.
- [x] Add server-configured HTTP(S) adapter, optional bearer key, no redirects/proxies, bounded deadlines, content-type and status checks, incremental SSE events and consumer cancellation. Four unit/integration tests with loopback mock providers; no paid keys required.
- [x] Full locked CI passed (run 46426714121). Adapter remains single-prompt and not exposed as a public API; cancellation of the upstream model itself depends on provider disconnect behavior. Next: authenticated WebSocket and chat history integration.


## M2.1c.1 — Opt-in authenticated chat transport

- [x] Server-controlled AI base URL/model/key, disabled unless configured. Reuse one-use identity-bound tickets with a separate fixed chat scope, Origin and live credential checks, heartbeat and bounded sends. Four global active generations, 16 queued events per generation, one generation per socket; abort local HTTP future on stop, disconnect or failure.
- [x] Async HTTP event delivery and typed text/reasoning/usage/stop/error events. No automatic tools or user-selected provider URL. Add runtime and scope tests.
- [x] Full CI passed (run 46430921133). The current protocol is single-prompt, not original full AI parity.


## M2.1c.2 — Live chat WebSocket E2E

- [x] Add a disposable loopback backend and HTTP mock LLM using standard-library Python; verify operator ticket, viewer denial, Origin rejection, terminal/chat scope separation, ticket replay, Chinese text/reasoning/usage/end, truncated HTTP stream, sanitized upstream error, stop/restart isolation and live revocation with pending-ticket denial. A separate admin remains usable. Existing Linux workflow runs the test with a hard deadline.
- [ ] CI verification. No paid credentials or actual LLM required. This tests local stop semantics, not remote model compute cancellation. Frontend and conversation history remain next.

- [x] Run 46441808814: five jobs passed; Linux E2E failed at fixture import because the helper named http shadowed the standard-library http package before class definition. Alias the helper as api_request at all three sites and add a CI import/class smoke check. No runtime inference was exercised by that failed step.
- [ ] Re-run full E2E; later Linux steps were skipped in the failed run. Do not advance until passing.


## M2.1c.3a — Bounded multi-turn context

- [x] Run 46445024107 passed all six jobs, including live chat authentication, SSE, incomplete/error handling, stop/restart and revocation E2E.
- [x] Add socket-local conversation history: 16 conversation IDs, 16 completed turns per conversation, 128 KiB UTF-8 text context per conversation including current prompt. Trim oldest whole turns; if the newest turn alone exceeds the budget, clear that conversation context instead of storing a partial answer. Never include reasoning or cancelled/failed turns. Delete conversation supported; disconnect loses context by design.
- [x] Send validated alternating user/assistant messages to the configured HTTP model. Three history unit tests and extended E2E verify follow-up payload, separate IDs/sockets, deletion and cancelled/failed-turn exclusion.
- [ ] Full CI; persistent owner-scoped SQLite history and React integration remain next. No migration of legacy Python data yet.


## M2.1c.3b — Durable owner-scoped chat history

- [x] Run 46537419743 passed all six jobs including multi-turn live E2E.
- [x] Add SQLite chat history rows keyed by authenticated owner and conversation ID, with bounded JSON of complete turns and an atomic revision comparison. Reserve an empty row before inference; concurrent deletion/recreation or another completed generation rejects stale writes. Use existing live credential check inside Immediate transactions and bounded blocking storage pool. No provider inference while holding DB lock.
- [x] Retain existing 16 conversations per owner, 16 turns per conversation, 128 KiB content budget. Empty reservations from failed/cancelled requests count until deleted. Text is plaintext SQLite data protected by existing filesystem permissions, not Vault encryption; backups may contain it. No automatic tools or reasoning stored.
- [x] Add owner/revision/rotation tests and extend live E2E to restore context on a second socket. Full CI and process-restart verification pending; list/read/title REST APIs and React integration remain next.


## M2.1c.3c — History REST compatibility

- [x] Run 46539030831 passed all six jobs, including durable context on another socket.
- [x] Add owner-scoped list/read/title/delete routes, no-store responses, bounded title validation and additive SQLite title/update-time migration. Reuse legacy conversation list shape; historical usage counters are zero until persisted, and individual message timestamps are not yet stored. Rename does not change inference revision; unknown titles cannot create rows.
- [x] Extend live E2E for REST ownership (including admin isolation), title limits, idempotent delete, actual process restart with same database, persisted content/title and revoked identity denial. CI pending. React ticket integration and UI controls next.


## M2.1c.3d — React text chat integration

- [x] Run 46541039816 passed all six jobs including real backend restart/history REST E2E.
- [x] Detect Rust/Python health explicitly; Rust restores history before connecting and obtains a separate one-use chat ticket from the configured API origin. No permanent query key fallback for Rust. Add transport boundary tests. Retain legacy Python transport only after verified legacy health.
- [x] Rust text-only UI with manual title/delete REST calls, generated conversation IDs, no concurrent prompt queue, no legacy automatic titles/suggestions/settings or tool/model mode switches. Unknown context limit is not fabricated. Local partial messages may disappear on reconnect because only complete turns are stored. Existing trusted LAN HTTP policy retained.
- [ ] Full CI, browser E2E and actual model acceptance; no claim of full Python AI feature parity.


## M2.1c.3e — Real browser chat E2E

- [x] Run 46550676896 passed all six jobs, including frontend transport boundary tests, typecheck and static build.
- [x] Reuse Puppeteer, the existing static export, Rust binary and loopback Python mock provider in the Linux workflow. Add isolated temporary DB, disposable RBAC credentials, and separate teardown. Test real ticket URL (no permanent key), text/reasoning, multi-turn request context, rename, stop/restart, reload, delete, admin isolation and viewer denial; no paid inference or new packages.
- [ ] Verify browser E2E and full CI. Actual personal model and device acceptance remain pending. No new workflow.

- [x] Run 46555712632 passed five jobs; Linux browser E2E timed out waiting for the first rendered answer after connection/model readiness. Logs do not identify the exact cause. Fix Rust text rendering to capture immutable per-event snapshots, use unique message IDs and authoritative end text without stale markdown blocks; bind the initiating conversation ID once and handle send exceptions. Add real composer and outbound frame checks, plus sanitized frame-type/count/status diagnostics on failure. Do not relax the answer assertion. Re-run required.

- [x] Run 46566868478 passed five jobs. New diagnostics establish that Rust chat connected and received mode/model events, but the input remained six characters and no outbound chat frame was emitted. The shared layout was still attempting unsupported legacy session SSE with a permanent query key and repeated bottom-right reconnect toasts that may cover the send control. Probe backend health without credentials and open legacy SSE only for positively identified Python, with abort on unmount and no cached identity on reconnect. Rust disables this unsupported path; leave existing Python stream behavior otherwise intact. Browser test now checks actual hit target, tests mouse and keyboard submit separately, asserts no legacy session SSE in Rust, and reports only safe obstruction categories/counts. Exact overlay cause not yet confirmed; CI pending.


## M2.2a — Native Ollama text provider

- [x] Run 46585653661 passed all six jobs including browser chat mouse/keyboard, multi-turn, title, stop, reload, deletion and owner/role isolation. M2.1 automated text chat acceptance complete.
- [x] Shared provider dispatch and HTTP transport policy; default OpenAI-compatible remains unchanged (including llama.cpp-compatible services). Add opt-in WINKTERM_AI_PROVIDER=ollama with native /api/chat NDJSON, optional bearer credentials, text/thinking/usage/finish, bounded stream and sanitized errors. Reject tool/image payloads. No new dependencies. Protocol reference https://docs.ollama.com/api/chat and https://docs.ollama.com/api/streaming.
- [x] Add decoder, real mock HTTP, cancellation, validation and provider selection tests; fix SSE multiline separator boundary with regression test.
- [ ] Full CI; native provider WebSocket E2E and actual Ollama acceptance still pending. Anthropic and selectable persisted provider/model profiles next. One configured provider/model per backend process for now.


## M2.2b — Native Anthropic text provider

- [x] Run 46589002874 passed all six jobs including Ollama decoder/mock HTTP tests and existing OpenAI-compatible browser regression.
- [x] Add explicit anthropic provider to the common dispatch, native /v1/messages SSE, server-only workspace-scoped developer key via bearer auth, pinned API version 2023-06-01, fixed max_tokens=4096. Text only: ordered content block validation, cached input plus uncached input usage, cumulative output usage, end_turn/stop_sequence vs truncated stop reasons, required message_stop. Reject tools/thinking/signatures and unexpected event types; no signed thinking state is stored. Reuse existing HTTPS/loopback/no-redirect/timeout policy. Official references: https://platform.claude.com/docs/en/build-with-claude/streaming and https://platform.claude.com/docs/en/api/versioning.
- [x] Add five decoder/transport/mock HTTP tests and extend provider selection test. No new dependencies or workflows.
- [ ] Full CI, provider-specific WebSocket E2E and real Anthropic account acceptance pending. Workspace header for organization-scoped keys, configurable output limits, thinking and tools remain future work. Multi-profile configuration/routing next.


## M2.2c.1 — Configured model profiles and live Chat route

- [x] Run 46591694077 passed all six jobs including native Anthropic decoder/mock HTTP tests.
- [x] Add opt-in WINKTERM_AI_PROFILES_JSON: up to 16 server-configured provider/model pairs, exactly one explicit default, dedicated WINKTERM_AI_KEY_* environment references (no inline secrets), reject duplicate canonical pairs, invalid profiles and mixed legacy configuration. Legacy single-model env remains supported. Existing ai_routes metadata selects a matching profile per generation; a missing explicit route fails closed instead of switching models. Only unconfigured Chat uses default; other modes require explicit routes. Ask becomes a valid reserved route. One global generation semaphore remains shared across providers.
- [x] Add registry validation tests and real two-endpoint WebSocket E2E for route changes, separate keys and no fallback. Config changes require process restart; database route changes apply to next generation. If admin changes a route, prior completed chat history may be sent to the newly configured provider; no automatic retry/fallback. No new dependencies.
- [ ] Full CI. Sanitized model inventory API, encrypted API-key persistence, frontend settings and non-chat modes remain pending. Existing route metadata that does not match a configured model must be corrected before use.


## M2.2c.2 — Sanitized model inventory and route reset

- [x] Run 46593764733 passed all six jobs including live two-endpoint routing and no implicit fallback.
- [x] Add authenticated GET /api/ai/models: enabled flag, canonical provider/model/default metadata and five task-mode states (default/configured/unavailable/unconfigured/disabled), configured/effective route and implemented flag. No endpoint, key, key-env name or network probe. Viewer read access, live lease recheck, bounded storage worker, no-store response. Only Chat implemented; configuration status does not imply provider connectivity.
- [x] Add admin-only idempotent DELETE /api/ai/routes/{mode}, transactionally authorized using existing lease and audit. Explicit Chat reset selects the configured startup default; other modes become unconfigured. Preserve existing PUT route staging even for unavailable models, displayed as unavailable; inference fails closed. Reject control/outer whitespace in new model route names.
- [x] Add metadata/redaction/disabled-state tests and extend real multi-endpoint E2E for role checks, status transitions and explicit reset. No new dependencies or workflows. Full CI pending. Encrypted provider key persistence and frontend settings next.


## M2.2d.1 — AI credential envelope and maintenance foundation

- [x] Run 46594925307 passed all six jobs including model inventory, explicit route reset and role checks.
- [x] Add dedicated AES-256-GCM AI key envelope, domain-separated AAD binding UUID, canonical provider, exact endpoint and model. Limit keys to 1–4096 visible ASCII bytes; HTTPS or numeric loopback only. Add bounded additive SQLite table, startup verification and combined SSH/AI offline verification and atomic rotation. Older snapshots without the table remain compatible; never use older maintenance binaries after storing AI keys.
- [x] Add envelope tamper/cross-domain/wrong-key tests, mixed-vault rotation rollback, startup verification, AI-only vault and old-schema compatibility tests. Existing backup/restore validation now verifies AI envelopes via the shared verifier. No new dependencies/workflow. Full CI pending.
- [ ] Add transactional admin write/delete API, safe profile-key references and actual restart/inference/backup restore E2E. No runtime writes or key retrieval endpoint exposed yet. Environment-configured keys still work unchanged. Metadata is plaintext; no downgrade after AI keys are stored.


## M2.2d.2 — Admin key API and per-generation vault resolution

- [x] Run 46599413192 passed all six jobs including mixed-vault rotation and rollback.
- [x] Add explicit api_key_vault_id UUID to server-owned profiles (mutually exclusive with environment key); require RBAC and enabled vault. Admin-only GET /api/ai/keys (metadata/status only), PUT and DELETE /api/ai/keys/{id}. Writes match exact configured profile, authenticated transaction, 16-record limit; no client-selected endpoint or plaintext response. Orphan/conflict state shown; deletion permits cleanup. Per-generation vault key lookup with live lease, no fallback to environment key, no cached vault client across generations. Active requests may finish using their already-resolved key. No inference probe on save.
- [x] Extend stale-lease tests and live multi-profile WebSocket E2E for missing/deleted key denial, admin authorization, key save and actual mock inference. Run 46606857072 attempt 3 passed all six jobs. UI not yet exposed. Model inventory remains route validity, not credential readiness; admin key status is separate. Use HTTPS or trusted local transport for credential administration.

## M2.2d.3 — Live mixed-vault maintenance lifecycle

- [x] Add Linux process-level loopback fixture: store one AI key and one SSH password via the authenticated HTTP APIs; restart without re-entering the AI key and complete real WebSocket inference.
- [x] Exercise raw SQLite and encrypted archive backup, verify, restore to fresh paths, reject server startup before recovery activation, then activate with a new administrator and infer without resaving the key. Check old account denial and authenticate both credential envelopes with offline verification.
- [x] Rotate the original mixed vault offline; verify that the old key is rejected, the replacement key authenticates both records, SSH metadata survives and AI inference succeeds without resaving credentials. Confirm the pre-rotation encrypted archive remains unchanged and verifiable with its original keys.
- [x] Run 46635555650 passed all six jobs on commit 3a1ae6152c0bd81ed374a3d0423f6cf0a407126e, including the lifecycle fixture and macOS 15 Keychain. SSH connection regression remains covered by the existing isolated OpenSSH/browser tests; the new lifecycle fixture checks SSH envelope authentication and metadata, not a new remote login. Real external provider and personal-device validation remain outstanding.

## M2.2e.1 — Rust model routing and vault settings UI

- [x] Detect the backend before mounting settings; retain the Python settings panel unchanged. Fail closed on unknown backend.
- [x] Show configured model inventory, startup default, five routes, effective model, configured/unavailable status and implemented flag. Admin can select a configured model or reset a route; preserve existing approval policy, default to deny. Warn before changing Chat routing because conversation context may be transmitted to the newly selected provider.
- [x] Admin vault key metadata and write/delete controls; no plaintext read, no local storage, no orphan replacement, confirm deletion. Require HTTPS or loopback and the original backend/identity for credential operations. Viewer/operator get read-only routing inventory. Key status is not a connection test.
- [x] Extend existing real-browser Chat CI with route save/reset, password entry, delete/restore, read-only viewer. No new workflow or dependencies.
- [x] Run 46640587625 passed all six jobs including browser settings E2E and macOS 15. Runtime provider/endpoint/model CRUD, default editing and explicit connectivity probe require new backend support (M2.2e.2). Profiles remain startup-configured; no unsupported Python settings API calls from the Rust panel.

## M2.2e.2a — Explicit model connectivity probe

- [x] Add admin-only POST /api/ai/models/probe selecting an exact existing provider/model pair, never a request-supplied URL. Resolve the configured credential through the existing vault path, share the generation semaphore, bound inference to 15 seconds, require nonempty text and completed stream, and return generic status without provider response or conversation persistence.
- [x] Add explicit UI confirmation (possible provider cost) and browser fixture success/role denial checks.
- [x] Run 46642326088 passed all six jobs including explicit connectivity probe.

## M2.2e.2b.1 — Opt-in persistent managed AI registry (backend)

- [x] Add WINKTERM_AI_MANAGED=1, mutually exclusive with startup AI configuration and requiring the existing RBAC/vault. Empty registry disables inference, with no implicit fallback.
- [x] Add bounded SQLite metadata-only registry, revision-checked atomic replace via administrator GET/PUT /api/ai/profiles. No raw or environment keys in profile payloads. Validate providers, endpoints, unique provider/model and explicit default; reject reuse of stored key UUID for changed metadata. Removing profiles does not delete keys.
- [x] Read managed registry for each new generation, inventory, key operation and probe. In-flight requests may finish using prior configuration. Only trusted administrators may configure endpoints; changing endpoints/defaults can change the destination of subsequent conversation context.
- [x] Add loopback test for persistent configuration, revision conflicts, role checks, key rebind rejection, inference and restart.
- [x] Run 46791456571 passed all six jobs including the managed registry loopback lifecycle. Startup-mode migration remains manual. No new dependencies or workflows.

## M2.2e.2b.2 — Managed model editor (React)

- [x] Administrator-only editor with Provider, Model ID, Endpoint, optional vault reference and explicit default selection. Startup configuration remains read-only. No implicit save or provider call.
- [x] Validate local drafts, require confirmation before replacing the registry, preserve unchanged key bindings, allocate a new UUID when bound metadata changes, and leave removed keys for explicit cleanup.
- [x] Reuse existing key management and probe actions. Never place API keys in profile drafts.
- [x] Extend existing browser fixture to managed mode, including draft isolation, create, edit, default change, remove, reload and viewer denial.
- [x] Run 46795292660 passed all six jobs after correcting the Puppeteer collection assertion on reload.

## M2.2e.2c — Managed model lifecycle acceptance

- [x] Extend process-level fixture with separate loopback providers and keys: default change on an open socket, explicit override, missing key denial, removed route denial, explicit reset and restart.
- [x] Exercise raw and sealed backup/restore with recovery quarantine and fresh administrator activation; compare registry revision, route and key status, then infer through each provider. Verify original vault rotation and reject old key.
- [x] Assert exact successful provider request lists; blocked requests never reach either provider. Update recovery and backend documentation.
- [x] Run 46797153534 passed all six jobs including managed routing, recovery and rotation. Real external provider and personal-device checks remain outstanding.

## M2.3a.1 — Terminal tool proposal and approval foundation

- [x] Add a strict, bounded terminal command proposal schema. Only a single-line command is accepted; provider-supplied target/identity/approval fields and unknown tools are rejected. Command validation is not a shell safety classifier.
- [x] Add a connection-owned single pending approval slot with random one-use ID, 60-second monotonic expiration, generation/conversation/owner binding and server-selected terminal instance binding. Require ask policy and explicit approve; deny/read_only never authorize command execution. Mismatched IDs and contexts do not consume another valid approval.
- [x] Add cancellation and replay/expiry/mismatch/invalid payload tests. Approval decisions only return the exact approved proposal; no PTY or shell side effects, no network or persistence.
- [x] Run 46806812708 passed all six jobs after fixing UUID wire serialization.

## M2.3a.2 — OpenAI-compatible tool proposal adapter

- [x] Add separate opt-in, non-streaming native function-calling request with a server-owned terminal_exec schema, one command argument, tool_choice auto and parallel calls disabled. Ordinary Chat remains streaming text-only.
- [x] Limit response to 64 KiB and request to 60 seconds; reuse existing transport and credentials. Parse exactly one completed assistant choice, either text or one supported tool call. Reject incomplete/multiple/legacy/refused calls and unknown arguments, including target and approval fields; use canonical CommandProposal validation.
- [x] Add parser and loopback HTTP tests, including oversized chunked body. ModelClient dispatch rejects unsupported native providers instead of falling back.
- [x] Run 46819814814 passed all six jobs. No execution or public endpoint in this step.

## M2.3a.3 — Native Ollama tool proposal adapter

- [x] Add opt-in non-streamed POST /api/chat with the same server-owned schema, using native object arguments (not OpenAI JSON-string arguments).
- [x] Require done=true and done_reason=stop; accept one terminal_exec proposal or plain text. Reject multiple/unknown tools, nonzero tool index, malformed/duplicate/unknown argument fields, mixed text/tool content and incomplete responses. Reuse command validation.
- [x] Reuse bounded JSON transport (60 seconds, 64 KiB) across OpenAI-compatible and Ollama; preserve existing text-only streaming. No unsupported parallel/tool_choice options sent to Ollama.
- [x] Add parser and loopback HTTP tests. Reference: https://docs.ollama.com/capabilities/tool-calling and https://docs.ollama.com/api/chat.
- [x] Run 46826702105 passed all six jobs after fixing image metadata borrowing. Actual Ollama server/model compatibility remains untested.

## M2.3a.4 — Native Anthropic tool proposal adapter

- [x] Add opt-in non-streamed Messages API round with server-owned input_schema, max_tokens=4096 and tool_choice auto with disable_parallel_tool_use=true. Preserve existing bearer/version headers and bounded JSON transport (60 seconds, 64 KiB).
- [x] Parse a completed assistant message with exactly one text or tool_use block. Require matching stop reason, validate tool ID and typed object arguments, reject mixed/multiple blocks, unknown tools, server tools, thinking, duplicate arguments, and incomplete responses.
- [x] Reuse canonical CommandProposal validation; provider IDs do not grant approval. Add parser and loopback HTTP tests. Reference: https://platform.claude.com/docs/en/agents-and-tools/tool-use/parallel-tool-use and https://platform.claude.com/docs/en/api/http/messages.
- [x] Run 46840766061 passed all six jobs; actual provider compatibility remains untested.

## M2.3b.1 — Explicit Craft/Ask proposal preview over WebSocket

- [x] Add opt-in preview_tool request with mode, conv_id and content only; use explicit Craft/Ask route and ask policy, no fallback to Chat, share generation capacity, preserve authenticated operator lease and cancellation. Send only supplied prompt, not history or terminal content.
- [x] Return distinct tool_preview_start/tool_preview/tool_preview_text events. No approval ID, target selection, terminal mutation or history writes; ordinary Chat and disabled legacy mode switches remain unchanged. Inventory implemented flags stay false until full integration.
- [x] Add strict protocol tests and process-level loopback routing/denial/cancellation tests.
- [x] Run 46849946085 passed all six jobs.

## M2.3b.2 — Bound terminal proposal and inert approval events

- [x] Accept optional explicit client-selected target for preview_tool (local session or SSH session/connection). Existing unbound preview remains inert. Resolve existing live handles only; local requires admin, SSH requires exact owner even for admin. Bind weak handle identity and per-binding UUID; never spawn or retain idle PTYs.
- [x] Issue tool_approval with exact target, command and 60-second one-use approval ID; tool_decision consumes it with live lease, current route/managed revision and same-handle checks. Stop/new request/disconnect/expiry invalidate outstanding approval. No command dispatch; approval returns approved_not_executed.
- [x] Extend existing process fixture with local target denial, missing target, approve/deny, replay, route invalidation, stop and same-ID replacement. No new workflow.
- [x] Run 46895947750 passed all six jobs after fixing extended WebSocket test frame encoding. SSH target integration test remains pending. Route equality checks current state, not historical changes.

## M2.3c.1 — Independent local command executor foundation

- [x] Add standalone Unix local executor that consumes an ApprovedCommand, checks the original context/policy/deadline and caller preflight, accepts only a server-selected absolute working directory, and runs /bin/sh -c without writing to an existing PTY.
- [x] Clear inherited environment; fixed system PATH, null stdin, separate piped stdout/stderr with 32 KiB each, 30-second execution budget, at most two concurrent direct children per shared executor. Collect actual exit status and bounded byte output.
- [x] Kill/reap the direct child on timeout or pipe error; kill_on_drop is a best-effort direct-child fallback on future cancellation. Add isolated Unix tests and run them on existing macOS 15 job. Non-Unix returns unsupported.
- [x] Run 46899221918 passed all six jobs. Execution remains disconnected from WebSocket.

## M2.3c.2 — Unix process-group supervision

- [x] Start each approved shell in a fresh process group, observe leader termination without reaping via waitid/WNOWAIT, signal same-group descendants before reaping even on successful completion, and retain the capacity permit in a separate supervisor on caller cancellation.
- [x] Add cancellation and background-child marker tests; preserve existing timeout/output/authorization tests on Linux and macOS 15.
- [ ] CI pending. This is not hostile-code containment: setsid/setpgid descendants may escape, signal failure and runtime termination are not full containment, and Windows remains unsupported. Do not wire execution to the WebSocket until live dispatch checks and explicit independent-shell semantics are implemented.

CI 46931316939 passed five jobs, including Linux, after the Send fix; macOS failed group cleanup. Commit 34fe4de adds a Darwin-only zombie group verification, pending CI. Older attempt 46919145714 is still reported queued; no direct cancellation or dispatch API is available from this development connection.

## M2.3c.3a — Windows job object foundation

- [x] Add an unnamed, non-inheritable kill-on-close Job Object with RAII ownership, explicit termination and active process accounting.
- [x] Add a lifetime-bound, aligned STARTUPINFOEX attribute list for creation-time JOB_LIST association; no fallback to an uncontained running child. Windows 10/Server 2016 or newer required.
- [x] Add Windows-only fixture tests for creation-time membership, terminating a suspended fixture, closing the job handle and preserving the actual exit code on normal execution. Run in the existing Windows CI job.
- [ ] CI pending. General command launching, controlled environment/cwd, inherited pipe handle allowlist, output collection, cancellation supervision and WebSocket execution are not connected. The Windows module is a lifecycle building block, not a sandbox.

## CI policy — macOS 15 daily Intel, opt-in native ARM64

- Use `macos-15-intel` for routine PR CI to reduce exposure to ARM64 runner allocation delays. The existing macOS job ID/check name and every Keychain, vault CLI, local executor and PTY test remain unchanged.
- For milestone or release validation, apply the PR label `macos-arm64` to select native `macos-15`; remove it to return to Intel. Label changes trigger the same workflow. Create the label in the repository UI if it does not yet exist. Do not merge solely to enable manual dispatch.
- When the workflow is present on the default branch, the manual Run workflow input `macos_runner` also selects Intel or ARM64. A successful Intel job does not establish ARM64 compatibility.
- Keep the existing concurrency cancellation policy. Retry only infrastructure failures (up to three attempts) at the job/run level; do not mask genuine tests or retry deterministic compile errors. No automatic retry worker is added, and the current development connector cannot directly cancel or dispatch runs.
- CI 47009520840: all five non-macOS jobs succeeded; macOS remained queued. Unix/Darwin cleanup and Windows lifecycle still require the final cross-platform CI result.

CI 47013702478 passed all six jobs with the new macOS 15 Intel policy,
including Darwin process-group cleanup and Windows Job Object fixtures.
Native ARM64 milestone validation remains outstanding.

## M2.3c.3b — Windows independent local executor

- [x] Connect the standalone LocalExecutor approval/capacity boundary to a Windows cmd.exe subprocess, creation-time job association and explicit three-handle stdio inheritance. Use an OS-selected shell, fixed minimal Unicode environment and server-selected ordinary absolute drive cwd; closed stdin, no AutoRun.
- [x] Collect separate bounded raw stdout/stderr (32 KiB each) using single-reader pipe polling, preserve the actual leader exit code, enforce 30-second deadline, terminate remaining job members and supervise cancellation with the shared capacity permit.
- [x] Add native Windows approval, cwd, stdin, environment, output and timeout fixtures to existing CI.
- [ ] CI pending. General command dispatch remains disconnected from the WebSocket. Windows output is raw bytes, not guaranteed UTF-8; UNC cwd is intentionally unsupported. Job accounting errors use kill-on-close fallback, not proof of cleanup; no sandbox.

CI 47015626379: Linux, Secret Service, Docker and frontend passed. Windows cwd fixture and Darwin stderr output-limit test failed. Separate Windows shell assertions and add bounded Darwin group-cleanup retry before reaping; preserve output caps and fail-closed cleanup. Pending CI.

CI 47018270748 passed all six jobs after the Windows fixture and
Darwin cleanup stabilization. Apple Silicon acceptance remains pending.

## M2.3c.4a — Explicit execution scope in the approval protocol

- [x] Default legacy requests and decisions to preview_only; add explicit independent_local scope only for an existing local target. The provider cannot select scope, target, or cwd.
- [x] Bind scope into ApprovalContext equality, echo scope in the approval notice, invalidate a decision with a missing/mismatched scope. Advertise execution_available=false and continue returning approved_not_executed; no WebSocket command dispatch.
- [x] Require independent_local scope in LocalExecutor on Unix/Windows so an old preview-only grant cannot be reused as an execution grant.
- [x] Add protocol, approval, native executor and real WebSocket regressions (legacy behavior, scope downgrade/upgrade, exact scope, invalid targets).
- [ ] CI pending. Next: explicit server enablement and server-selected cwd, live dispatch checks, independent-shell confirmation and supervised socket execution/result protocol.

CI 47020732102 passed all six jobs for M2.3c.4a.

## M2.3c.4b.1 — Server-selected independent execution directory

- [x] Parse optional WINKTERM_AI_LOCAL_EXEC_CWD once at AI runtime startup; unset means disabled, explicit empty/relative/missing/non-directory or invalid display strings fail closed. Windows requires ordinary absolute drive paths.
- [x] Recheck canonical resolution before displaying or consuming the approval. Advertise the administrator-selected directory only for a targeted local independent scope. Notices still report execution_available=false; no WebSocket execution.
- [x] Add native policy tests and preserve the default-off real preview contract. Directory resolution is not sandboxing; same-path inode replacement and the final OS process-creation race are not eliminated.
- [ ] CI pending. Next: shared executor, live role/target/route checks, cancellable WebSocket dispatch and bounded result frames; then end-to-end tests with explicit enabled/disabled configurations.

CI 47022633639 passed all six jobs for the server-selected cwd.

## M2.3c.4b.2 — Opt-in local WebSocket dispatch

- [x] One shared LocalExecutor per AI runtime, synchronous start on the authorized socket stack, with exact role, existing local handle, route/managed revision and configured cwd rechecks immediately before spawning. No detached start queue.
- [x] Enable only a matching independent_local approval when WINKTERM_AI_LOCAL_EXEC_CWD is configured; old requests remain inert. Drop the result receiver on stop, disconnect, new text request, or observed authorization/target/route changes. Poll while running; cancellation_requested is not a termination acknowledgment.
- [x] Return separate bounded base64 stdout/stderr and terminal result status/exit code only to the originating authorized socket, no history persistence or automatic provider transmission.
- [x] Add Linux live smoke for explicitly enabled pwd, exact cwd, output and replay; retain all default-off tests.
- [ ] CI pending. Full side-effect, denial, route/target invalidation, cancellation, capacity, output-limit and disconnect E2E remains next. Preflight checks are not an atomic transaction with OS spawn; transient route changes between checks and directory same-path replacement remain limitations. Not a sandbox.

CI 47025043421 passed all six jobs after correcting the expected
model in the enabled WebSocket handshake.

## M2.3c.5 — Local execution lifecycle E2E

- [x] Extend the loopback Linux fixture with exact-once file side effects, separate output and nonzero exit status; cross-socket approval isolation, replay, denial, legacy preview, stale route and replaced terminal rejection.
- [x] Exercise output cap, stop, disconnect, route/target invalidation during execution, global two-command capacity and administrator revocation. Observe fixture readiness and verify delayed files never appear during the bounded observation window.
- [x] Assert the exact provider prompt list, with no automatic output forwarding.
- [ ] CI pending. Native Windows/macOS standalone executor coverage remains in their existing jobs; full socket lifecycle E2E here runs on Linux, not physical devices or ARM64. No production runtime changes.

CI 47026289177 passed all six jobs, including the complete Linux
local execution lifecycle fixture. Native Windows and Intel macOS
standalone tests passed; ARM64 and physical acceptance remain pending.

## M2.3d.1 — Standalone SSH exec foundation

- [x] Add bounded non-PTY exec on an exclusively owned, already authenticated and host-key-verified SSH transport. Use the exact parsed proposal, separate raw stdout/stderr (32 KiB each), EOF on stdin, 30-second deadline, checked EAGAIN retries and channel close/exit handling.
- [x] Consume the standalone transport on every result; do not automatically retry or reconnect a failed request. Recheck the supplied cancellation/authorization predicate at each operation.
- [x] Add unit and loopback OpenSSH fixture tests for pinned host trust, authentication, stdin EOF, nonzero exit, separate streams, output bounds and cancellation. Reuse existing ssh_live CI.
- [ ] CI pending. This primitive is not wired to the AI socket or existing interactive SSH actor. Next design the exclusive actor operation and failure/close policy, then add explicit independent_ssh scope with owner and live route checks. SSH channel/transport closure does not guarantee remote process termination. libssh2 may report zero if the server omits an exit status.

CI 47030691313 passed all six jobs, including the standalone SSH
exec loopback tests.

## M2.3d.2 — Exclusive SSH actor dispatch foundation

- [x] Route the internal one-shot SSH grant through the existing actor and verified, authenticated transport without retaining credentials or sending commands into the PTY.
- [x] Internal IndependentSsh scope (not yet serialized or accepted on the wire); one operation per actor, two permits per shared SshExecutor, two-second maximum queue admission window, original grant expiration and live predicate rechecked before exec and during every operation.
- [x] Pause interactive PTY IO while the actor exclusively services the independent exec; resume only after successful channel close. On error after entering exec, abandon the SSH transport before returning the error and releasing the executing permit. No fallback/reconnect.
- [x] Add native loopback actor tests for isolated stdout/stderr, nonzero status, resumed PTY, rejected grants, capacity, live cancellation and output limit; use existing Linux CI.
- [ ] CI pending. Actor executor is not connected to the AI socket. In the next phase expose explicit independent_ssh scope and opt-in setting, bind the owner/target/route/live lease, and disclose the PTY pause and possible session closure in the approval UI. Cancellation does not guarantee remote process termination.

CI 47032517172 passed all six jobs, including the real exclusive
SSH actor fixture.

## M2.3d.3 — Opt-in SSH WebSocket execution

- [x] Expose explicit independent_ssh scope only for an existing owned SSH target; strict WINKTERM_AI_SSH_EXEC=1 opt-in, unset disabled. Legacy preview approvals remain inert.
- [x] Reuse the original verified actor and shared SSH capacity. Recheck the original lease, route/revision, owner and weak handle before queue admission and in actor retries; no cross-owner administrator bypass.
- [x] Distinguish execution_queued from local execution_started; output remains bounded base64 streams on the original socket. No automatic provider forwarding or history persistence.
- [x] Disclose the remote default directory, PTY pause and possible SSH connection closure in the approval notice. Stop/disconnect drops the receiver; remote termination is not guaranteed.
- [x] Add protocol and strict opt-in unit tests. Existing local and native actor integration regressions retained.
- [ ] CI pending; M2.3d.4 real SSH WebSocket E2E remains next. SSH actor errors may close the original handle before result delivery; the socket may report generic failure, invalidation or cancellation rather than disclosing output from a dead target. Route changes restored between observations remain a limitation.

CI 47039298569 passed all six jobs for opt-in SSH WebSocket dispatch.

## M2.3d.4 — Real SSH WebSocket E2E

- [x] Add isolated loopback OpenSSH and mock provider end-to-end fixture for disabled/enabled server settings, operator-owned target, foreign operator/admin rejection, cross-socket approval rejection, exact-once side effect, denial/replay, missing scope, route invalidation, separate output and nonzero exit.
- [x] Verify the original PTY resumes without independent output. Exercise stop, disconnect, route change and owner revocation after observing actual remote start; verify actor closure where applicable, not remote process termination. Check exact mock-provider prompts.
- [x] Add to existing Linux workflow after SSH fixture setup. No production runtime changes or new workflow.
- [ ] CI pending. Full remote cancellation cannot guarantee process termination; marker cleanup is best effort within the disposable runner. Native macOS/Windows standalone coverage remains in existing jobs. Next: M2.3e explicit result analysis, then frontend integration.

CI 47049310206 passed all six jobs after releasing closed SSH fixture
registry slots via the original owner capability. Owner quota remains three.

## M2.3e.1 — Explicit result analysis input boundary

- [x] Add a bounded in-memory, one-result slot with a 120-second lifetime and one-shot consumption. Retain only completed raw stdout/stderr and exit status; clear and zeroize retained bytes on expiry, replacement or consumption.
- [x] Require explicit consent and exact approval UUID, nonempty question (2 KiB), explicit nonempty byte ranges (8 KiB per selected stream), valid UTF-8 and final 32 KiB prompt budget. Reject rather than silently truncate; no command, terminal identifiers or history are shared.
- [x] Encode selected data separately from the question as JSON with an untrusted-data instruction. Unit-test isolation, replay, consent, range bounds, UTF-8, escaped-size limit and strict input schema.
- [ ] CI pending. No socket retention, provider call or execution is enabled by this module. Next: socket-owned slot bound to original target/lease/route, explicit analysis request and text-only response, then live E2E. JSON separation is not a prompt injection guarantee; users must review selected content for secrets.

CI 47070465169 passed all six jobs after the analysis fixture assertion
was corrected to distinguish fixed instructions from selected output.

## M2.3e.2 — Explicit result analysis over WebSocket

- [x] Retain one successfully delivered completed execution result on its originating authenticated socket for at most 120 seconds; clear on unrelated requests, observed target/route changes or disconnect.
- [x] Add analyze_result with strict selection object (approval_id, question, byte ranges and explicit consent); bind to the original target, route and managed registry revision. Revalidate before provider dispatch and response delivery.
- [x] Use only the text streaming adapter, no tools, no history, no automatic forwarding. Collect at most 8 KiB total model text/reasoning, return text only after validated completion within 60 seconds, cancel on stop/disconnect/new request/observed authorization change.
- [x] Share selected UTF-8 bytes once. Reject replay, unavailable result, invalid selection and changed route. A request already sent cannot be recalled from the provider; provider retention is outside WinkTerm control. JSON quoting is not a prompt injection guarantee.
- [ ] CI pending. M2.3e.3 real loopback provider E2E for exact payload, no automatic sharing, cancellation and isolation remains next; frontend not integrated yet.

CI 47072193258 passed all six jobs for explicit result analysis
WebSocket integration.

## M2.3e.3 — Result analysis end-to-end verification

- [x] Add a real Rust WebSocket, local PTY, verified loopback SSH and strict mock OpenAI-compatible provider fixture. Assert the exact selected JSON payload, exit code, question, absent stdout and only requested stderr bytes; reject tool schemas, history, target details and unselected output.
- [x] Verify no automatic sharing, cross-socket isolation, wrong IDs, invalid ranges, consent, replay and route invalidation; verify text-only completed responses without reasoning, oversize/incomplete/tool-call response rejection, stop and in-flight route changes.
- [x] Assert exact provider request sequence and empty persistent chat history for both local administrator and remote operator. Reuse existing SSH CI fixture and Linux workflow.
- [ ] CI pending. No production runtime changes. The provider is a loopback mock, not a real paid/cloud model; full browser UI and native Apple Silicon acceptance remain pending. Next: M2.3f frontend.

CI 47074024253 passed all six jobs, including real local/SSH result
analysis WebSocket E2E against the strict loopback provider.

## M2.3f.1 — Rust frontend tool protocol foundation

- [x] Add independent typed frontend protocol/state machine for explicit preview, target/scope-bound approval, local started versus SSH queued, bounded raw output, completion, and one-shot selected analysis. Reject malformed or out-of-order events, mismatched IDs/targets/routes, repeated decisions and expired local UI deadlines.
- [x] Construct approval and analysis requests from the original state, never substitute a target or command; analysis sends only selected UTF-8 byte ranges and explicit consent, not raw output. Validate canonical base64, UTF-8 boundaries and prompt size.
- [x] Extend the existing Node transport test file with positive and negative protocol transitions. No changes to Python or existing React hook/UI in this foundation commit.
- [ ] CI pending. M2.3f.2 will wire the state machine into the authenticated Rust socket hook with synchronous ref transitions and lifecycle resets, then M2.3f.3 will expose the controls and output selection in the existing AI panel. Server authorization and deadlines remain authoritative; client checks are defensive, not a security boundary.


## M2.3f.2 — Rust React chat socket integration
- [x] Wire ephemeral tool requests and responses through the existing authenticated Rust chat hook; keep Python tool approval events and ordinary chat history separate.
- [x] Synchronous socket-local transitions reject repeated/stale decisions and analysis; block overlapping chat and history operations while a tool is active.
- [x] Reset grants/output on socket close, reconnect, authentication/origin failure, conversation change, or ordinary chat; explicit cancellation closes the chat socket and requires reconnect, without claiming remote SSH termination.
- [x] Add socket-session unit regressions for synchronous transitions, stale IDs, failed sends, cancellation/reset, and analysis consent.
- [ ] CI and browser UI acceptance pending. Next: M2.3f.3 controls in the existing AI panel; no production Python changes.


## M2.3f.3 — Rust AI tool panel
- [x] Add explicit Ask/Craft proposal controls to the existing Rust chat panel; default is targetless preview, never auto-select a terminal.
- [x] Offer existing local/SSH tabs (no VNC); show immutable command, execution scope, cwd/SSH warning, availability and approval deadline.
- [x] Render raw outputs as inert text; explicit UTF-8 byte ranges, preview of outgoing data and consent reset on every edit; no automatic output sharing or persistence.
- [x] Keep Python controls and ordinary Rust chat unchanged; disable conflicting chat controls while a tool is busy. New panel strings support Traditional Chinese, English and French.
- [x] Add real browser fixture for targetless preview, denial, opt-in local execution, exact partial stderr sharing, consent reset, and no durable history; use a fixed loopback provider and a disposable CI working directory.
- [x] Local browser execution and highlighted-output acceptance: all six jobs passed in CI 47084561749 (3ad028d).

- Fixed browser fixture option enumeration (single-element query was used as an array). Added explicit highlighted-output selection with original UTF-8 byte boundaries and regressions for Unicode, control escapes, invalid bytes and length limits; CI 47084561749 passed.


## M2.3f.4 — Browser SSH command acceptance
- [x] Reuse the existing disposable OpenSSH service, pin its independently supplied host fingerprint, and create an actual SSH tab via the browser as an operator.
- [x] Cover explicit denial without queued execution, independent SSH warning, approval with queued status, exact stdout/stderr and nonzero exit code, one-shot selected analysis with consent, and unchanged persistent history/storage.
- [x] Enable SSH execution only in this isolated browser CI step. No runtime default or Python deployment changes.
- [x] SSH browser E2E passed Linux job in CI 47086185356 (b6b3981). The unrelated macOS vault lock test failed on immediate reacquisition; full CI not green.
- [ ] Native desktop/manual acceptance and real provider interoperability are not covered by this fixture.


## M2.3f.5 — Lifecycle and release-readiness checks
- [x] Explicitly unlock the database sidecar on drop, preserving fail-closed acquisition and the existing sidecar. Add a Unix duplicated-descriptor regression for immediate reacquisition; macOS CI must verify the suspected inherited-descriptor race.
- [x] Expose reconnect on unexpected Rust chat close; clear the prior target and prompt on disconnect. Browser regression cancels an SSH approval, verifies no execution grant crosses sockets, reconnects with a new ticket, and generates a targetless preview.
- [x] Full CI 47089351770 passed on cfd2fc4, including macOS 15 lock regression and SSH approval cancellation/reconnect.
- [ ] Manual desktop/provider validation remains pending.


## M2.3f.6 — Personal-use configuration closeout
- [x] Correct model inventory implementation flags for Ask/Craft without claiming Terminal or Reviewer support.
- [x] Add administrator-only explicit Ask/Craft approval-policy controls; model changes reset the policy to deny. Existing backend authorization, command approval and execution opt-in remain unchanged.
- [x] Replace browser fixture's direct Ask route setup with the real settings workflow, verify confirmation dismissal, opt-in, and persisted policy.
- [x] Full CI 47091098738 passed on 77885ad, including real settings opt-in and Ask/Craft browser acceptance.

## M2.4 — Remaining AI parity
- Reviewer: explicit read-only text task with separately configured route; never automatically forward command output or invoke execution tools. Preserve the existing same-provider analysis unless the user explicitly chooses another route.
- Codex: separately evaluate supported authentication and transport, without copying private endpoint impersonation or token handling from the Python implementation. Do not claim Codex account support before real interoperability checks.
- Then continue VNC and practical frontend/delivery parity. Native desktop validation remains a separate acceptance gate.


### M2.4a.1 — Read-only Reviewer backend
- [x] Separate authenticated POST /api/ai/reviewer, explicit read_only route, expected provider/model and consent, bounded user-supplied question/material only. No terminal or history access; reuse bounded text-only analysis and shared model capacity.
- [x] Recheck authorization and observed route/registry revision before, during and after generation; no implicit Chat fallback. Return only completed text, no reasoning or tool dispatch. No persistence.
- [x] Add strict input unit tests and two-provider live fixture covering consent, viewer denial, missing/disabled route, model mismatch, exact payload and unchanged history.
- [x] CI 47098265044 passed all six jobs on 471b101, including the two-provider live fixture.
- [ ] Reviewer panel pending; inventory implementation flag remains false until browser integration. Route changes between observations, or requests already delivered to a provider, cannot be recalled.


### M2.4a.2 — Reviewer model and policy settings
- [x] Reuse the existing administrator-only model routing controls. Select an explicit Reviewer model, then confirm read_only; deny remains the default and every model change resets it. Never offer ask or automatic execution for Reviewer.
- [x] Show that the review panel is still pending rather than claiming full browser support. Preserve backend consent and route checks.
- [x] Browser regressions for declined/accepted confirmation, changing models resets to deny, persisted settings on reload, and viewer read-only access.
- [x] CI 47099469554 failed at option enumeration; corrected without skipping assertions. All six jobs passed in CI 47101163372 (3120a4c).


### M2.4a.3 — Standalone Reviewer panel
- [x] Rust-only collapsed reviewer panel, explicit question/material, canonical model display, UTF-8 byte limits and JSON preview; no automatic terminal or conversation access.
- [x] Consent resets on edits, refresh and submission; compare provider/model before sharing, bind requests to captured backend origin and access key, reject redirects, discard stale results on cancel/unmount/identity change. Cancel is local only; provider requests already sent cannot be recalled.
- [x] Add pure request validation tests and real browser success/consent reset smoke test.
- [x] All six jobs passed in CI 47101163372, including Reviewer panel and settings smoke tests.


### M2.4a.4 — Reviewer acceptance and configuration revision
- [x] Bind review consent to canonical provider/model plus backend runtime epoch and managed registry revision; recheck server-side before inference. No endpoint or credential disclosure in inventory. Startup restart invalidates old consent; every managed registry edit invalidates it conservatively.
- [x] Add same-name endpoint change and runtime restart regressions, stale revision denial, frontend consent reset, local cancellation/stale result, route disabled and operator/viewer isolation. Mark Reviewer implemented; Terminal remains unsupported.
- [x] Reviewer backend, same-name endpoint change, restart and browser lifecycle regressions passed Linux in CI 47103100264 (ff76348). The macOS local-executor cancellation test failed; full CI remains pending.
- [ ] Existing limits: route changed and restored between observations is not detected; credential rotation with unchanged model registry is not a destination change. A provider request already delivered cannot be recalled. Real provider and desktop smoke tests remain pending.


### M2.4a.4 follow-up — macOS local executor cancellation
- CI 47103100264: macOS cancellation fixture wrote its marker. All five other jobs passed. The cause may be a fork/signal race or fixture scheduling; do not claim the root cause is proven.
- Strengthen Darwin cleanup to repeat group signaling and verify the unreaped leader alone twice before reaping. A bounded verification failure returns an error; process groups are not a sandbox. Keep the existing macOS 15 policy.
- Gate marker writes on an explicit release after cancellation cleanup, and exercise both early-fork and established-child readiness. No skipped tests or relaxed assertion.
- [x] All six jobs passed on 37c2743 in CI 47108024537, including macOS 15 cancellation. This does not prove the original race mechanism.


### M2.4b.1 — Codex official integration boundary
- [x] Consult official CLI noninteractive, command reference and authentication documentation (2026-12-03): https://developers.openai.com/codex/noninteractive ; https://developers.openai.com/codex/cli/reference ; https://developers.openai.com/codex/auth .
- [x] Use CLI-managed local authentication; no private ChatGPT endpoint, client impersonation, auth.json extraction or token copying. CLI login status is a credential presence check only, not proof of entitlement/inference.
- [x] A Codex agent can read files even in read-only sandbox. Do not treat it as a text-only Provider or expose it to remote users under the existing Chat/Reviewer routes. CLI subprocess and app-server are separate integration options.
- [x] Initial native offline codex-check subcommand (operator-selected absolute executable, fixed --version/login status arguments, bounded output/time, no raw stdout/stderr). No automatic install or login, no database or listener.
- [x] Add bounded single-turn JSONL text subset parser and regression tests; reject tool events, unknown/error/incomplete events and nonzero process exit. Parser rejection is not an execution sandbox. Not wired to inference yet.
- [x] CI 47109903065 passed all six jobs on 5001cae.
- [ ] Local real CLI interoperability, sandbox/credential isolation and cross-platform subprocess lifecycle required before any agent execution. Never expose an arbitrary local path or inherited service secrets to a browser request.


### M2.4b.2a — Offline Unix subprocess boundary
- [x] Reuse the existing group supervisor with optional bounded stdin; preserve existing terminal execution's null stdin, 32 KiB per-pipe cap, cancellation and cleanup. No new dependency.
- [x] Test-only Unix invocation with fixed official exec JSON/read-only/noninteractive arguments and fixed stdin, private empty root, distinct HOME/CODEX_HOME/work/tmp, minimal environment. No credentials or actual CLI agent launched. Refuse public/nonempty root.
- [x] Synthetic process fixtures cover arguments, environment, input, text output, nonzero exit, tool event rejection, overflow, timeout and cancellation; add explicit macOS 15 and Windows parser CI steps.
- [x] CI 47111974513 passed all six jobs on 9e58e8e.
- [ ] Real CLI version/flags and account inference remain unverified. Environment/cwd are not a filesystem sandbox, parser checks occur after output capture, and this fixture is not reachable in release builds or via HTTP. Real execution requires a dedicated OS account/environment and verified policy.


### M2.4b.2b — Offline Windows native process boundary
- [x] Extract native CreateProcessW helper from the existing Job Object launcher, retaining creation-time job membership and explicit inherited handle list. Preserve shell behavior and EOF for existing commands.
- [x] Test-only native executable selection, fixed argv and environment, separate fixture directories, tiny fixed stdin (no arbitrary synchronous pipe input). Compile checked-in synthetic Rust executable in Windows CI; no actual Codex binary or account.
- [x] Test native argv, stdin/EOF, environment, JSONL, nonzero exit, tool rejection, output cap, timeout and descendant cancellation.
- [ ] CI pending. The synthetic executable is a fixture, not proof of real Codex compatibility. Windows fixture directories inherit host ACLs; not a validated private credential store. Production execution, arbitrary stdin, live account and sandbox isolation remain pending.

CI 47114904268 passed all six jobs on 822f084, including the Windows native offline process fixture.

### M2.4b.3 — Native acceptance gate
- [x] Define offline, real-login, OS-isolation and live-inference acceptance gates in docs/codex-native-acceptance.md (8546945).

### M2.4b.4a — Unix version-only preflight
- [x] Add local-only codex-check --binary <absolute executable> --offline-root <new absolute directory>. Run only --version with null stdin, a cleared environment and explicit private HOME/CODEX_HOME/work/tmp directories. Require a trusted parent and executable; refuse reuse of an existing root and retain the created root for inspection.
- [x] Reuse the existing Unix group supervisor and 32 KiB per-pipe capture bound, additionally reject diagnostic output above 8 KiB per pipe. Await supervisor cleanup before returning. Return only parsed version and false credentials_checked/inference_verified flags.
- [x] Add synthetic Unix tests for argument/environment boundaries, EOF, root reuse, nonzero exit, excess output and timeout. No real CLI, account or inference in tests.
- [ ] CI 47117815883 pending on 3e0a9c1. Windows offline mode fails closed pending native process/ACL integration. The original two-argument login-status probe remains unchanged for compatibility and still inherits the invoking user's environment; use only a separate trusted operator account. Environment isolation is not filesystem, keychain or network isolation. Group cleanup is not a sandbox; real account/inference and Apple Silicon acceptance remain pending. No HTTP route or Python deployment changes.

CI 47118051277 passed all six jobs on d789e88 after superseding 47117815883.

### M2.4b.4b — Windows version-only preflight
- [x] Reuse creation-time Job Object, native fixed --version argv, explicit environment and null stdin. No credential check or inference.
- [x] Create new local-drive directories with protected current-token-user DACL at creation, then read back owner, protection, and exact single inheritable full-access ACE; fail closed if unsupported. Never modify or reuse existing roots. Trusted local parent and executable required; retain root for inspection. Administrators, same-user processes and OS privileges are outside this boundary.
- [x] Add native synthetic version-only fixture tests covering arguments, environment, EOF, root reuse, nonzero exit, output limits and timeout. No real CLI or credential access.
- [ ] CI pending. Windows ACL behavior on real target OS and actual Codex compatibility remain unverified. No production agent execution or HTTP integration. Old login-status probe unchanged.

CI 47120286712 passed all six jobs on a7ee739, including native Windows DACL creation/readback and version-only fixture.

### M2.4b.4c — Explicit isolated login status
- [x] Replace implicit environment-inheriting two-argument probe with explicit --offline-root (new directory) or --login-root (existing private directory). Breaking change limited to experimental local CLI.
- [x] Verify Unix owner/mode and reject symlink directories; on Windows reuse protected DACL verification without modifying existing ACLs. Require empty work directory before both probes. Trusted parent and executable required.
- [x] Use fixed version/login-status argv and existing native supervisors, null stdin and cleared environment. Return true for successful status, null for other numeric exit codes, errors for abnormal termination or invalid output; never print raw status text. Zeroize returned capture buffers; not a guarantee for all internal copies.
- [x] Synthetic tests cover status, unknown/error results, environment, legacy invocation rejection and root revalidation. No real credentials or inference.
- [ ] CI pending. No auth mode or entitlement inference; no environment-supplied API keys. CLI may still access configuration and OS keychain. Same-user races, Unix ACLs and OS privilege boundaries remain unverified. Actual isolated login and inference require operator validation; no remote execution or Python changes.

CI 47123054416 passed all six jobs on 9fd60d6, including isolated login-status synthetic regressions on all native platforms.

### M2.4b.5a — Pinned real Codex CLI version compatibility
- [x] Pin official stable upstream rust-v0.173.0 (published 2026-12-02 UTC), three native release archives with exact byte sizes and SHA-256 from official GitHub release metadata. Download only from official release URLs; copy only expected regular executable, never extract archive paths or symlinks.
- [x] Add separate path-filtered CI for Linux x86_64, macOS 15 Intel, Windows x86_64. Build locked WinkTerm and invoke its real offline diagnostic; assert exact version-only JSON. No login, API key, model invocation, PATH installation or cloud credentials. Separate workflow avoids making all ordinary CI jobs download these large archives.
- [ ] First actual CI run pending. Apple Silicon, real login, filesystem/keychain isolation and model inference remain unverified. Version-only success does not prove account compatibility. No runtime or Python changes.

CI 47126489633 passed all three official Codex 0.173.0 version-only jobs on 592cc80. Runtime CI 47126489377 passed all six jobs on the same commit.

### M2.4b.5b.1 — Real empty-root login-status compatibility
- [x] Check the pinned upstream login status implementation: both no credentials and auth errors exit 1. Preserve null/unknown for nonzero status; do not infer login method or logout.
- [x] Extend the existing real CLI CI with fresh private root login-status probe, disposable config.toml selecting file credential storage and disabling startup update checks, no auth.json or account. Assert exact sanitized JSON, no stderr, no auth file creation, no inference. Do not print upstream status output.
- [ ] CI pending. This checks real CLI negative-path compatibility, not actual login, positive credential presence or entitlement. The file-mode test configuration is only for disposable CI, not a guarantee of full OS or network isolation. Dedicated operator account verification remains required for M2.4b.5b.2, followed by isolated one-turn inference only after Gate C.

M2.4b.5b.1 follow-up: CI 47130701463 failed on all three platforms after successful official archive verification, build and real version probe. The fixture incorrectly asserted that Codex home remains entirely empty after --version. The logs do not identify the generated entries. Replace that assertion with explicit absence of auth.json (including dangling symlinks) and config.toml, retain the empty work check, exclusive file-mode config creation, exact sanitized status JSON and post-probe auth-file absence. Do not delete upstream initialization files, change runtime behavior or skip any platform. Revalidation pending; no positive account test performed.

CI 47133058845 passed all three pinned official Codex version and unauthenticated login-status compatibility jobs on f9b4c9a. Runtime CI 47133058829 passed five jobs; Linux failed ai_codex_process::rejects_nonzero_exit_tool_event_overflow_and_timeout with Local command input failed (215 passed, one failed). The nonzero-exit synthetic script emitted events and exited without consuming stdin; this permits an early pipe-close race. Correct the fixture to consume and verify the prompt before exit, assert the actual numeric exit code for both cases, and await the supervisor. Keep the production supervisor fail-closed on stdin errors. The exact scheduling of the observed failure is not proven; revalidation pending. No real account, inference, or new production execution path.

CI 47135451486 passed all six runtime jobs and CI 47135451632 passed all three native real Codex jobs on 38e12b5. The stdin fixture correction is verified by this run; real positive login and inference are still untested.

### M2.4b.5b.2 — Operator login acceptance preparation
- [x] Document dedicated disposable OS/VM account, pinned trusted CLI, isolated root, explicit file-mode auth configuration, interactive official browser sign-in, sanitized before/after status and local account-mode confirmation. No secrets in CI, no model calls, no automatic login, no sharing auth files. See docs/codex-operator-login.md.
- [x] Extend independent real CLI CI with pinned official macOS ARM64 0.173.0 archive (SHA-256 and exact size), macos-15 runner and native architecture assertion. Retain Intel and other platforms; full runtime CI policy unchanged.
- [ ] CI pending for new ARM64 job and refreshed x86_64 jobs. Operator positive login evidence unavailable; cannot mark Gate B complete. Gate C requires actual isolated OS canary evidence; Gate D live inference prohibited until C and explicit approval. Continue independent VNC parity if login/isolation environment unavailable.

ARM64 Codex compatibility job was cancelled in both attempts of 47144668213, with no job steps or retrievable log. The three x86_64 jobs passed; six runtime jobs passed in 47144668406. Root cause unknown. Keep macOS 15 policy and ARM64 gate pending; do not repeatedly rerun without additional evidence. Positive account/inference gates remain blocked independently of VNC.

### M3.1a.1 — VNC ticket scope foundation
- [x] Add dedicated identity-bound VNC issue/consume methods in shared Ticket registry; bind session, SSH connection ID and exact RFB port. Initial port policy 5900–5999; no general TCP forwarding. Legacy/generic methods cannot mint or redeem VNC capabilities.
- [x] Reuse 30s expiry, one-use removal, shared global/per-owner capacities and owner/generation purge. Tests for target/scope substitution, invalid ports, replay, revocation, expiry and shared capacity.
- [ ] CI pending. No HTTP issuer, socket route, tunnel or frontend yet. Current authorization, SSH connection ownership/target changes, host pin and credential revalidation are mandatory at the later route and transport boundaries; a ticket alone is insufficient. See docs/vnc-rust-acceptance.md.

CI 47154520521 passed all six runtime jobs on a05cbdf. Codex compatibility 47154520560 passed three x86_64 jobs; ARM64 cancelled again. No ARM64 success claimed.

### M3.1a.2 — Saved credential VNC HTTP ticket issuance
- [x] Dedicated POST /api/auth/vnc-ticket, bounded JSON and unknown-field rejection, current operator/admin authentication lease, RBAC and encrypted vault required. Select caller-owned saved SSH credential UUID (not terminal attachment capability), exact VNC port 5900–5999, no inline secret or host override. Admin cannot borrow another owner's record. Metadata only, no decrypt or network dial at issuance.
- [x] Share existing ticket rate budget, recheck lease and credential existence after mint, discard stale result, no-store response. Test real router with owner/nonowner, viewer, invalid token, port, unknown field, successful claim and deleted credential.
- [ ] CI pending. Future upgrade must authenticate/decrypt the saved record and independently revalidate account, credential existence/target and host trust before network activity; no live VNC route or frontend activation yet. Saved-only initial scope deliberately excludes inline credentials and legacy non-RBAC mode.

CI 47158452343 passed all six runtime jobs on aca376a, including the VNC HTTP issuance boundary. Codex 47158452598 passed three x86_64 jobs; ARM64 was cancelled again, no success claimed.

### M3.1b.1 — Dedicated verified SSH VNC channel
- [x] Internal blocking transport foundation loads/decrypts only the original lease owner's saved SSH record, validates it, checks live operator authorization and cancellation before/after setup phases, rechecks metadata and verifies a pinned SSH host key before authentication. Dedicated SSH transport; no PTY sharing. Fixed direct-tcpip destination remote 127.0.0.1:5900–5999.
- [x] Unit rejection coverage for invalid scope, cancelled attempt, foreign admin and deleted credential; opt-in Linux real OpenSSH + loopback RFB banner/binary round-trip fixture checks unknown host rejection and exact bytes in both directions.
- [ ] CI pending. No WebSocket, live-session revocation loop, queue, worker/socket reservation or frontend yet. Blocking setup must be run on admitted worker; DNS and handshake are not a hard end-to-end deadline. Record rechecks compare metadata, not a secret revision; current HTTP API only creates/deletes saved credentials. Do not expose as arbitrary TCP forwarding. Next slice owns actor/capacity/cancellation lifecycle.

CI 47164047556 passed all six jobs on b540ffe, including the actual real OpenSSH VNC direct-tcpip step. Codex 47164047463 x86_64 three passed, ARM64 cancelled.

### M3.1b.2 — Internal VNC actor
- [x] Worker owns dedicated libssh2 session/channel and admitted WorkPermit through setup, I/O and drop; cancellation via atomic flag, no detached capacity release. Single consumer bounded FIFO queues (16 x 16 KiB each), one pending input chunk, fixed scratch buffer; exact partial-write retry, input overflow terminates stream, output queue reservation before read, 5s stalled write/output queue deadline. 500ms live account and saved metadata recheck while active; generic closure on error, no textual bytes in RFB stream.
- [x] Unit tests for partial writes, retry, zero writes, stall, queue overflow; opt-in real OpenSSH actor binary exchange, credential deletion termination and capacity return. CI pending.
- [ ] WebSocket route, socket admission, per-frame current authorization, heartbeat and slow client tests pending. Worker uses existing shared blocking-work permit for entire lifetime in this slice, reducing SSH/SFTP available slots while VNC active; evaluate dedicated VNC budget before activation. 500ms polling is nominal, not a guaranteed revocation deadline during blocking DB/network calls. No real desktop/browser or Windows/macOS native network validation yet.

CI 47237845489 passed all six runtime jobs on d9f91f0, including real VNC actor binary exchange, deletion and worker reclamation. Codex 47237845434 passed all four native jobs, including macos-15 ARM64 for the first time. Positive Codex account and inference remain unverified.

### M3.1c.1 — Experimental VNC WebSocket relay
- [x] Opt-in WINKTERM_VNC_EXPERIMENTAL=1 only: GET /ws/vnc/{id}?ticket=...&credential_id=...&port=... . Default Rust router has no VNC socket route. Origin, exact one-use scope, live original role, vault, owner metadata snapshot, socket and worker admission before upgrade; actor compares the snapshot again before dialing.
- [x] Binary-only relay, 16 KiB max frame/message, 512 KiB WS write-buffer ceiling, existing heartbeat and bounded sink send. Live lease/metadata check before each data frame and periodic idle check. Cancel on disconnect during setup; 30s nominal ready deadline, stop and bounded cleanup wait, actual worker permit retained. No secret/error text in stream.
- [x] Real loopback HTTP/WS + OpenSSH + synthetic RFB CI fixture: disabled default, ownership, wrong port/session, rejected origin, replay, binary exchange and deletion during active session plus stale-ticket rejection. CI pending.
- [ ] M3.1d: dedicated VNC capacity, slow-client/oversized/text/rotation and setup-cancel stress evidence; measure per-frame DB check overhead and throughput before browser activation. Blocking setup/DB cannot guarantee hard wall-clock cleanup. No browser, actual desktop or native network E2E yet. No Python changes.

CI 47246841955 and 47246841985 both completed successfully on 36c8e37 (six runtime and four Codex jobs). Linux log confirms 227 unit tests passed and the real experimental VNC HTTP/WebSocket -> OpenSSH -> synthetic RFB integration step printed PASS. No genuine desktop acceptance yet.

### M3.1d.1 — Independent VNC transport capacity
- [x] Separate VncLimiter/VncPermit (global 4, per owner 2); owner+session reservation prevents duplicate concurrent transports, including connecting/stopping workers. Non-queuing 429 with retry-after; release only when actual blocking worker exits or unstarted reservation drops. VNC no longer consumes SSH/SFTP WorkLimiter capacity; existing shared WebSocket limit and DB pools unchanged.
- [x] Unit coverage for owner/global/duplicate/invalid scope, independence from WorkLimiter, cancelled waiter and worker panic cleanup. Real actor fixture exercises independent budgets; real WebSocket fixture checks fresh duplicate ticket rejection and consumed-ticket replay. CI pending.
- [ ] M3.1d.2: oversized/text/slow peer, setup cancellation, rotation and throughput stress. Initial 4/2 policy chosen conservatively for personal use, not measured capacity. Experimental route stays opt-in. No native real desktop/browser validation.

CI 47248348910 and 47248348899 passed all six Rust and four native Codex jobs on 2353464. VNC independent reservation slice verified.

### M3.1d.2a — VNC malformed-frame and transport pressure fixtures
- [x] Extend real HTTP/WS + OpenSSH fixture: clean close, same-session reconnect with fresh ticket, reject text and oversized binary after RFB banner, exact 1 MiB RFB output and eight paced 16 KiB round trips, active account rotation, old ticket/key rejection, new-key reconnect then saved-credential deletion. Record only observed loopback transfer rate, not a performance guarantee.
- [x] Real OpenSSH actor test stops consuming 256 KiB output queue while remote sends 512 KiB and remains open. Require autonomous stall teardown, remote EOF and capacity recovery without caller stop.
- [ ] CI pending; full slow-browser TCP sink and deterministic setup-cancellation stress are separate follow-up M3.1d.2b. No production code changes in this test slice; per-frame SQLite overhead and real graphical desktop throughput remain unvalidated.

CI 47252831060 and 47252831204 passed all six runtime and four native Codex jobs on 6fcfd95. Linux log: 231 unit tests passed; real stalled-output fixture completed in 5.27s; exact 1 MiB loopback RFB at observed 2.70 MiB/s; clean close, invalid/oversize frames, account rotation and credential deletion passed. These are single synthetic-fixture observations, not benchmark guarantees.

### M3.1d.2b — Real TCP backpressure and setup cancellation
- [x] Extend opt-in real HTTP/WS + OpenSSH fixture with an accepted but incomplete SSH handshake on a separate loopback socket. Reject duplicate session while setup pending, abruptly disconnect browser, release fake handshake, then reconnect to actual OpenSSH using same session. No SSH server key or credential exchange from fake endpoint.
- [x] Constrain browser TCP receive buffer to 4096 before upgrade, read only RFB banner, start bounded remote data flood, stop reading browser frames. Require remote EOF/reset within bounded fixture deadline without closing browser first, then verify same-session reconnection while old unread socket is still open. Limit fixture to 32 MiB, no arbitrary network traffic. Log observed teardown time and bytes accepted by fixture TCP only.
- [ ] CI pending. This is an actual loopback TCP pressure fixture, not a browser or real WAN benchmark. Cannot independently distinguish sink timeout from Actor output-stall timeout in this fixture; setup cancellation releases simulated stalled peer, not a hard abort of arbitrary blocking SSH/DNS. No production code/limits changed. Next M3.1e frontend opt-in integration after verification.

CI 47254184819 and 47254184825 passed all ten jobs on 49facf3. Actual slow unread TCP fixture remote teardown 5.58s, 5505024 bytes accepted by fixture TCP; same-session recovery with old socket open and accepted stalled SSH handshake disconnect passed. Exact 1 MiB loopback output observed 2.74 MiB/s; not a benchmark.

### M3.1e.1 — Opt-in Rust noVNC viewer
- [x] Separate Rust viewer, existing Python viewer unchanged. Rust SSH panel exposes VNC tab only with NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH=1 and NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC=1 build flags; server still requires WINKTERM_VNC_EXPERIMENTAL=1. Saved credential and trusted host selection, conventional port, manual connect/reconnect, fresh ticket each attempt; no raw access key in WS URL, HTTPS/WSS or explicit loopback HTTP/WS matching origins, no redirects/fallback.
- [x] Rust VNC tab is memory-only and excluded from saved/loaded pane state. Password only entered in viewer, cleared on connect/deactivation, not sent to HTTP or stored in tab; no raw error/URL logging by application. Abort/generation guards, timer and teardown on tab deactivation/unmount, no automatic reconnect or retry. Existing Python credential behavior deliberately unchanged.
- [x] Node transport boundary tests, CI pending. Actual browser/noVNC handshake, desktop resize/input, credential failure, cleanup and tab persistence tests pending M3.1e.2/M3.1f. noVNC dependency logging itself and browser devtools may expose URL details; ticket is one-use and short-lived. Initial viewer scales viewport but does not request remote resize. No real desktop or release activation.

CI 47255575149 and 47255575048 passed all ten jobs on 0e54a82, including Rust VNC transport boundary tests, TypeScript and frontend build.

### M3.1e.2 — Browser RFB protocol and lifecycle fixture
- [x] Add disposable loopback synthetic RFB 3.8 server with credential-required/reject branch and fixed 64x48 true-color raw framebuffer, protocol event records and bounded reads. Real Chromium/static export/noVNC via actual Rust ticket, WebSocket and verified OpenSSH. Test rendered canvas pixel, keyboard and pointer messages, credential-required error, fresh ticket after manual reconnect, tab deactivation/close, no terminal-delete call, storage checks and reload. Reuse existing Linux browser fixture and dependencies, no Python production changes. CI pending.
- [ ] Real graphical desktop, VNC password success, extended desktop resize, additional browser/native runtime acceptance remain separate. Fixture is synthetic and protocol subset only; actual noVNC behavior must be proven by CI. No feature default changed.

M3.1e.2 CI 47262904560 on 829e70a: five jobs passed; Linux failed in new VNC browser fixture at broad stage "saved credential and explicit VNC tab" after ~30s. Existing browser vault password/PEM and SFTP/SSH tests passed. Exact failing suboperation unavailable from original log. M3.1e.2-fix1 replaces triple-click port edit with explicit keyboard select-all/clear/type/readback, waits for visible SSH activity before click, verifies exact saved record, actual host probe response and trusted fingerprint, scrolls enabled action into view and reports fixed sanitized substage names. No test removed, no production code changed; rerun pending. Root cause of initial timeout not confirmed.

M3.1e.2-fix1 CI 47271495476 on 1b5d122 passed all six runtime jobs. Linux log confirms real Chromium/noVNC synthetic RFB pixels, keyboard/pointer, fresh tickets, manual reconnect and tab teardown passed. Initial timeout cause remains unconfirmed. Codex 47271495416 passed three x86_64 jobs, ARM64 cancelled again (previous ARM64 positive runs remain evidence, no current pass claimed).

### M3.1f.1 — Real graphical X11 VNC acceptance fixture
- [x] Add isolated Xvfb 320x240x24 + Tk window + x11vnc password-protected loopback fixture, generated disposable 8-character legacy VNC password masked in logs, private auth file, Xauthority, no TCP X server, process cleanup. Install runner-only apt dependencies; no production package changes.
- [x] Reuse actual Chromium/noVNC/Rust ticket/WS/verified OpenSSH browser pipeline with separate saved fixture credential; successful VNC password authentication, actual X11 click and keypress change window colors and canvas pixel updates, manual password re-entry and new ticket on reconnect, no storage of VNC password or tab, close/reload checks. Original synthetic test remains required.
- [ ] CI pending. This is a real headless X11 graphical application rather than a full desktop environment, not macOS/Windows VNC server or WAN performance. VNC legacy DES auth is weak, tunnel/HTTPS required; no real credentials. Remote desktop resize and cross-platform manual acceptance still pending. Package versions follow disposable Ubuntu runner's repositories; not a reproducible pinned desktop image.

M3.1f.1 verified on c2f2549: Rust CI 47276069457 six jobs and Codex 47276069463 four jobs passed. Linux actual Xvfb/x11vnc password authentication, pointer/key-driven color changes and reconnect passed; previous synthetic browser test passed too.

### M3.1f.2 — Rust VNC display controls and remote resize negotiation
- [x] Separate toolbar for Rust viewer: local fit/native size, view-only, explicit opt-in remote resize (noVNC 1.7.0 public resizeSession), disconnect. Defaults reset each connection; view-only disables resize, stop disables resize before disconnect. Existing Python viewer unchanged. Remote resize request is not represented as success; noVNC handles server support/response and automatic fit after opt-in.
- [x] Extend synthetic RFB 3.8 fixture with negotiated ExtendedDesktopSize advertisement and bounded one-screen SetDesktopSize acknowledgement, actual Chromium canvas dimension verification and control interlock. Real x11vnc fixture tests read-only mouse suppression and restoration. CI pending.
- [ ] True remote desktop resize on a server with native resize support remains unverified; Xvfb/x11vnc test only input/rendering and view-only. Read-only is a frontend convenience, not a server-side security policy. Cross-platform acceptance remains pending.

M3.1f.2 verified on 83b35b8: Rust 47278761518 all six jobs passed; actual log confirms browser fit, view-only interlock, negotiated ExtendedDesktopSize, and real X11 read-only pointer suppression. Codex 47278761479 passed three x86_64 jobs, ARM64 cancelled with no available log. Earlier 47276069463 all four passed.

### M3.1g.1 — Native VNC admission and deployment acceptance guide
- [x] Add actual native loopback server route smoke with disposable RBAC/no vault: disabled route 404, opt-in invalid ticket 401, denied Origin, rejected legacy query, unauthenticated/viewer/operator/admin without vault ticket denial. Run Linux/macOS/Windows. Native Mac/Windows explicitly run VNC-filtered library tests excluding real_* Linux-only fixtures.
- [x] Document opt-in build/runtime flags, isolated DB and vault, operator acceptance matrix, separate Python path, rollback and limitations; add commented frontend flags. No production defaults changed. CI pending.
- [ ] Run native macOS 15 ARM64 milestone after default Intel CI completes; positive graphical/SSH acceptance on non-Linux hosts, actual resize-capable server and packaging still pending. No enterprise deployment requirements; personal use.

M3.1g.1 CI on 9668a11: 47285109142 Codex all four passed; Rust 47285109198 five of six jobs passed (Linux full VNC E2E, macOS 15 Intel native VNC and frontend/container/Secret Service). Windows VNC unit tests and native PTY smoke passed; only new VNC native service startup exited before readiness. M3.1g.1-fix1 uses existing Windows vault-init-private-dir CLI exactly as the passing PTY smoke does, then stores the disposable database in that protected child directory. The omitted private ACL setup is the identified fixture discrepancy and likely startup cause; the original backend output was suppressed, so exact startup error remains unconfirmed. Add sanitized startup stage markers; retain every admission assertion, no vault and no SSH dial. No production storage/ACL changes. CI pending; native ARM64 milestone after default CI succeeds.

M3.1g.1-fix1 and M3.1g.2 automated acceptance verified on 8fb8ee78a5be41f37b90c9334d9a27d77212e55d: Rust default CI 47288129961 six/six (Linux positive VNC E2E, macOS 15 Intel and Windows native smoke, each 12 VNC filtered tests); Codex 47288129867 four/four. ARM64 milestone Rust CI 47290187390 six/six; macOS job 144896447508 reports macOS 15.8.2, ARM64, aarch64-apple-darwin, 12 VNC filtered tests, native PTY and native VNC admission pass. Windows private-directory fixture repair verified. Automated VNC milestone complete, opt-in only. Positive native SSH/VNC graphical acceptance outside Linux, actual resize-capable server, WAN and physical devices remain separate operator gates. No release/merge or Python replacement approval.

## M3.2 — Personal-use feature parity audit

- [x] M3.2a: inspect mounted Python/Rust APIs and shared UI entrypoints at verified baseline 8fb8ee7; document functional alternatives, gaps and practical priorities in [rust-feature-parity.md](rust-feature-parity.md). Historical checklist entries are not proof of current status.
- [ ] M3.2b: make the shared UI backend-aware for remaining legacy calls and provide explicit unavailable states; no fallback of secrets or mutating requests to Python. Preserve Python default behavior.
- [ ] M3.2c: practical saved SSH profile and SFTP file management parity (runbook/import separately, no plaintext export or blind overwrite).
- [ ] M3.2d: session history/settings/agent API scope and native packaging decisions; use test evidence, not raw route counts, for completion. Real Codex inference remains gated independently.

M3.2a documentation baseline 55a4ced passed Rust 47292393916 six/six and Codex 47292393583 four/four. ARM64 milestone label removed; default Intel restored.

### M3.2b.1 — Backend-aware workspace entrypoints
- [x] Credential-free no-redirect /health gate before workspace mount; bind recognized engine to configured HTTP origin, reject unknown, abort/retry, invalidate on cross-tab backend URL change.
- [x] Guard home legacy preferences/updater, TabBar legacy saved SSH/transfer controls, select SSH/settings panels by actual engine plus Rust opt-in flags; no fallback to Python. Rust pane storage separately scoped by origin; Python old storage unchanged; original Rust VNC non-persistence retained.
- [x] Existing real Chromium VNC fixture checks seeded legacy pane isolation and no legacy API requests in Rust. CI pending.
- [ ] M3.2b.2: Python and unknown engine browser regression, first-run preferences, remaining shared calls and backend-switch behavior. No production backend changes, no merge.

M3.2b.1 Rust 47295476164 6/6 passed on be9b10a, 231 Linux library tests and both real VNC browser fixtures confirm no checked legacy calls and preserved Python pane state. Codex 47295476159 3/4 (ARM64 cancelled). M3.2b.2a adds real Rust first-run and controlled loopback Python/unknown/failed/redirect browser contract tests, retry and cross-tab origin change key isolation; stale axios origin guard and home updater/request cleanup. CI pending. Actual Python service and native packaging remain separate validation; no changes to Python runtime.

M3.2b.2a CI 47298316060 on d158e98 passed five Rust jobs; Linux browser suite reached cross-tab storage stage after prior contract/first-run stages succeeded, then outer 180s timeout. Codex 47298316097 3/4 (ARM64 cancelled). M3.2b.2a-fix1 uses real static same-origin peer instead of request interception, bounded navigation, verifies old storage, actual storage mutation, explicit navigation wait, new auth/health requests without old key and no premature new-origin contact. Adds sanitized substage markers. No production code changes, original timeout cause unconfirmed, CI pending.

M3.2b.2a-fix1 verified Rust 47306741889 six/six, real cross-tab key isolation and VNC pass; Codex 47306741878 3/4 (ARM64 cancelled). M3.2b.2b.1 replaces terminal WS 404/405 permanent-key fallback with explicit health-verified backend and ticket-only Rust transport, exact WS origin/path, abort/generation checks, per-mounted socket, and local safe HTTP(S) link handling. Python legacy transport preserved after positive identification. Pure and Chromium real Rust/synthetic ticket denial tests added; CI pending. Other legacy WS consumers/native bridge and broader parity still open.

M3.2b.2b.1 verified Rust 47310081193 6/6 and Codex 47310081190 4/4. M3.2b.2b.2 binds chat and legacy VNC/session SSE to workspace engine/origin, legacy WS helper validation, pending chat cancellation, rejects opposite-engine VNC tabs, restricts /exit fallback to Python same-origin. Added transport tests, CI pending. Positive full Python service and physical desktop bridge remain separate acceptance. Next M3.2c everyday SSH/SFTP functionality after CI.

M3.2b.2b.2 verified Rust 47318274975 six/six and Codex 47318275279 three x86_64 pass, ARM64 cancelled. M3.2c.1a adds owner-scoped SSH saved label rename: transactional verify/reseal with fresh nonce, expected label conflict, unchanged target and ID, metadata only, UI and real SFTP/browser regression. Storage tests cover nonce/AAD, stale lease/foreign owner; CI pending. Active VNC may disconnect on label change due to existing full metadata comparison. No endpoint/secret edits or import yet; next M3.2c.1b evaluate replacement and saved profile UX, then directory operations. No merge.

M3.2c.1a verified Rust 47321849709 6/6 and Codex 47321849657 4/4. M3.2c.1b explicit replacement with new secret, new UUID, pinned target fingerprint, authenticated old envelope and transactional delete+insert; capacity preserved and failed insert rolls back. UI requires fresh probe and confirmation, browser real SFTP after replacement/reload; storage tests stale lease/pin/label/rollback/full capacity. CI pending. Saved credential replacement is not remote password rotation or live login verification; existing SSH sessions may remain, VNC old ID invalidated. Import not implemented. Next M3.2c.2 directory creation.

M3.2c.1b verified Rust 47324373206 6/6 and Codex 47324373179 4/4. M3.2c.2 adds bounded single-directory mkdir using existing verified SSH and owner/lease/worker guards, canonical parent and no-overwrite checks; UI current directory child creation and refresh; actual OpenSSH API and Chromium regression. CI pending. SFTP v3 cannot make path validation atomic against concurrent remote swaps; on uncertain outcomes refresh, no automatic rollback. Next M3.2c.3 non-overwriting rename.

M3.2c.2 verified Rust 47326081287 6/6 and Codex 47326081307 4/4. M3.2c.3 same-parent file/directory rename using standard SFTP non-overwrite flags, canonical and metadata checks, explicit UI confirmation/refresh, real OpenSSH and Chromium regressions. CI pending. Remote concurrent path and server-specific no-clobber races remain; no automatic rollback/retry. Next M3.2c.4 nonrecursive delete.

M3.2c.3 verified Rust 47328105578 6/6 and Codex 47328105698 4/4. M3.2c.4 single-file unlink/empty-directory rmdir, exact path confirmation, existing path/type/lease guards, UI and real OpenSSH/Chromium regression, CI pending. No recursion, batch, shell or auto retry. Concurrent remote path changes and uncertain network outcomes remain; permanent deletion without recovery. Next M3.2c.5 navigation and file management UI.

M3.2c.4 verified Rust 47329828314 6/6 and Codex 47329828316 4/4. M3.2c.5a frontend SFTP navigation/breadcrumbs, search/sort, file metadata and current-directory upload defaults, clear stale state on scope change, helper and Chromium regressions. CI pending. Local search is loaded entries only; no server recursive search, pagination or bulk operations. Next M3.2c.5b refine transfer controls and unified file operation UI, then M3.2c.6 full file workflow E2E.

M3.2c.5a verified Rust 47331554627 6/6 on 83faed31; Codex 47331554703 three x86_64 pass, ARM64 cancelled. M3.2c.5b unifies upload entry (automatic single/chunked threshold, optional resumable small file), validates exact relative paths and bounded sizes before requests, locks active checkpoint destination, verifies chunk response identity, removes completed/aborted checkpoint from visible pending list, exposes explicit refresh and correct download mode labels. Allows zero-byte download already supported by Rust. Unit mode tests and actual browser small upload/invalid destination/refresh regression added; CI pending. No size-limit increase or backend changes. Next M3.2c.6 complete browser chunk/recovery/download/file lifecycle E2E; no automatic retry or remote cancellation guarantee.


M3.2c.5b verified on 0701bbf: Rust 47335791392 and Codex 47335791139 passed. M3.2c.6 verified on 24db063: Rust 47343535038 six/six, Codex 47343535047 four/four. Real Chromium/OpenSSH tests cover interrupted chunk upload, persisted checkpoint after reload, resume, range and small download, rename/delete and abandoned staging cleanup. The ranged download fixture checks the first range independently and the UI's full per-chunk verification success; it does not independently inspect the browser-saved final file. No bulk operations or credential import; physical/native acceptance remains open.

M3.2d.1a adds a Rust-only read-only terminal inventory in settings, explicit manual refresh, credential-free health verification followed by a header-authenticated non-redirecting GET, strict metadata parsing, scope invalidation and abort. Existing admin/operator/viewer access rules remain unchanged; successful list responses are no-store. Browser regression checks real local inventory and refresh. No attach, close, automatic tab creation, SSE or Python runtime changes. CI pending.

M3.2d.1a CI 47372225526 on 7b743ef: four/six jobs passed; frontend TS2322 due to widened Session.type and Linux 232/233 tests passed, offline Codex fixture failed to spawn with original sanitized error. Codex 47372226034 three x86_64 passed, ARM64 cancelled. M3.2d.1a-fix1 adds explicit Session return type and preserves numeric OS spawn error only (no paths or child output) for diagnosing recurrence. No retry, test suppression, workflow or policy changes. Root cause of intermittent spawn failure not yet established; CI pending.

M3.2d.1a-fix2 corrects the spawn helper's error contract to propagate std::io::Error to the Codex diagnostic; ordinary local execution continues to expose only a static sanitized error. This fixes the compile-time mismatch introduced in fix1. No change to process group admission, cleanup, or retry policy. CI pending.

M3.2d.1a-fix2 CI 47376085485: React and Windows/container passed, Linux and macOS test compilation failed with E0277 in ai_codex_process.rs (test-only caller of spawn_group). Codex 47376085488 three x86_64 passed; ARM64 cancelled. M3.2d.1a-fix3 explicitly sanitizes the io::Error at the test-only Codex process boundary, preserving its existing static error contract. The numeric offline diagnostic remains available; the original intermittent spawn failure has not been reproduced or explained. CI pending.

M3.2d.1a-fix3 CI 47381828085: five/six jobs passed, all 233 Linux library tests passed (including offline Codex); browser vault/SFTP passed, new session inventory stage failed with sanitized category other. Source inspection found single-element Puppeteer $eval used with an array callback; fix4 uses $$eval and adds sanitized substage markers. The precise exception was not logged, so the identified defect is a likely cause rather than confirmed runtime stack evidence. Codex 47381828076 three x86_64 passed, ARM64 cancelled. No production code or test assertions removed. CI pending.

M3.2d.1a-fix4 CI 47384813558 five/six passed; response metadata stage passed, rendered collection failed again. Remote readback showed the intended $$eval replacement was not applied: JavaScript String.replace interprets $$ as a literal dollar. Fix5 uses page.evaluate with document.querySelectorAll and Array.from, preserving the full rendered ID comparison without replacement-string dollar semantics. Codex 47384813552 three x86_64 passed, ARM64 queued at inspection. No production changes. CI pending.

M3.2d.1a-fix5 CI 47386619083: five/six jobs passed; real Session inventory response, rendered rows, repeat refresh and backend-aware browser suite passed. Linux later failed at AI settings model-probe status wait (rust-chat-browser-e2e.mjs:547). Source review identifies ambiguous first role=status selector after adding session inventory, which has its own live region. Fix6 adds a dedicated AI message selector and updates all existing AI status assertions to target it, preserving both accessible live regions. Codex 47386619090 three x86_64 passed, ARM64 cancelled. CI pending; full milestone acceptance remains open.

M3.2d.1a-fix6 verified on 0c7f4c0: Rust CI 47390483011 six/six, Codex 47390482770 three x86_64 passed, ARM64 cancelled. M3.2d.1b adds opt-in five-second visible-document polling in the mounted read-only inventory, single-flight requests, last refresh time, stop on authorization/error or storage identity change and cleanup on unmount; manual refresh remains available. Browser regression checks repeated polling and stopping, plus real operator SSH inventory and viewer denial. No auto-attach/close, no SSE, no background polling when hidden, no Python change. Polling is per open settings panel, not global tab lifecycle reconciliation; already admitted requests may finish after disabling polling. Foreign-operator isolation is not independently exercised by this browser fixture. CI pending.

M3.2d.1b verified on e3f429e: Rust CI 47460454140 six/six and Codex 47460454171 four/four including ARM64. M3.2d.2a adds Rust-only local case-insensitive conversation title filtering over loaded history, match counts, empty/clear UI, and explicit permanent deletion confirmation for both button and middle click. Python behavior and server APIs unchanged. Browser regression covers search, no matches, clear, cancel and confirmed deletion. Search does not index message content or query additional server pages; active conversation remains open even when filtered out. No AI title generation or suggestions yet. CI pending.

M3.2d.2a verified on 85071f6: Rust 47462165150 six/six, Codex 47462165151 four/four. M3.2d.2b.1 adds deterministic first-completed-prompt titles (48 Unicode scalar values, bounded UTF-8, whitespace normalized) in the same revision-checked storage transaction; nonempty existing titles preserved. Rust WebSocket emits authoritative persisted title before End when lookup succeeds. Existing untitled completed histories are not backfilled. No extra provider request, no Python change; explicit model-generated title remains separate pending work. Tests added for normalization, persistence and cancelled first turn. CI pending.

M3.2d.2b.1-fix1: CI 47469790042 passed 234 library tests and five/six jobs; real chat fixture failed because conversation_title now precedes End. Codex 47469789970 four/four passed. Update shared complete helper and explicit chat/managed-route assertions to verify exact title, conversation ID, retained first title across follow-up/reconnect and regenerated title after deletion. No production changes or weakened End checks. CI pending.

M3.2d.2b.2a adds consent-gated owner-scoped suggest-title REST endpoint, using only first retained user message prefix (512 Unicode scalars), existing Chat route and shared model semaphore, 20s inference deadline and periodic lease checks. Returns bounded suggestion without storage mutation. Mock provider tests verify exact input, authorization, consent, unchanged history and request count. Frontend integration and route revision revalidation remain pending. No Python changes. CI pending.

M3.2d.2b.2a verified on 1e31c4f: Rust CI 47472846594 six/six and Codex 47472846642 four/four. M3.2d.2b.2b adds Rust-only active-conversation AI title button, explicit disclosure/cost consent, editable native prompt and cancel-before-save; serializes history mutations and checks socket, origin, key, attempt and active ID before preview/save. Browser regression covers consent denial, preview cancellation and confirmed editable save. No Python behavior change. Model route revision pinning and cross-client compare-and-swap rename remain pending; already admitted model requests cannot be recalled. CI pending.

M3.2d.2b.2b verified on 4815c15: Rust CI 47474104385 and Codex 47474104345 succeeded. M3.2d.2b.3a captures the optional Chat route and managed profile registry revision for title suggestion, rechecking authorization and the stamp before provider dispatch, during inference and before returning the result. Implicit startup default routing is preserved. No storage schema or Python changes. Route change-and-restore between observations, separate key rotation, already dispatched provider requests and cross-client title CAS remain outside this change. CI pending; dedicated concurrent route mutation regression remains to be added.

M3.2d.2b.3a verified on 5cf72d3: Rust CI 47485167998 and Codex 47485167974 succeeded. M3.2d.2b.3b adds a real Rust HTTP/mock provider regression using a bounded event-controlled delayed title response, changes the Chat route after provider admission, requires HTTP 502 before releasing the provider and unchanged conversation history. No production changes. Managed registry concurrent mutation and cross-client title CAS remain pending. CI pending.

M3.2d.2b.3b verified on d80c5a6: Rust CI 47487618306 and Codex 47487618438 succeeded. M3.2d.2b.3c extends the real managed registry fixture to hold an admitted title request while replacing the same-name model endpoint and vault reference, keeping the explicit Chat route unchanged. Requires HTTP 502 before provider release and unchanged conversation. Existing recovery and reviewer checks retained. No production changes. CI pending; cross-client title CAS remains next.

M3.2d.2b.3c verified on dc43d94: Rust CI 47488495158 and Codex 47488495145 succeeded. M3.2d.2b.4a requires the original displayed title on Rust rename requests, compares it in the owner-scoped immediate SQLite transaction, and returns 409 on mismatch, 404 on missing/foreign conversation. Manual and AI suggestion saves submit the original title. Python requests remain unchanged. Adds storage and HTTP stale-write regression. This is expected-title CAS, not a monotonic revision: ABA and delete/recreate with identical title remain possible. Explicit conflict UX and browser concurrency acceptance remain pending. CI pending.

M3.2d.2b.4a verified on 9f82b86: Rust CI 47489700633 and Codex 47489700635 succeeded. M3.2d.2b.4b handles 409 for manual and AI title saves by refreshing only the current title under identity guards, showing a conflict notice and never auto-retrying writes. Adds two independent Chromium contexts exercising stale manual edit, winner preservation, readback and explicit subsequent save. Chinese conflict notice added. AI-preview-specific concurrent browser test remains pending; expected-title ABA limitations unchanged. CI pending.

M3.2d.2b.4b verified on acd0fa4: Rust CI 47491007792 and Codex 47491007749 succeeded. M3.2d.2b.4c adds independent browser contexts with an open AI title preview, concurrent manual rename, rejected stale acceptance (409), title readback and preserved messages, then explicit successful rename. No production changes. CI pending; expected-title ABA limitation remains documented. Next M3.2d.3 preferences after acceptance.

M3.2d.2b.4c verified on 2aea60c: Rust CI 47491874513 and Codex 47491874364 succeeded. Practical AI history/title milestone accepted within documented CAS limitations. M3.2d.3a exposes language and theme in the Rust settings panel using existing browser-global providers; no server preference writes or Python runtime changes. These two presentation preferences intentionally remain shared across engines; terminal-specific preferences will be separate. Browser regression covers immediate language/theme changes, reload and absence of legacy API calls. CI pending.

M3.2d.3a verified on 90fb29a: Rust CI 47493550528 and Codex 47493550529 succeeded. M3.2d.3b adds Rust-only browser appearance preferences, allowlisted local font stacks, 10–24px size, bounded line height, cursor style/blink and reset; default adaptive dimensions preserved. Existing terminals update options and refit without deliberate reconnect; new terminals read persisted values. Python uses unchanged defaults. Same-browser storage, no server write or cross-device sync. Browser fixture checks settings persistence and reset; direct rendered xterm and reload acceptance remain pending. CI pending.

M3.2d.3b verified on b20ca53: Rust CI 47496656077 and Codex 47496656083 succeeded. M3.2d.3b.1 adds Chromium xterm DOM-rendered font-size assertions (14, 20, reset to 14, persisted 18 after reload), and verifies no new terminal WebSocket is created by appearance edit/reset. No production changes. Cursor/font family/line-height visual verification and native platform acceptance remain separate. CI pending.

M3.2d.3b.1 verified on 9713bd4: Rust CI 47499924771 and Codex 47499924772 succeeded. M3.2d.3c.1 adds bounded Rust-only xterm scrollback presets 1000/5000/10000/20000, preserving 5000 default and existing browser preference schema compatibility. Applies to existing and new terminals; explicit consent before reducing via settings, appearance reset preserves scrollback. Browser fixture verifies persistence, cancel/accept and reset isolation; actual buffer eviction and native behavior remain unverified. No server log retention or Python change. CI pending.

M3.2d.3c.1 verified on b53cb8f: Rust CI 47500771352 and Codex 47500771441 succeeded. M3.2d.3c.2 adds default-off Rust-only copy on completed trusted mouse selection, checks current preference, focus and changed nonempty selection, uses browser clipboard with legacy fallback only when API unavailable, removes listeners on cleanup. No server transfer or Ctrl/Cmd+C change. Appearance reset preserves copy preference. Browser regression checks default, toggle and reset isolation; actual clipboard transfer, selection timing and native permissions remain pending. CI pending.

M3.2d.3c.2 verified on fc03322: Rust CI 47501681104 and Codex 47501681108 succeeded. M3.2d.3c.3a adds Rust-only copy shortcut modes: default selection-aware Ctrl+C or terminal-style Ctrl+C pass-through, explicit Ctrl+Shift+C copy (no selection is a no-op), Cmd+C selection copy retained. Existing browser paste path is unchanged; Python shortcut logic remains equivalent. Appearance reset preserves shortcut preference. Browser regression covers preference changes/reset; real clipboard and SIGINT frame acceptance remain pending. CI pending.

M3.2d.3c.3a verified on 2729e24: Rust CI 47502700139 and Codex 47502700014 succeeded. M3.2d.3c.3b adds Chromium clipboard permissions and real mouse/keyboard fixture with local harmless printf output, checks disabled selection copy, Ctrl+Shift+C clipboard, Ctrl+C text frame, enabled selection copy and no new terminal socket. CDP counts only fixed control frames, not arbitrary terminal contents. Native clipboard and actual process signal delivery remain separate. CI pending.

M3.2d.3c.3b on c8be5f3: Codex CI 47505574484 passed; Rust CI 47505574460 failed in clipboard E2E immediately after entering the clipboard stage (other error, sanitized log does not identify exact exception). All Rust unit/integration suites and React build passed. M3.2d.3c.3b.1 replaces Puppeteer clipboard permission aliases with explicit Chromium CDP grants scoped to the disposable browser context and adds granular sanitized stage markers. This is a targeted hypothesis, not a confirmed root cause. No assertions removed and no production changes. CI pending.

M3.2d.3c.3b.1 on c8bf78f: Codex CI 47506736876 passed; Rust CI 47506736736 failed after CDP permission grant succeeded, at fixture focus/print. Layout inspection confirms desktop Settings hides the terminal layer with display:none, although its xterm remains mounted. M3.2d.3c.3b.2 explicitly returns to Terminal activity, waits for visibility and helper textarea focus before typing, then returns to Settings for the existing locale/theme checks. Added stage diagnostics. Hidden-element interaction is the identified test defect; actual clipboard acceptance still requires CI. No production changes or removed assertions.

M3.2d.3c.3b.2 on ee6f5ca: Codex CI 47511572536 passed; Rust CI 47511572534 progressed through visible terminal focus and fixture output, then failed in disabled-selection clipboard stage (other). M3.2d.3c.3b.3 separates permission state, sentinel write/read, selection geometry and post-selection read; computes the exact fixture word range rather than the full terminal row; emits only fixed clipboard error categories and fixture equality outcomes. All previous acceptance assertions remain. No production changes. Root cause within this stage is not yet confirmed. CI pending.

M3.2d.3c.3b.3 on 1537f41: Codex CI 47512899389 passed; Rust CI 47512899403 failed before mouse selection, with focused=true, read=prompt, write=granted, sentinel write successful and sentinel read NotAllowedError. Chromium BrowserHandler::Disable resets overrides (https://chromium.googlesource.com/experimental/chromium/src/+/HEAD/content/browser/devtools/protocol/browser_handler.cc). M3.2d.3c.3b.4 keeps the granting CDP session attached throughout the clipboard assertions, requires read/write granted before the first clipboard operation, explicitly resets scoped permissions and detaches after the tests; outer browser cleanup handles failures. No production changes or removed assertions. Premature detach is the leading root-cause hypothesis; CI confirmation pending.

M3.2d.3c.3b.4 on f7156f6: Codex CI 47520141354 passed; Rust CI 47520141381 confirmed both clipboard permissions granted, sentinel read/write and disabled selection copy passed. Explicit shortcut stage failed an assertion without distinguishing clipboard mismatch from interrupt. M3.2d.3c.3b.5 uses native async clipboard for Rust explicit shortcuts when available, synchronous fallback only when unavailable (Python unchanged), replaces double-click word selection with real pointer drag over exact fixture text bounds, focuses xterm input, waits for asynchronous clipboard readback and separates interrupt assertion. No acceptance criteria removed. Exact prior assertion cause remains unconfirmed; CI pending.

M3.2d.3c.3b.5 verified on 55d5f11: Rust CI 47523565170 and Codex 47523565128 passed, including real clipboard/selection/interrupt frames. M3.2d.3c.4a adds default-on Rust-only browser paste confirmation for CR/LF (including a trailing newline); cancellation stops the original event before xterm, approval preserves native xterm paste handling, appearance reset preserves this preference. No content in prompt, Python unchanged. Chromium regression dispatches a clipboard event with harmless comments and checks cancellation/approval against terminal WebSocket frames. Native clipboard, programmatic input and real keyboard paste acceptance are separate; CI pending.

M3.2d.3c.4a verified on b3f10e8: Rust CI 47525148008 and Codex 47525148027 passed, including synthetic clipboard cancellation/approval. M3.2d.3c.4b extends Chromium acceptance with single-line event, native Ctrl+V trailing newline cancellation, settings disable/appearance-reset isolation, native multiline paste without confirmation when disabled, re-enable, explicit PTY bracketed paste mode and approved native Ctrl+V framing (ESC[200~ / ESC[201~), socket continuity and reload storage. Only fixed harmless comment fixtures and counters; no raw clipboard or arbitrary frames logged. No production changes. Native OS application acceptance remains separate. CI pending.

M3.2d.3c.4b on 22e174d: Codex CI 47526203315 passed; Rust CI 47526203380 passed prior clipboard tests and single-line paste, then failed native Ctrl+V trailing-newline cancellation assertion. Linux xterm may interpret unshifted Ctrl+V as ^V; Puppeteer keyup can also precede native clipboard dispatch. M3.2d.3c.4b.1 uses Ctrl+Shift+V with Chromium's explicit native Paste editing command, verifies actual clipboard roundtrip and exactly one trusted terminal paste event, retains dialog listener until expected dialog/frame and asserts exact counts. No production changes, no synthetic substitute for native clipboard test. Platform-default shortcut without CDP editing command remains unverified; CI pending.

M3.2d.3c.4b.1 verified on 14a0218: Rust CI 47527084750 and Codex 47527084743 succeeded, including trusted Chromium paste and bracket framing. M3.2d.3c.5a adds invalid/missing/malformed storage fallback checks for all nine terminal preference fields and actual rendered font default; restores saved preferences, opens real side-by-side terminals, verifies both render new font sizes without additional socket creation, resets appearance without resetting behavior, returns to single layout and retains existing reload checks. No production changes. Cross-tab synchronization, physical scrollback eviction and native app acceptance remain separate. CI pending.

M3.2d.3c.5a verified on cf68263: Rust CI 47528560386 and Codex 47528560265 passed. M3.2d.3c.5b adds shared BrowserContext peer page settings changes and actual rendered font propagation, real Linux PTY seq output (1400 lines), DOM scroll extent bounds before and after reducing capacity to 1000 with consent, verifies increasing capacity cannot recover discarded history, socket continuity and full preference object reload comparison. Python loopback contract checks Rust preferences do not alter legacy font or expose Rust paste settings. No production changes. Scroll extent is a DOM proxy, not inspection of xterm internal buffers; native application and actual Python backend remain separate. CI pending.

M3.2d.3c.5b on 25bf5b3: Codex CI 47529522136 passed; Rust CI 47529522160 failed before backend-browser script execution because the new peer declaration conflicts with an existing peer declaration in the same lexical scope. Vault/SFTP/SSH browser suite passed. M3.2d.3c.5b.1 renames the new peer to prefsPeer; no assertions removed or production changes. CI pending.

M3.2d.3c.5b.2 diagnosis on 1aea5e6: duplicate peer identifier fixed; Rust CI 47533379061 then passed cross-tab synchronization and 1400-line real PTY growth but timed out waiting for DOM-derived scrollHeight to represent reduced xterm scrollback. Codex CI 47533379040 passed. Replace the DOM geometry proxy with xterm 5.5 public active-buffer metrics (buffer.length/baseY and terminal.options.scrollback), exposed only as numeric data attributes in a dedicated NEXT_PUBLIC_WINKTERM_E2E build. Refresh after parsed PTY output and immediately after the dynamic option setter. Assert baseY trims to 1000 and remains 1000 after increasing capacity, with retained length unchanged and socket count stable. Add node --check before browser E2E to catch syntax errors early. No production feature behavior or acceptance coverage weakened; no terminal text/clipboard data exposed. CI pending.

M3.2d.3c.5b.2 CI result (411645b): Codex native CLI CI 47594168647 passed; Rust Backend CI 47594168646 failed at the broad stage 'restore saved values and open split'. All preceding vault/SFTP/SSH/VNC, clipboard, paste-safety, invalid-storage recovery and React build checks passed. The stage contained an immediate `assert.ok(splitSockets>=2)` directly after DOM render; WebSocket creation is asynchronous, so DOM presence does not guarantee the second socket has been observed. M3.2d.3c.5b.3 adds explicit stage markers, validates saved font fixture, waits for the second real terminal WebSocket after both terminals render, and asserts the socket delta rather than racing an immediate count. No assertion removed, no production behavior changed. CI pending.

M3.2d.3c.5b.3 CI on fded122: Rust CI #325 (47595030481), attempt 1, five/six jobs passed; Codex CI #75 (47595030483), attempt 1, succeeded. Actual Linux browser logs confirm split socket wait, two-terminal live font changes, reset, cross-tab synchronization and real PTY growth passed; timeout occurred at scrollback reduction. M3.2d.3c.5b.4 uses a separate same-context settings peer for explicit reduction consent and increase, keeping the measured terminal layout mounted and avoiding hide/show fit/reflow during measurement. Requires exact 1000 baseY, actual retained-row decrease, no recovered rows after increase and unchanged socket count; logs numeric before/after metrics on timeout. Same-tab reduction consent coverage remains earlier in the fixture. Layout interference is a hypothesis, not a confirmed root cause. No production changes or weakened acceptance. CI pending.

M3.2d.3c.5b.4 verified on 2c6627fb767f822faee5dcc0f99c624fc57f1f72: Rust CI #326 (47597932824) attempt 1 six/six and Codex CI #76 (47597932802) attempt 1 four/four, both pull_request on PR #1. Linux job 145919207304 confirms real PTY growth, explicit reduction consent, exact 1000 baseY, retained row eviction, no restoration on capacity increase, socket continuity, reload and subsequent VNC/AI browser acceptance. Earlier layout-interference hypothesis is consistent with this result but not independently proven. Automated terminal preference milestone complete; native device acceptance remains separate.

### M3.2d.4a — External agent compatibility boundary
- [x] Inspect actual legacy agent HTTP routes, CLI/MCP documentation, skill install guide and Rust route registration; record findings in [rust-external-agent-scope.md](rust-external-agent-scope.md).
- [x] Add live Rust HTTP negative checks for representative legacy onboarding, terminal, SSH, event and agent WS paths, both anonymously and with disposable administrator web access key. Require 404 and no redirects; expand shared browser legacy request detection to cover /api/agent. GET /ws/agent is only a route absence check, not a full WS upgrade test.
- [x] Verified on commit 0ff90f574e91f1b7da47877d57f4ea096d763004: Rust backend CI #327 (Run ID 47605997472, Attempt 1) and Codex native CLI compatibility CI #77 (Run ID 47605997538, Attempt 1) succeeded.

### M3.2d.4b — External Agent integration scope decision
- [x] Confirm external Agent integration is required by previously accepted architecture decisions #73 and #77; implement through Rust Agent Worker Protocol + Managed Tool Registry/Policy + MCP Adapter, not a clone of legacy Python /api/agent or /ws/agent.
- [x] Record transport, identity, permission, approval, secret-scope and compatibility boundaries in [rust-external-agent-scope.md](rust-external-agent-scope.md).
- [x] Keep this milestone documentation-only; no new execution endpoint or public network exposure.
- [x] Rust backend CI #328 (Run ID 47609041327, Attempt 1) and Codex compatibility CI #78 (Run ID 47609041325, Attempt 1) succeeded for commit 8d31a6961539e85c43795952891818c0cebdf997.

M3.2d.4c verified on commit c516df112df8a68c7d4a71c3d19b366fbbf6b2be: Rust backend CI #329 (Run ID 47610348253, Attempt 1) and Codex native CLI compatibility CI #79 (Run ID 47610348260, Attempt 1) both succeeded for the exact pull_request commit.

### M3.2d.4c — Agent Worker Protocol v1 design
- [x] Define server-generated Agent/Worker/Run/Workspace/Session/Host/Task/Controller identities and trust boundaries.
- [x] Define versioned command/result/event/fault envelope, sequencing, lifecycle state machine and direction-specific event ownership.
- [x] Define Worker stdio process boundary and explicitly separate it from browser Terminal WebSocket/Session IPC.
- [x] Define Tool request, Policy/approval binding, redaction, resource/backpressure and failure semantics.
- [x] Keep this milestone documentation-only; no runtime endpoint, dependency, process launch, credential or Python behavior changes.
M3.2d.4d verified on commit 41883e0660e2bb98ae937f84574427e5586e3fe3: Rust backend CI #330 (Run ID 47612728757, Attempt 1) and Codex native CLI compatibility CI #80 (Run ID 47612728751, Attempt 1) both succeeded for the exact pull_request commit.

### M3.2d.4d — Worker process supervision design (R01 historical checklist; R02 reopened)
- [x] Define executable resolution, argument handling, Workspace filesystem grants and race-resistant path boundaries.
- [x] Define environment/handle allowlist and run-scoped secret delivery; keep WinkTerm vault credentials inside Managed Tools.
- [ ] R01 mandatory OS sandbox proposal superseded by #039; reconcile provider with separate-process/IPC baseline, optional hardening only after separate approval.
- [x] Define explicit network profiles, resource accounting, graceful/forced process-tree shutdown and reaping semantics.
- [ ] Verify baseline process/IPC lifecycle and managed authorization admission; never silently downgrade an explicitly selected stronger profile.
- [x] Keep this milestone documentation-only; no runtime launcher, dependencies, permissions, credentials or Python behavior changed.
### M3.2d.4e — Managed Tool Registry and Policy Engine design
- [x] Define immutable versioned Tool registrations, strict input/output schemas, effects, limits and availability gates.
- [x] Define action-specific capability and risk taxonomy for Terminal, SSH/SFTP, Git and Docker.
- [x] Define Global/Workspace/Agent Policy precedence, deny-wins semantics, fail-closed defaults and revision rechecks.
- [x] Define exact-context, digest-bound, expiring, single-use approval and concurrency behavior.
- [x] Define redaction, audit metadata, idempotency, unknown outcomes and shared MCP adapter boundary.
- [x] Keep this milestone documentation-only; no runtime Tool, route, Policy store, UI, dependency, credential or Python behavior changed.
### M3.2d.4f — Agent Worker Protocol Parser
- [x] Choose one wire framing format: 4-byte big-endian length-prefixed UTF-8 JSON; enforce 1 MiB frame and 64 KiB read-chunk bounds.
- [x] Add incremental decoder with fragmentation/coalescing support and strict EOF truncation detection.
- [x] Add strict v1 envelope parsing, run binding, message-kind validation, direction-specific Worker event allowlist and controller-event forgery rejection.
- [x] Add monotonic sequence guard rejecting duplicates, gaps and replay/out-of-order messages; Default starts at sequence 1.
- [ ] Complete logical request correlation and replay protection. Existing parser only verifies request_id presence and syntax.
- [x] Add adversarial unit tests for malformed/oversized/empty/truncated frames, unknown fields/version, run mismatch, forged events and sequence violations.
- [ ] Run formatting, Rust unit tests, workspace checks and CI; protocol module is not connected to a process launcher or network route.
### M3.2d.4g — Platform Provider contract and Fixture Worker
- [x] Add a platform-neutral provider trait and structured capability report; no OS sandbox is claimed or implemented yet.
- [x] Add fail-closed admission validation for filesystem, process-tree, resource, network and executable identity controls.
- [x] Add a protocol-only fixture Worker that emits one bounded worker.ready frame and drains bounded stdin without executing commands or tools.
- [x] Add seven unit tests for complete capability admission and fail-closed rejection.
- [ ] Verify fixture binary protocol behavior and run native Rust checks/CI on Linux, Windows and macOS 15.
### M3.2d.4h — Local Worker Supervisor
- [x] Add controller-owned run lifecycle state machine with explicit legal transitions.
- [x] Require process exit, descendant reaping, pipe closure and temporary-data cleanup evidence before terminal completion.
- [x] Distinguish stop requested from cancellation completed; retain stopping state when termination is unconfirmed.
- [x] Add eight lifecycle unit tests for invalid transitions, idempotent stop, incomplete reaping and cleanup failures.
- [ ] Complete native process lifecycle and bounded IPC supervision after protocol/provider corrections; keep production launch disabled until native lifecycle and managed authorization acceptance passes.

M3.2d.4h-R01 verified on b87fd37066488d0ece1b026452af401674854d0a: Rust CI #336 (47617466961), attempt 1, six/six; Codex CI #86 (47617466956), attempt 1, four/four. Linux job 145980766153 passed 261 library tests, including Worker protocol/provider/supervisor tests. This validates the lifecycle model, not native containment. M3.2d.4h-R02 fixes a review finding: failure could be recorded before temporary-data cleanup. Share the complete evidence guard across Exited/Failed/Cancelled; add two regressions covering each incomplete evidence flag, forced termination, preserved state and later confirmed completion. No process launch or network/permission changes. CI pending. Next M3.2d.4h follow-up: bounded pipe supervision and native containment; keep actual launch disabled until sandbox acceptance.

## R03 — Output accounting and monotonic deadlines

R02 passed Rust CI #337 (47621507456) and Codex CI #87 (47621507414) on 65d27b8e83a172975299f5f935d3dd7236818c96. R03 adds worker_budget.rs with cumulative stdout/stderr and combined byte limits, sticky output faults, monotonic startup/idle/absolute run deadlines, and eight deterministic tests. Validated activity only refreshes idle after readiness; duplicate readiness does not reset idle. Limits are caller supplied, not production defaults. No actual pipe reader, rate limiter, OS resource enforcement or launcher is connected. Native containment and bounded pipe integration remain open.

## M3.2d.4h-R04 — Bounded fixture pipe reader

R03 verified on cac6bd017626d513066d11cad7bcaee3956eecb7: Rust CI #338 (47630014700) and Codex CI #88 (47630014786), attempt 1, both success. Add worker_pipe.rs with concurrent bounded async reads, cumulative byte accounting, monotonic deadline checks during idle and flood, strict frame/sequence checks, and fixture-only ready observation. Stderr is counted and discarded, never logged. EOF on both streams is not process exit evidence. Five unit tests and one Cargo-built fixture subprocess integration test are added. This is deliberately fixture-only: no production handshake authority, tool dispatch, rate limiting, native containment or supervisor launch. Next R05: integrate stop/cleanup ownership and test abnormal fixture process exits; native containment and measured resource profiles remain open. CI pending.

## M3.2d.4h-R05 — Scrollback browser acceptance repair

R04 d31944dacf7a52c818c2950b1374cf31fa34e164 passed Codex #89 (47630765369), and Rust #339 (47630765340) passed five of six jobs. Linux job 146022554693 passed 276 library tests, the actual fixture pipe integration, Clippy, advisory report, release build and preceding live acceptance; failed at Browser credential vault and VNC E2E, stage real PTY scrollback growth (20-second timeout), skipping subsequent AI browser E2E. The broad stage did not identify focus, input delivery, marker or buffer metrics as the exact failing predicate. R05 adds visible textarea/document focus verification, a real shell roundtrip with a distinct non-echoable ready marker, one actual Enter frame per fixture command, separate completion-marker and buffer-metric stages, and numeric-only failure diagnostics. Keeps 1400-line PTY output, minimum baseY 1300, exact 1000-line eviction, no history restoration and socket continuity assertions. No retries of the growth mutation, no longer wait timeout, no runtime changes or disabled tests. Input synchronization is a hypothesis; CI must validate. Previous R05 cleanup work is deferred to R06 after both required CIs succeed.

## M3.2d.4h-R06 — Fixture direct-child termination and reaping

R05 verified on 2c7d9cfe04c40d74a414fae0c9abbda3d889817d: Rust CI #340 (47631773818) and Codex CI #90 (47631773774), attempt 1, all ten jobs successful. Linux log confirms 276 library tests and the real PTY marker, scrollback growth, eviction and no-restoration stages. This is consistent with the R05 synchronization hypothesis, not proof of the original timeout cause. R06 refactors the existing fixture integration test into a single child-owning harness with bounded wait, explicit start_kill/wait, cancellation handling and direct-child exit-status observation. Adds fixed non-privileged fixture modes for early exit, nonzero exit after ready, truncated framing, stderr overflow and idle stall; retains normal behavior. Seven integration tests (six new) exercise real subprocess cleanup and distinguish pipe EOF from successful exit. Cleanup failure remains an error; kill_on_drop is only a fallback. No production process launch, descendant reaping guarantee, OS sandbox, runtime route, dependency or Python change. Native lifecycle containment, full protocol correlation and managed authorization remain unimplemented. Before any native provider is implemented, reconcile earlier mandatory OS sandbox wording with the accepted separate-process/IPC baseline: OS sandbox hardening is an optional architecture decision, not established by the fixture. Do not describe a same-user process as a sandbox. Next R07: review and reconcile the launch/provider contract before native process supervision. CI pending.

## M3.2d.4h-R07 — Terminal appearance reset race repair

R06 92e9315371eab117d0cf91ab4382466b9a75e624 passed Codex #91 (47634692345), Rust #341 (47634692195) five of six jobs; Linux job 146035004612 passed all seven direct-child fixture tests, compile, Clippy, advisory report, release build and preceding live tests. Browser credential vault and VNC E2E failed at reset appearance keeps behavior settings (20-second timeout); subsequent AI browser E2E skipped. The stage covered both persistence and rendering, so the exact timed-out predicate was not recorded. Code review confirmed a stale-render overwrite risk: reset used behavior fields from React's render snapshot instead of latest persisted preferences. R07 reads current normalized storage at reset time, adds a deterministic stale-render regression (unnotified fixture storage write, asserts previous UI state, reset must preserve all four newer behavior values), and splits split-terminal reset acceptance into mounted-control precondition, persisted settings, updated controls and both actual rendered font sizes. Diagnostics contain only preference booleans/numbers and visible font sizes. No weakened checks, longer timeout, disabled security tests, new dependencies, Worker runtime or Python changes. The stale-render issue is confirmed by inspection; its causal relation to CI #341 remains unproven pending repeat validation. Other field edits retain their existing snapshot semantics; review separately if necessary. Next R08: reconcile mandatory OS sandbox design/provider with accepted independent process/IPC architecture, only after current required CIs pass. CI pending.

## M3.2d.4d-R02 — Restore accepted architecture

R07 verified on 727f1aa04221d99106cd13ed1c20116875f58bd0: Rust CI #342 (47635548628) and Codex CI #92 (47635548623), attempt 1, all ten jobs succeeded. The earlier SandboxRequired design was an unapproved expansion of decisions #039/#040/#070. [Corrected process supervision contract](rust-agent-worker-sandbox.md) restores separate same-user processes and local IPC, no extra IPC token, Worktree/shared workspace, managed Policy and GUI-detach semantics; optional OS hardening needs a separate decision. Reopen 4d design verification, 4e contract review, 4f full parser/state-machine/correlation and 4g provider contract/native fixture acceptance. 4h fixture-only progress retained, not full lifecycle completion. Next after R02 CI: M3.2d.4f-R03 parser review/implementation; then M3.2d.4g-R02 provider alignment and M3.2d.4h-R08 native lifecycle integration. Existing production launch remains disabled. This is a documentation correction, not a relaxation of existing runtime checks. CI pending.

## M3.2d.4f-R03 — Terminal framing faults and strict JSON

4d-R02 verified on 6bad9bd881f23cb5893a1c740da5f29f56da3482: Rust CI #343 (47636609103), Codex CI #93 (47636609166), attempt 1, both successful. R03 latches the first framing error, discards all frames from a failing feed, clears incomplete state, seals on clean or truncated EOF, and prevents resuming the same decoder. Direct envelope parsing independently rejects empty/oversized input, invalid UTF-8/JSON, trailing data, duplicate decoded object keys at all nesting levels, non-object payloads and control/whitespace timestamp bytes. Uses existing serde/serde_json with normal recursion limit and sanitized errors. Nine new regression tests and updated previous zero/oversize test. The timestamp remains diagnostic printable ASCII, not full RFC3339 validation. Atomicity is per feed, not retroactive across earlier accepted feeds; caller must terminate the run on any protocol/validation fault. Full typed payload schemas, handshake state, bounded logical ID replay protection and outstanding request correlation remain open for 4f-R04; do not mark 4f complete. No launch, authorization, route, dependency or Python change. CI pending.

## M3.2d.4f-R04 — Bounded inbound correlation and readiness guard

R03 verified on 9bd27d40721852ed752de7391b47afdcebe7df27: Rust CI #344 (47638373947) and Codex CI #94 (47638373936), attempt 1, all ten jobs successful; Linux job 146046764366 passed 285 library tests, including 21 protocol tests, and seven fixture process tests. R04 adds an independent controller-owned InboundGuard over strict envelope parsing and sequence validation. Requires a schema-checked worker.ready observation followed by explicit controller confirmation; rejects pre-confirmation messages, repeated readiness, duplicate logical message IDs and unsolicited/replayed responses. Correlates result/fault to outstanding controller commands once; Worker tool proposal IDs use a separate direction namespace and remain reserved after controller response. Fault seals guard; pending IDs are retained for reconciliation, not automatic retries. Provisional hard ceilings: 4096 inbound message IDs, 1024 lifetime request IDs and 64 pending request IDs per direction, configurable lower; no eviction. Eleven new tests. This is bookkeeping only: no actual command sender, handshake negotiation authority, complete typed payload/Task schema validation, approval or dispatch integration. The existing fixture pipe reader remains fixture-only and is not wired to this guard. Full per-kind schemas and controller integration remain open; do not claim 4f completed. Next 4f-R05: typed event/result payload contracts and Task-bound proposals, then 4g-R02 provider alignment. CI pending.

## M3.2d.4f-R05 — Strict managed payloads and Task correlation

R04 verified on 17df4f86d92a7fecd1cf8afc77a604a6929edc31: Rust CI #345 (47639797727) and Codex CI #95 (47639797769), attempt 1, all ten jobs successful. R05 adds strict inbound typed event/result/fault payload validation inside InboundGuard, controller-only Task registration/retirement, bounded lifetime Task IDs, per-request Task binding and mismatch rejection before consuming a pending response. Seven new regression tests cover forged/retired Tasks, wrong-Task responses, malformed or extra payload fields, observation schemas and byte bounds, pending-request retirement and Task capacity. Existing basic validate_worker_message and fixture pipe reader remain lower-level and fixture-only; no real Worker dispatch or outgoing command integration. Task observations do not prove actual task or subagent lifecycle; full Tool schemas, policy, capability negotiation and runtime integration remain open. Provisional 256 Task IDs, 4096-byte summaries, 16384-byte output delta, 128 top-level parameter fields; not measured production limits. No dependency, route, Python or runtime launch change. Next review integration and provider alignment (M3.2d.4g-R02) after CI; keep 4f open for full controller transport acceptance. CI pending.


## M3.2d.4g-R02 — Correct provider contract to accepted process/IPC baseline

R05 verified on 5555164df76dae71a575e12a6ccb5020a1713468: Rust CI #346 (47642950488) and Codex CI #96 (47642950482), attempt 1, all ten jobs successful. Replaces experimental SandboxRequired/Filesystem/Network/CPU-memory admission with observational ProviderCapabilities for private stdio pipes, owned direct-child handle, POSIX process group/Windows Job Object/equivalent containment, assignment before child execution, group termination, direct-child exit observation and pipe closure. Tracked-descendant observation is explicitly best effort, not a universal containment guarantee. Optional filesystem/network/CPU/memory hardening is separate informational state and does not gate same-user baseline. Provider inspect remains non-launching. Eleven tests cover supported mechanisms, missing lifecycle controls and optional-hardening separation. Worker supervisor comments aligned. No native provider, spawn, IPC, process termination, sandbox, route, dependency, Python or production Worker launch is implemented. Next M3.2d.4h-R08: native lifecycle integration and per-run evidence, only after separate OS acceptance. CI pending.


## M3.2d.4h-R08 — Native fixture process-group / Job Object integration

R02 provider alignment verified on 1d50a9e3ff78ce8674a6985dbe5e6131b735d4d1: Rust CI #347 (47656495552) and Codex CI #97 (47656495592), attempt 1, all jobs successful. R08 adds a fixed-mode native Worker fixture launcher behind the corrected Provider contract. Linux/macOS launch into an owned POSIX process group; Windows uses the existing Win32 CreateProcessW path with PROC_THREAD_ATTRIBUTE_JOB_LIST applied at process creation. All modes use an explicit fixture executable, fixed argv, cleared/fixed environment, private stdio pipes and no shell. Adds a descendant fixture that waits for a release marker and would write a delayed marker; the supervisor must terminate the group/job after the parent exits. Linux now verifies /proc group emptiness while keeping the leader unreaped and requires two consecutive observations; macOS uses existing proc_listpids leader-only verification; Windows requires Job Object ActiveProcesses == 0. Integration tests cover normal output/exit, early exit, nonzero exit, truncated frame, stderr budget overflow, deadline, cancellation and descendant cleanup. Rust CI gains native fixture integration on macOS 15 and Windows; Linux already runs all targets. No production Worker route, executable resolver, managed authorization/Task dispatch, graceful-stop protocol, OS sandbox, dependency or Python change. Live startup/idle deadline enforcement and controller-owned per-run evidence integration remain open; production launch stays disabled. CI pending.


## M3.2d.4h-R10 — Windows direct-child exit and fixture cleanup

R10 verified on 118cd7aa44fb364438a8f8bc8e92ba44b4527582: Rust backend CI #350 (47660720851) and Codex native CLI compatibility #100 (47660720873), Attempt 1; all six Rust jobs and all four Codex target jobs succeeded. Windows native fixture now observes Job Object ActiveProcesses reaching zero and separately waits for the owned direct-child handle to become signaled. The cancellation fixture retries only transient Windows sharing/lock violations for at most three seconds; persistent locks remain failures. No production Worker launch, authorization dispatch, dependency, OS sandbox or Python change.

## M3.2d.4e-R01 — Managed Tool Registry and authorization contract review

R10 is verified on the commit above. R01 reviews the existing `ai_tool.rs`, `ai_approval.rs`, `ai_ws.rs`, `ai_target.rs`, `worker_protocol.rs`, `terminal.rs`, `ai_local_exec.rs` and `ai_ssh_exec.rs` against the accepted Worker protocol and lifecycle contract. It records that Chat currently has a socket-bound, single-use terminal approval flow, while Worker `tool.requested` only has generic envelope/Task/request validation; there is no server-owned per-Tool Registry, strict per-Tool parameter schema dispatch, Worker-bound approval digest, generic Policy adapter or user-priority Session Input Coordinator. The existing local/SSH executors are not a generic Worker Tool adapter.

Adds `docs/rust-agent-managed-tool-registry.md` as the implementation contract: immutable built-in descriptors; exact Tool/schema validation; controller-resolved run/Task/target identity; deny/read-only/ask precedence with sensitive default-deny; approval bound to canonical parameters and complete run/Task/owner/target/Policy context; one-shot authorized dispatch; user-priority Session arbitration; bounded typed results and no automatic replay after unknown outcomes. No runtime code, route, dependency, Python behavior or production Worker launch changes. This is a design/contract milestone, not a claim that authorization is implemented.

R02 implemented immutable Registry descriptors and strict typed parameter/result validation. See the R02 implementation record below.


## M3.2d.4e-R02 — Immutable Managed Tool Registry and strict schemas

R01 was verified on commit 0671b44a32d77989f3a3075ea60a284077a69b4c: Rust backend CI #351 (47668040416) and Codex native CLI compatibility #101 (47668040561), Attempt 1; all six Rust jobs and all four Codex platform jobs succeeded.

R02 adds `backend-rust/src/managed_tool_registry.rs`, exports it from the crate and records the contract implementation. Tool descriptors are immutable and crate-registered only; exact name/schema-version lookup distinguishes unknown Tools from unsupported versions. The registry revision is a deterministic SHA-256 digest of sorted descriptors. Recursive closed-world parameter and result schemas enforce required/optional fields, reject unknown fields and wrong types, and bound string/enumerated values, integer/number ranges, arrays, nesting and serialized payload size. Duplicate descriptor keys and registry capacity overflow fail closed. Nine unit tests cover lookup, duplicate/capacity limits, revision stability, parameter/result validation and invalid definitions.

The built-in registry is intentionally empty. The descriptor's adapter ID is metadata only; no adapter presence check, Policy, approval, Worker transport integration or dispatch exists yet. Existing Chat terminal proposal/execution behavior is unchanged. No new dependency, route, native process launch or Python backend change.

Next M3.2d.4e-R03: implement deny/read-only/ask Policy evaluation and risk-class precedence, with no dispatch path. CI pending.
