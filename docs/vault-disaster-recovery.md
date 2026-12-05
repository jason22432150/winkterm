# WinkTerm Alpha — Offline vault disaster recovery

Scope: Rust backend only. Use updated binaries; do not use legacy Python
deployment or an earlier Rust binary to open a recovered database. This
procedure assumes trusted local storage and an offline maintenance window.
Do not expose the Alpha service publicly.

## 1. Preparation

- Stop every WinkTerm process and external SQLite writer. Preserve the
  current database, WAL/SHM files, configuration and matching key material.
  Do not copy only the main file while a database is live.
- Maintain at least two independently stored verified encrypted archives,
  the matching 32-byte SSH vault master key and the independent 32-byte
  backup key. Store keys separately from archives; retain old matching keys
  after rotation. Native key-store items must be backed up independently.
- Use a trusted private local directory, on a filesystem supporting hard
  links, with sufficient free space and memory. Unix private directories
  should be owner-only; on Windows configure restrictive parent ACLs before
  creating any files. Prefer native key storage on Windows; existing
  key-file and live database ACLs are not automatically validated.
- Use a separate working path and an unused output filename. Never overwrite
  the current database or its SQLite sidecars. Do not remove lock sidecars
  during use. The existence of a lock sidecar alone does not mean a lock
  is held.
- Configure WINKTERM_DB_PATH and the matching WINKTERM_VAULT_* key source.
  Configure a distinct WINKTERM_VAULT_BACKUP_* source for encrypted archives.
  Do not put secret bytes or tokens in command arguments, shell history,
  issue reports or CI logs. Supply environment configuration through
  a protected local service configuration or secret manager.

## 2. Create and verify a backup

With WINKTERM_DB_PATH pointing at the stopped original database:

    winkterm-rust vault-backup-encrypted --output NEW_ARCHIVE.wkb

This copies a bounded consistent SQLite image into memory, validates
the SSH vault and encrypts the full snapshot. The command refuses an
existing output. The current Alpha limit is 64 MiB of SQLite pages;
peak memory is larger. No plaintext SQLite staging file is used for
encrypted backup.

Set WINKTERM_DB_PATH to the new archive, retain its matching keys:

    winkterm-rust vault-verify-encrypted

This authenticates the whole archive, validates its SQLite image and
checks every SSH credential envelope. Verification does not start the
server or activate a restored database. Successful verification does
not prove backup freshness or include external configuration or remote
files. Copy the encrypted archive to independent protected storage and
verify the copy with both keys. Record backup date, binary version and
key identifiers (never actual secrets) in your protected inventory.

## 3. Recover to a new database

Select a trusted known-good archive and matching keys. With
WINKTERM_DB_PATH pointing to the archive, run verification first, then:

    winkterm-rust vault-restore-encrypted --output NEW_RECOVERED.sqlite3 --confirm-offline

The command authenticates before writing, stages privately, adds a
pending recovery marker, and publishes a new database without replacing
any existing destination. The normal server must refuse to start until
recovery activation. The original archive is retained unchanged.

Set WINKTERM_DB_PATH to the recovered database:

    winkterm-rust vault-verify

This checks its structure and encrypted credentials. It does not clear
the pending marker. Keep the original database and archive offline.

## 4. Rebuild authorization and trust

A genuine older archive can contain outdated authorization or credentials.
Reconstruct the current account allowlist independently, not from the
archive. Generate a new random API token and configure exactly one new
RBAC administrator ID with WINKTERM_RBAC_USERS_JSON, using protected
configuration. Leave WINKTERM_WEB_ACCESS_KEY unset or empty. Do not reuse
historical IDs or tokens; the program can only detect known snapshot
identities and token digests. Keep WINKTERM_DB_PATH pointing to the
quarantined recovery database, and keep the matching vault key.

    winkterm-rust vault-recovery-activate --confirm-fresh-admin-reset-trust

This is an explicit offline transaction: revoke known historical accounts,
clear old token digests, discard host pins and SFTP checkpoints, record
the new admin digest and clear the pending marker. Encrypted credentials
and their original owner IDs remain. Historical SSH credentials may also
have been revoked on remote hosts; verify with remote administrators and
rotate as necessary. Remote staged SFTP files are not deleted automatically.

Start only the recovered database on loopback with the new administrator
configuration. Check authentication and authorization, then provision
approved old owners with fresh API tokens through the supported admin
rotation flow. Never reassign an old owner ID to another person. Check
host fingerprints independently before re-pinning. Review audit history,
remote staged uploads, and model routes; do not restore obsolete tokens
or old host pins wholesale. Keep the old database isolated.

## 5. Interruption, verification failure and rollback

- If backup stops before publication: the intended output may be absent.
  Stop all maintenance processes, inspect the specific orphan staging
  directory, and retry with a new output path. An encrypted backup orphan
  should contain only an encrypted archive, but verify before trusting it.
- If restore stops before publication: an orphan can contain SQLite
  metadata and encrypted SSH envelopes. Do not start it or assume it is
  complete. Keep its permissions restricted and retry from the original
  archive. The tested pre-publication interruption occurs after the
  quarantine marker was committed; an earlier interruption may leave an
  incomplete image without that marker. Never treat any orphan as a live DB.
- If a final file exists after an error (including directory sync failure):
  verify it with the appropriate command and matching keys. Do not
  overwrite it or assume the operation completed. Use a new filename for
  a fresh attempt.
- If authentication or integrity verification fails: preserve the archive,
  check the selected key identifiers and use an independently verified
  backup. Do not attempt to bypass GCM authentication or edit the archive.
- If recovery activation fails or is interrupted: keep the service offline.
  Review the recovery error and database state. Retry only if activation
  remains pending; a committed activation is intentionally not repeatable.
- Only remove a specifically identified orphan after confirming that no
  process owns it and that it is not needed for evidence or recovery.
  Normal removal is not secure erasure. Use protected storage and follow
  the organization's data disposal policy. Never delete lock files while
  a process may be using them.
- If deployment checks fail: stop the new server; preserve its database
  and evidence. Re-evaluate the original database with its original key
  and current authorization policy, or recover another verified archive.
  Never run old and recovered instances concurrently against the same
  database. Do not re-enable compromised tokens for convenience.

## 6. Release acceptance

CI covers disposable fixtures on Linux, macOS and Windows, real OpenSSH,
browser role isolation, vault rotation, archive corruption and recovery.
The interruption tests kill processes at controlled pre-publication or
pre-commit points, not physical power loss. Production hardware/storage,
backup retention policy, existing Windows key/live DB ACLs, remote-host
cleanup and a real deployment disaster recovery drill still need validation.

## Windows private storage policy (M1.16.7)

For a new destination, with a trusted existing parent, create a private
folder using `winkterm-rust vault-init-private-dir --output NEW_DIRECTORY`.
The Windows-only command creates an owner/SYSTEM-only protected inheritable
DACL, refuses existing directories and does not rewrite existing ACLs.
The current process identity must be the intended service identity. The
updated Rust binary checks storage parents, existing database sidecars and
opened key-file handles; unsafe ACLs fail closed. Do not move a live database
or automatically change existing permissions. Trusted ancestors, local
privileged users and deployment ACL validation remain operator responsibilities.

## Strict post-recovery authorization (M1.20.1)

An activated restored database permanently uses explicit stored token
hashes, not fallback tokens from WINKTERM_RBAC_USERS_JSON. Start with the
activated recovery administrator and the original vault master key; RBAC
is mandatory, legacy global keys are forbidden, and at least one configured
administrator must have an active stored hash. Configuration still defines
identities and roles. Additional configured accounts are listed as revoked
until a live administrator explicitly rotates their token; save the newly
issued token securely. Never reuse historical identities or secrets without
reviewing ownership and permissions. The final active admin cannot be
revoked by counting a config-only account as active. This policy also
covers activated snapshots created by earlier migration builds with the
same recovery marker. It does not detect historical secrets absent from
the snapshot, protect against malicious local database edits or downgrade
to an older binary, or authenticate the configuration's role assignments.
A normal database without a recovery marker retains its existing policy.


### AI provider key envelopes (M2.2d.1)

The additive `ai_provider_keys` table stores AES-256-GCM envelopes bound to canonical provider, model, exact base URL and UUID under the separate `winkterm-ai-key-v1` AAD domain. Updated startup verification and offline vault verification/rotation/snapshot validation cover both SSH and AI envelopes, including an AI-only vault. Old snapshots lacking the table remain readable. Credential counts now include both record types. M2.2d.2 adds administrator key management and explicit runtime profile references; see the backend README. Do not downgrade the binary or run older vault maintenance tools once AI envelopes exist: older versions do not verify or rotate them. The base URL and model metadata are not encrypted. Backups still require the correct vault master key and existing recovery process. M2.2d.1 and M2.2d.2 passed runs 46599413192 and 46606857072 (attempt 3).

### Mixed SSH/AI lifecycle verification (M2.2d.3)

The existing offline commands authenticate both credential types. The
archive key is independent of the shared SSH/AI master key. Keep the
original master key for pre-rotation archives. A restored database stays
quarantined until explicit recovery activation with a new administrator;
AI keys and model routes are preserved. Before activation, independently
review the matching profile configuration and whether the restored provider
credential is still authorized. Startup environment profile configuration is not included in
the SQLite backup; managed registry metadata is included. The loopback-only `tests/ai_vault_live.py` fixture tests
restart, raw and encrypted restore/activation, old-account denial and
rotation with actual chat inference and mixed-envelope verification.
Run 46635555650 passed all six jobs (macOS 15 runner). No real provider credentials or remote SSH hosts are used.

Managed AI mode (M2.2e.2b.1) persists profile metadata in SQLite snapshots.
Retain the external WINKTERM_AI_MANAGED flag and vault key-source settings.
Review every restored endpoint and default before enabling inference.
The registry itself is not an encrypted credential envelope; AI secrets
remain separately bound to their original UUID, provider, model and URL.
Do not use an older binary that does not understand managed mode.

M2.2e.2c adds loopback lifecycle coverage for managed registry metadata,
default model, explicit Chat route, and two independent vault credentials
across raw and sealed recovery and master-key rotation. Recovery remains
quarantined until activation by a fresh administrator. Registry metadata
is not authenticated separately by the vault; raw SQLite backups must
remain trusted, and restored endpoints must be reviewed. CI pending.
