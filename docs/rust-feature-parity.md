# M3.2a — Functional parity audit (personal use)

Baseline: `8fb8ee78a5be41f37b90c9334d9a27d77212e55d`, draft PR #1.
Source audit of actual route registrations, selected shared React components,
and existing automated evidence. This is not a complete behavioral audit
or a percentage estimate of the entire rewrite. Python remains the default.

## Evidence boundary

- Rust CI [47288129961](https://github.com/jason22432150/winkterm/actions/runs/47288129961)
  6/6; ARM64 milestone [47290187390](https://github.com/jason22432150/winkterm/actions/runs/47290187390)
  6/6; native Codex [47288129867](https://github.com/jason22432150/winkterm/actions/runs/47288129867) 4/4.
- Linux positive SSH/VNC, actual Chromium and x11vnc, synthetic negotiated
  resize. macOS 15 Intel/ARM64 and Windows native VNC unit/admission smoke
  only, not positive native remote desktop.
- Distinguish implemented route, alternative capability, browser integration,
  automated positive E2E and real-device acceptance. Route existence is not
  functional parity. Do not reintroduce insecure legacy behaviors.

## Capability comparison

| Area | Python interface / source | Rust implementation | Gap / decision |
| --- | --- | --- | --- |
| Local terminal | /ws/terminal/{session_id}, /api/sessions | scoped /ws/terminal/{id}, list/delete, native PTY smoke | retain; real-device checks |
| Session events | /api/sessions/stream; agent event streams | list/delete + bounded terminal replay | no same SSE route; inspect UI consumers |
| Authentication | /api/auth/status, login, setup | status/login, disabled setup, pre-provisioned tokens, RBAC | intentional no unauthenticated setup |
| Saved SSH connections | /api/ssh/connections CRUD, restore, runbook, Electerm import | /api/ssh/credentials list/create/delete; host-key probe/pin and /api/ssh/sessions | alternative secure vault; no equivalent profile editing/import/runbook routes |
| SFTP | legacy connection-scoped files/content, directories, paths, local transfer jobs | list, bounded download/upload/range and resumable chunks | mkdir/delete/edit and native file picker/job flows not route-equivalent; 32 MiB cap |
| VNC | /ws/vnc/{session_id}, legacy connection settings | opt-in owner-bound ticket + SSH vault + Rust viewer | automated M3.1 complete; no saved VNC password, native positive E2E pending |
| AI inference | /ws/chat, legacy model/settings APIs | /ws/chat, AI profiles/models/probe/keys/routes and approval flows | alternative schema; real provider and intended-device acceptance needed |
| Conversation history | list, title, delete, title generation, suggestions | list/read/delete/rename | generated title/suggestions routes absent; deliberate feature decisions needed |
| Reviewer/Codex | legacy /api/codex/status/login/logout/oauth endpoints | text reviewer and official native CLI version/login status diagnostics | real inference gated; do not reproduce token extraction or legacy OAuth shortcuts |
| Settings | /api/settings, settings/export, token/reveal, agents-md, memory-md, model fetch/test | managed AI profiles and key vault, auth and route config | legacy settings surface not interchangeable; no secret reveal/export compatibility shim |
| External agent | /api/agent terminal/run/file/event API, public skill/http/install/handshake docs; /ws/agent | scoped interactive terminal and consented AI execution, no matching external agent API | decide minimum personal-use external agent API, independent authorization |
| Desktop/update | /api/app/update/check/install, /api/open-url, /exit, Python desktop bridge/static serving | separate Rust HTTP service and static React build | native shell/installer/update rollback not implemented as equivalent routes |

Sources inspected: backend/main.py, backend/api/{routes,auth_routes,
agent_routes,sessions_routes,ssh_routes,ws_routes}.py,
backend-rust/src/server.rs, frontend/src/components/{Layout,SettingsPanel,
RustSSHPanel}/index.tsx. Existing Rust documentation and tests supply context;
this review has not run every user flow.

## Prioritized remaining work

### M3.2b — Backend-aware shared UI (next)

Concrete observed mismatches: TabBar calls legacy /api/ssh/connections;
SettingsPanel still uses /api/settings, /api/codex/*, /api/models/*,
settings export and updater APIs. Layout chooses the Rust SSH/VNC panel
by public build flags. Confirm runtime engine detection and all remaining
legacy consumers before implementation. Provide explicit disabled states
or Rust replacements; no automatic Python fallback, no secrets on the
wrong backend. Preserve Python UX and default build. Test both engine
paths, unsupported controls, origin changes and no legacy calls in
Rust mode. Do not claim that all settings have migrated.

### M3.2c — SSH/SFTP everyday UX

Prioritize saved profile metadata/selection, practical folder creation,
safe file management, and transfer UX after reviewing exact current
requirements. Separate destructive operations from read-only actions.
Require existing owner/lease/verified SSH and bounded path checks.
No blind reuse of Python connection secrets, no automatic import or
overwrite. Import/runbook/native transfer jobs only after explicit
scope and schema review.

### M3.2d — Remaining personal-use decisions

Assess session event consumers, local UI preferences, conversation
conveniences, external agent API and native shell integration. Do not
add enterprise MFA, centralized audit or broad public API by default.
Keep real Codex login/inference under the separate operator acceptance
gates. Then proceed to performance and packaging with explicit measured
baselines and real-device testing.

## Definition of done for this audit

Inventory and priorities documented; not a migration, not release approval.
M3.1 automated VNC acceptance is closed, with physical/non-Linux positive
graphical validation still outstanding. M3.2b implementation pending.

### M3.2b.1 — Workspace identity and legacy entrypoints

Completed implementation (CI pending): credential-free no-redirect health gate
at Home, exact configured/HTTP client origin check, no unknown-to-Python
fallback. Python continues using legacy SSH/settings/update paths even in
experimental build. Rust requires SSH build flag, no legacy SSH dropdown,
mobile transfer dialog, home preferences fetch/write or updater requests.
Existing Rust settings selector now uses the shared identity. Existing
session SSE already detects engine independently; unchanged. Rust pane
storage uses an origin-specific key rather than loading Python VNC passwords
or connection IDs. Legacy Python pane key remains unchanged. Cross-tab
backend URL change unmounts workspace and requires re-detection/reload.
Browser regression seeds a legacy VNC tab and verifies no legacy requests.
Pending: Python positive browser fixture, unknown/failed detection regression,
first-run preference coverage, full shared component audit, real-device testing.

### M3.2b.2a — Dual-engine browser contracts and stale-origin isolation

M3.2b.1 verified in Rust 47295476164 (6/6, 231 Linux library tests and both
real VNC browser fixtures). Codex 47295476159 three x86_64 passed; ARM64
cancelled (previous all-green runs remain historical evidence).
Add browser coverage on the same experimental static export: real Rust
first-run language, local persistence and no legacy calls; controlled
loopback Python contract selects original SSH/settings panels; unknown,
failed and redirecting health fail closed, retry after recovery; genuine
cross-tab storage change unmounts workspace and retry reload clears old
access key. Shared axios rejects configured/actual base mismatch before
attaching credentials. Home settings/update requests abort on unmount;
legacy updater polling is single-flight and stops on failure/unmount.
No Python runtime modification; Python contract fixture is not full Python
backend E2E. CI pending. Not a guarantee against hostile same-origin scripts,
server replacement at the same origin or all in-flight requests.

M3.2b.2a CI 47298316060 on d158e98: five/six Rust jobs passed; Linux original vault browser, real Rust first-run, Python contract, unknown/503/redirect and recovery stages completed, but cross-tab stage hit outer 180s timeout (exit 124). Exact suboperation not known. Codex 47298316097 three x86_64 passed, ARM64 cancelled. M3.2b.2a-fix1 replaces request interception with a CI-generated inert same-origin static page (removed after successful test), bounds peer navigation, verifies shared previous origin/key, performs actual second-tab storage mutation, closes peer and foregrounds primary, requires no new-origin requests before retry, synchronizes full navigation and checks new auth/health requests carry no key. Adds sanitized substage and failure category logging. No production code changes or omitted cross-tab assertions. CI pending; original timeout cause remains unconfirmed.

M3.2b.2a-fix1 verified on baa3312: Rust CI 47306741889 6/6, cross-tab actual storage mutation, old key isolation and both VNC fixtures pass. Codex 47306741878 three x86_64 pass, ARM64 cancelled.

M3.2b.2b.1: source review identified terminal WS legacy fallback on 404/405 and /api/open-url in Rust. Terminal socket now captures engine/origin/key, independently rechecks credential-free health per connect/retry, requires exact HTTP/WS origin and UUIDv4 30s ticket for Rust, never falls back on rejection; Python explicitly uses legacy query behavior. Abort/generation on disconnect and origin/key checks on send/receive/open; per-mounted terminal instance rather than old cache. Rust opens only HTTP(S) terminal links locally on user gesture, Python keeps existing route. Add pure transport tests and real static Chromium Rust ticket success + synthetic 404 retry negative tests. CI pending. Remaining: inspect other legacy WS consumers, native bridge and settings; same-origin server replacement and in-flight operations are not fully preventable. No production Rust or Python changes.

M3.2b.2b.1 verified on 54aa3f4: Rust 47310081193 six/six, Codex 47310081190 four/four.

M3.2b.2b.2 implementation (CI pending): chat binds engine and origin to mounted workspace, aborts pending connect/history/ticket on unmount, validates ticket lifetime, checks identity before send and legacy receive; legacy chat/VNC helpers validate exact WebSocket protocol, host, path and explicit Python mode. Legacy VNC rechecks credential-free health before creating RFB; SplitContainer rejects opposite-engine VNC tabs; legacy session SSE only for Python with captured key/origin. Desktop bridge close remains available, HTTP /exit fallback limited to Python same-origin. Add pure transport negative tests, retain existing real Rust browser regressions. No complete Python service E2E, native bridge hardware test, or guarantee of stopping already-sent messages. No backend changes.

M3.2b.2b.2 verified on 07c6204: Rust 47318274975 six/six; Codex 47318275279 three x86_64 success, ARM64 cancelled. M3.2c.1a implements owner-only saved SSH label rename with expected-label compare, transactional AES-GCM authentication and reseal with a new nonce, unchanged ID/target/username/auth type; no new schema, no secret in request or response. UI inline rename, real Chromium fixture with foreign/viewer/stale/unknown-field/invalid-name denial and subsequent real SFTP authentication + browser reload. Storage regression checks new nonce/ciphertext and original/new AAD mismatch, stale lease and wrong owner. CI pending. VNC uses full metadata snapshots including label, so a rename can terminate an active VNC connection; existing SSH sessions not explicitly revoked. This is label management only, not changing endpoint, credentials, importing or runbooks. Expected-label compare is not a monotonic revision (ABA remains possible); not a guarantee of cancelling already admitted remote operations.

M3.2c.1a verified on 7a942a6: Rust 47321849709 six/six and Codex 47321849657 four/four. M3.2c.1b implements explicit saved-profile replacement (new secret required; no old secret export or reuse), transactionally authenticates old envelope and compares expected label, requires matching previously pinned target fingerprint, atomically deletes old ID and inserts new UUID with fresh authenticated ciphertext. Old ID cannot be reused; existing admitted SSH sessions/operations are not forcibly revoked. UI preloads only metadata, requires fresh host probe and explicit confirmation, clears secrets after attempt, allows replacement at 12-record capacity. Storage regression includes stale lease, missing pin, stale label, failed insert rollback, full capacity, old ID gone and new secret decrypts. Chromium replaces real fixture with explicitly re-entered password, confirms new ID, real SFTP and reload. No live SSH authentication in replacement API itself: new credential can be incorrect; subsequent verified SSH/SFTP confirms. No import or bulk migration, expected-label ABA not eliminated. CI pending.

M3.2c.1b verified on eb5f62f: Rust 47324373206 six/six, Codex 47324373179 four/four. M3.2c.2 adds POST /api/ssh/sftp/mkdir (single explicit relative path, bounded body, strict fields, operator lease, existing credential selection and worker capacity, verified SSH). Canonical home/parent resolution and repeated missing checks, mkdir mode 0700 (server may apply umask), post-mutation canonical/lease check; no recursive create, overwrite, automatic rollback or blind retry. UI requires an existing directory listing, one child name, refreshes parent, invalidates listing and instructs refresh if outcome uncertain. Real OpenSSH API regression covers nested create, duplicates/files, missing parents, internal/external symlinks, reserved/traversal paths, foreign owner and viewer denial; Chromium saved credential creation/duplicate + refresh. CI pending. SFTP v3 path operations do not provide atomic parent identity, so malicious concurrent path swaps and uncertain outcomes after network/revocation failure remain possible; do not claim a hard sandbox. No production Python changes.

M3.2c.2 verified on eeb23f9: Rust 47326081287 six/six, Codex 47326081307 four/four. M3.2c.3 adds same-parent single-entry rename via explicit path/new_name/is_dir, strict body, existing owner/lease/worker and host-key checks, canonical parent, regular-file/real-directory lstat, pre/post attributes, missing destination and missing old path after rename. Explicit empty libssh2 RenameFlags (no overwrite/native/atomic flags), no fallback or retry. UI selects an existing listed item, confirms rename and refreshes current directory, clears stale listing on uncertain result. Real OpenSSH tests include file contents after rename, nonempty directory, missing old path, collision, links, wrong kind, traversal and owner/role denial; Chromium tests actual directory rename and refreshed rows. CI pending. SFTP v3 lacks atomic parent/inode identity and some servers may implement non-overwriting rename with a race; do not claim an absolute no-clobber or sandbox guarantee against concurrent remote changes. No cross-directory move, recursive operation or Python runtime change.

M3.2c.3 verified on 08c766b: Rust 47328105578 six/six and Codex 47328105698 four/four. M3.2c.4 adds strict POST /api/ssh/sftp/delete, exact relative path confirmation, single real regular file unlink or empty directory rmdir only; reuses owner/lease/worker, verified SSH, canonical parent and lstat/attribute checks, post-checks absence; no shell, recursive or batch deletion, no auto-retry/rollback. UI requires exact displayed path and warns irreversible, disables during local active chunk upload, refreshes or invalidates listing. Unit and real OpenSSH API tests verify file/empty directory deletion, nonempty and file content preservation after rejection, symlink/wrong kind/traversal/staging/foreign owner/viewer denial, missing path; Chromium verifies wrong confirmation disabled, actual empty directory deletion and refresh. CI pending. Typed confirmation is UX, not authorization or proof of user gesture at HTTP boundary. SFTP v3 cannot atomically identify inode/parent or prevent concurrent remote replacement; no promise of cancel after mutation, no trash/recovery, no protection of unrelated active transfers on other clients. Python unchanged.

M3.2c.4 verified on fb4b7ac: Rust 47329828314 six/six, Codex 47329828316 four/four. M3.2c.5a adds relative navigation helpers, clickable directories, breadcrumbs/home/parent, exact path validation, client-side search/sort (directories first, unknown metadata last), readable IEC file size and local modification time, default upload path based on loaded directory at file selection. Changes in SSH target/credentials reset browsing, selection, upload draft and local checkpoint reference (remote checkpoints retained; recover explicitly). Navigation clears mutation confirmation/search, existing upload path not silently changed. Pure tests and Chromium nested create/navigation, exact nested deletion, local search and sort toggle regression. No backend changes. CI pending. Search/sort only on the bounded loaded list, no recursive search, pagination, multi-selection or full redesign. Active local chunk upload can keep original target path; existing upload/recovery safety unchanged. Native platform UI not independently exercised.

M3.2c.5a verified Rust 47331554627 six/six on 83faed31; Codex 47331554703 three x86_64 success, ARM64 cancelled. M3.2c.5b unifies the upload button and file picker (1 MiB single, up to 32 MiB chunked, optional resumable small files), validates relative destination/size before request, prevents editing a bound checkpoint destination, checks chunk status ID/path/digest/size/chunk length, clears matching pending rows after confirmed completion/abort, adds explicit current-directory refresh and truthful download labels. Single download accepts empty base64 only if metadata and digest match zero bytes. Pure mode tests and real Chromium small upload, invalid destination and refreshed row added; CI pending. No backend or Python changes. Recovery remains explicit, no auto retry, automatic rollback, arbitrary file size or server cancellation promise. Full browser chunk/download/recovery lifecycle still M3.2c.6.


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
- [x] Inspect actual legacy agent HTTP routes, CLI/MCP documentation, skill install guide and Rust route registration; record scope and proposed minimum in [rust-external-agent-scope.md](rust-external-agent-scope.md).
- [x] Add live Rust HTTP negative checks for representative legacy onboarding, terminal, SSH, event and agent WS paths, both anonymously and with disposable administrator web access key. Require 404 and no redirects; expand shared browser legacy request detection to cover /api/agent. GET /ws/agent is only a route absence check, not a full WS upgrade test. CI pending.
- [ ] M3.2d.4b: decide whether a separate external agent API is required for personal use, and its minimum permission model; no new execution endpoint until scope approved. If deferred, proceed to native packaging inventory and isolated install/rollback validation. No production changes or legacy token compatibility shim.

