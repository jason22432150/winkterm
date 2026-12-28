# WinkTerm Rust desktop (Tauri 2 alpha source)

Source: [Cznorth/winkterm](https://github.com/Cznorth/winkterm). The original
MITNC-1.0 and prior MIT notices are retained here and staged as bundle resources.
Existing Python launcher, web runtime and npm CLI remain separate. This Tauri
wrapper is an opt-in native desktop migration candidate, not a released app.

## What this wrapper does

- Starts the packaged adjacent **winkterm-rust** binary (not a PATH search, shell
  plugin, downloaded executable or remote backend). The native backend selects
  a loopback port, returns its single JSON readiness line over stdout, and
  uses a fresh launcher-generated 256-bit access key. Subsequent bounded browser
  frames use the same private pipe only for validated official OAuth and Cursor
  task URLs; the normal native desktop host invokes the OS default browser
  handler and confirms dispatch over the private stdin pipe. The backend and
  isolated CLI retain their private HOME; browser cookies and tokens are not
  copied or exposed to the app. The OS/browser decides which existing profile
  opens the URL; WinkTerm doesn't force a profile or in-app popup.
- Checks exact loopback origin, public health, anonymous denial and authenticated
  admin status before creating the WebView. The key is placed in existing
  frontend storage only by a guarded **top-level same-origin** initialization
  script, never in the address/query, stdout, or an IPC command.
- The application loads its existing Next static export served by the verified
  child, not a dev server. No global Tauri API, plugin permissions, command
  handlers or remote capabilities are exposed. New windows, external
  navigations and web permission prompts are denied. Browser data is requested
  in incognito mode; the ephemeral access key loses validity at process exit.
- State lives under the OS-specific app-local data directory for
  `com.winkterm.rustdesktop`, in a private `runtime-v1` subdirectory. The child
  receives a cleared environment with minimal OS allowlist and private
  HOME/cwd/temp; it does not load the old `~/.winkterm`, provider keys, SSH
  agent or inherited WINKTERM credentials. This is intentionally not a
  filesystem/process sandbox: a terminal user may explicitly navigate or
  run commands against the files permitted by the OS account. Their ordinary
  shell startup files are not automatically loaded by this alpha.
- Closing the native main window exits the app. Backend shutdown closes
  its private stdin pipe and waits up to ten seconds, then requests force
  termination as a last resort. A nonzero child exit is reported as unclean,
  not graceful. No remote shutdown API is introduced.
  Force kill cannot guarantee a clean shutdown of descendants or storage;
  the backend's own graceful EOF cleanup is required.

Linux/macOS Unix state-directory permissions are checked for 0700-style private
access. On Windows, the first launch creates runtime-v1, home and tmp with
protected inheritable permissions for the current user and SYSTEM. It checks
those permissions again at every launch; it never repairs old ACLs in place.
Only the enclosing app-local folder may have inherited permissions, and only
for the current user, SYSTEM or local Administrators. Junctions are refused.

**Windows upgrade / unsafe old folders:** Exit WinkTerm. Keep a private offline
backup of the entire `%LOCALAPPDATA%\com.winkterm.rustdesktop` folder (including
database journals). With the app closed, move that folder aside intact; then
launch again to create fresh private state. This starts a new session database,
not a migration. Do not discard your backup, copy old databases over the new
ones, or loosen folder permissions to force a launch. Use a separately verified
offline restore if you need the old state. WebView incognito behavior still
requires native acceptance testing. This does not defend against hostile code with the same OS account
or tampering with an unsigned application bundle. Keep the application
installed in a trusted path. No account credentials are copied.

## Native build prerequisites

Use the native target OS/CPU (not cross-compilation). See official
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) and
[sidecar bundling](https://v2.tauri.app/develop/sidecar/).

- **Linux:** compiler, pkg-config, OpenSSL development package for backend,
  GTK 3 and WebKitGTK 4.1 development packages (e.g. Debian/Ubuntu
  `libgtk-3-dev libwebkit2gtk-4.1-dev`), other packages listed by Tauri
  for the package format.
- **macOS:** Xcode Command Line Tools, native Rust target, Node 24.
- **Windows:** MSVC Build Tools and Microsoft Edge WebView2 Runtime;
  build with the x86_64 MSVC Rust target and Node 24.

Use Rust 1.94 or newer compatible with the locked dependency versions,
Python 3 (staging only) and Node 24 (frontend build only).
Install the native build tool on the test machine if needed:

```sh
cargo install tauri-cli --version 2.13.1 --locked
```

## Build from repository root

For the portable Apple Silicon DMG/ZIP, use the dedicated private test
runner workflow below (`ci/native-macos.sh`), not a bare Tauri bundle.

Use a clean worktree with no private frontend `.env*` files. Clear any
`CARGO_TARGET_DIR`, `NEXT_PUBLIC_API_URL` and `NEXT_PUBLIC_WS_URL` overrides
before building. UNIX shell:

```sh
TARGET="$(rustc -vV | sed -n 's/^host: //p')"
cargo build --locked --release --target "$TARGET" --manifest-path backend-rust/Cargo.toml
npm --prefix frontend ci --ignore-scripts --no-audit --no-fund
NEXT_TELEMETRY_DISABLED=1 NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH=1 NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC=1 npm --prefix frontend run build
python3 desktop-rust/prepare.py
cd desktop-rust
cargo tauri build --target "$TARGET" -- --locked
```

PowerShell on Windows:

```powershell
$target = (rustc -vV | Select-String '^host: ').Line.Substring(6)
cargo build --locked --release --target $target --manifest-path backend-rust/Cargo.toml
npm --prefix frontend ci --ignore-scripts --no-audit --no-fund
$env:NEXT_TELEMETRY_DISABLED='1'
$env:NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH='1'
$env:NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC='1'
npm --prefix frontend run build
python desktop-rust/prepare.py
Set-Location desktop-rust
cargo tauri build --target $target -- --locked
```

The staging script copies only the native backend build artifact, static
web export, icons and original notices into generated `src-tauri/{binaries,web,icons,notices}`.
The external binary filename has the native Tauri target suffix; the
packager installs it beside the actual executable without that suffix.
Before restaging, inspect and delete only these generated directories.
Do not delete app-local state or user files.

The native app requires the backend's desktop-launch readiness contract:
`WINKTERM_DESKTOP_READY=1`, `WINKTERM_BIND=127.0.0.1:0`, explicit static web
and database paths, a generated key and stdin EOF shutdown. It must
create an exact bound-origin allowlist and desktop-only CSP; do not point
this wrapper at legacy backends or ordinary fixed-port deployments.

## Validation and pending acceptance

```sh
cargo test --locked --manifest-path desktop-rust/launcher-core/Cargo.toml
```

The independent launcher tests include a disposable Rust child, strict readiness
parser, same-origin navigation guard, anonymous/authenticated HTTP verification,
EOF shutdown, rejection of a bad-auth child and invalid readiness, and Unix
symlink/insecure-data rejection, linked app-data root rejection, and abnormal
EOF exit classification. They do not start a real desktop or shell.
An additional optional integration test exercises an actual compiled Rust
daemon and static export when both variables are configured:

```sh
WINKTERM_REAL_SIDECAR="$PWD/backend-rust/target/$TARGET/release/winkterm-rust" WINKTERM_REAL_WEB="$PWD/frontend/out" cargo test --locked --manifest-path desktop-rust/launcher-core/Cargo.toml -- --nocapture
```

On the Linux cloud test runner, all seven tests passed with the actual
compiled Rust sidecar and actual frontend export; authenticated startup,
graceful EOF exit and listener closure were verified. This is not native
Tauri WebView or installer acceptance.

Native Tauri dependencies are pinned in `src-tauri/Cargo.lock`. A native
Linux x86_64 build has now compiled and linked on Debian 13 using Rust
1.100.1 and an unprivileged, signed Debian snapshot sysroot (GLib 2.84.4,
GTK 3.24.49, WebKitGTK/JavaScriptCoreGTK 2.54.3). Both ELF binaries resolve
all dynamic libraries, and the portable test archive passed provenance,
resource and SHA-256 checks. No system packages or user's computer were
changed. The cloud runner rejects Unix sockets (AF_UNIX EPERM), so an
authenticated virtual X11 display could not start: actual WebView startup,
UI/PTY interaction, window-close lifecycle, OS ACL, incognito behavior,
and installer packaging remain pending on supported native runners. No
signed release is claimed. Test on macOS arm64/x86_64, Windows x86_64 and
Linux x86_64; verify native startup, credential-free stdout, navigation
restrictions, real local terminal cleanup on close, failure handling and
clean restart before replacing Python desktop.

## GitHub Actions native Linux test gate

The `linux-native` stage runs in GitHub Actions on PRs and pushes to `main`. It consumes the exact upstream tested Rust debug sidecar and static
web output; `prepare.py --ci-test` is Linux x86_64-specific and never relabels
a debug binary as a native release. The pinned Rust 1.100.1 / Debian 13 image
is verified by public Docker Registry manifest digest
`sha256:d8efef4176c256ac3b3a94cb964ce570e37906df5a818b4e8a0993a886b5932f`.
The build uses the signed Debian snapshot dated 2026-12-21 (intentionally
refresh this fixed snapshot for security updates), exact Cargo locks and
existing frontend lockfile. No unsigned repositories are used. The isolated
runner must support installing development packages; the job fails explicitly
if not root inside that container and never invokes sudo. It does not deploy,
sign or publish.

The private unsigned **native test archive** uses the actual Tauri binary and
adjacent Rust sidecar, exact `lib/WinkTerm Rust Desktop/web` and notices layout,
a SHA-256 manifest and dependency inventory. No GTK/WebKit system libraries
are included. Cargo package and npm lock metadata provide a useful license
inventory, not legal clearance or a complete standards-certified SBOM.
Keep the whole directory together, verify its SHA-256 manifest, and run
`./bin/winkterm-desktop` on a compatible Debian 13 x86_64 graphical desktop. The runtime dependencies
can be installed by the operator from the system's signed package sources:

```sh
sudo apt install libwebkit2gtk-4.1-0 libgtk-3-0t64 libglib2.0-0t64 libjavascriptcoregtk-4.1-0 libssl3t64
sha256sum -c SHA256SUMS
./bin/winkterm-desktop
```

Run the application as your ordinary user, never as root. Keep the package
private; third-party inventory is not a public redistribution clearance.
This is not a .deb/AppImage or a signed build, and does not prove Debian 12,
macOS or Windows compatibility.

Do not confuse a native compile/link check (`ldd` verifies required runtime
libraries) with actual native UI, login and terminal acceptance. After a real
package is available, run it on a disposable graphical account and verify the
first WebView loads, only the private loopback endpoint is used, the local
terminal works, closing exits its child and restarting opens a new session.

## Separate managed macOS Apple Silicon build runner

Use a Cursor Cloud Agent with a native Apple Silicon macOS environment in the Origin mirror, not a GitHub macOS runner or a personal Mac. Verify the exact GitHub commit before packaging; see [platform CI](../docs/platform-ci.md).

Run in a clean disposable Apple Silicon/macOS checkout, not Rosetta.
Prerequisites on that runner: native Xcode Command Line Tools, Rust 1.100.1
for consistency with the Linux native job (minimum locked MSRV 1.94),
Node 24, Python 3.11+, OpenSSL 3 CLI, Perl, make, pkg-config, and Tauri CLI 2.13.1.
The OpenSSL CLI is for the TLS fixture, not the linked libraries. Install under
the disposable runner's own account only; for example, if its provisioning
instructions permit Homebrew and rustup:

```sh
uname -m                       # must print arm64
xcode-select -p
rustup toolchain install 1.100.1 --profile minimal
rustup default 1.100.1          # on the disposable runner, not a shared machine
brew install openssl@3 pkg-config
export PATH="$(brew --prefix openssl@3)/bin:$PATH"
cargo install tauri-cli --version 2.13.1 --locked
node --version                 # must be v24.x
rustc -vV                      # host: aarch64-apple-darwin
cargo tauri --version          # tauri-cli 2.13.1
```

Then, after the operator has selected the exact private Origin commit and
authorized a build:

```sh
git rev-parse HEAD
bash ci/native-macos.sh
```

The script refuses Linux/Rosetta/non-ARM64, private frontend env files, a
dirty checkout, and release-signing credentials. It runs Rust and web
contracts, builds the actual native backend and React export, stages the Tauri
bundle, builds an **.app**, checks every Mach-O architecture, dependency,
RPATH and all staged static resource/notice bytes, then explicitly signs
inside-out using local ad-hoc signing (sidecar then app). It requires
strict/deep signature verification and a valid resource seal; it never
treats a linker-only signature or a failed verification as success.

The same real packaged sidecar readiness/auth/EOF fixture runs against
disposable state. The ZIP and compressed DMG are each independently
verified after extraction/copy/read-only mounting, then SHA-256 receipts
are written to `ci-out/macos/`. The app must not require a Homebrew
installation on the recipient; the current gate permits only system
dylibs and system or within-bundle RPATH entries. It rejects any unexpected
Mach-O or linked resource. The locked OpenSSL 3.6.3 (SSH) build is explicitly
vendored on Mac only, and the runner selects static zlib, disables the
system libssh2 pkg-config override, and includes the original license text
for all three native C libraries alongside the original project notices.

A previous managed Apple Silicon cloud build of `cfc245b` compiled,
passed the packaged launcher tests and showed the real GUI, but its
sidecar referenced Homebrew libssl/libcrypto and its app failed strict
resource-seal verification. That previous DMG is not a portable candidate.
The corrected source has been syntax-checked, the target dependency graph
and local policy/staging regressions verified; a fresh managed Mac build
of the corrected commit is required before claiming actual portable DMG
success.

This is a private **ad-hoc-signed** test artifact, not a Developer ID signed
or notarized release. Strict signature verification proves the local
resource seal and embedded code integrity, not Gatekeeper trust on a
different machine. Preserve the OS security policy; do not remove
quarantine attributes, disable Gatekeeper, or install/deploy automatically.
Actual macOS WebView/terminal/window-close and platform permissions remain
separate operator-approved tests. This build script does not launch the
GUI, notarize, install, deploy, merge or publicly release anything.


## AI workspace: choose paths and models

Open Settings → AI workspace.

- **Models:** choose a saved/default endpoint or enter a custom URL. Select
  the credential action, then use **Get models from endpoint** and explicitly
  confirm the exact endpoint. This lists actual provider model IDs before
  saving any profile and sends no inference prompt. Select an ID or use
  Custom model ID. Retained credentials are restricted to their previously
  saved provider and endpoint; changing a credential-bound configuration
  still requires the existing replace/remove confirmation.
- **Local agents:** choose Codex, Cursor or Claude, then select a detected
  executable or rescan. Detection checks named executable metadata in fixed
  system and operator-home bin locations only; it doesn't run the CLI or
  read login/config contents. On macOS use **Browse executable…** or
  **Browse project folder…** for the native single-choice OS dialogs. Cancel
  preserves the previous value. Other platforms retain the detected-path
  dropdown and manual path fallback. An executable must still be explicitly
  verified, and a selected project separately approved. Hidden/configuration
  roots and existing unsafe project startup configurations remain excluded.
  Selecting a new path does not switch the verified executable until
  verification succeeds. Login remains manual in the isolated official CLI
  environment. Npm wrappers whose resolved filename is not the official
  CLI name are not treated as a trusted executable automatically.
- **Local model:** select vendor default (the CLI resolves it), previously
  completed model IDs, or the official catalogue when available. Codex uses
  its documented app-server model/list handshake; Cursor uses its official
  --list-models command with strict format validation; Claude exposes its
  documented sonnet/opus/haiku aliases. Catalogue retrieval is explicitly
  confirmed and can contact the vendor account service but does not create
  a model turn; a catalog is not proof of account entitlement. If the
  installed CLI cannot return a recognized listing, select its default or
  enter a known exact custom ID. No model names are guessed.
- **Cloud agents:** request Cursor's official model catalogue, select an
  ID or choose the account default/custom known ID. The existing explicit
  preview and paid launch confirmation remain mandatory.

Native picker acceptance on macOS: in the actual signed test app, open each
Browse button, cancel once and verify the current field did not change; use
a disposable fixture executable/project to demonstrate selection and separate
verification/project consent. Do not open a real account or start a paid
task for acceptance. The Linux browser regression simulates the native
picker return only and separately tests real backend verification and model
catalogue; it is not proof that the macOS OS dialog renders correctly.

Official catalog references: https://developers.openai.com/siwc/token-sharing-open-source/codex-app-server
, https://cursor.com/changelog/cli-jan-08-2026 and
https://code.claude.com/docs/en/cli-reference .

## Separate managed Windows AMD64 build runner

For a private Windows native candidate, run `ci/native-windows.ps1` on a clean,
disposable native Windows AMD64 cloud worker. The Windows job runs on GitHub Actions, never the user's personal computer.
Use native MSVC Build Tools, Node 24 x64, Python 3.11+, Perl (for locked vendored
OpenSSL), Rust 1.100.1 MSVC x64, and WebView2 Runtime for subsequent GUI testing.
The script never installs system prerequisites, signs, opens a real account,
runs real inference, pushes, or deploys. All Rust and frontend lockfiles are
used as-is. Original native vendored C notices are included for Windows.

```powershell
git rev-parse HEAD
.\ci\native-windows.ps1
```

On success, `ci-out/windows/winkterm-native-windows-x64-test.zip` and its
SHA-256 receipt contain the actual native Windows x64 Tauri desktop, exact
adjacent compiled backend, static UI, notices and dependency inventory. The
archive is verified by extraction, and the actual extracted sidecar and web
output pass the native launcher's readiness, auth and private EOF tests.
Keep both EXEs and resource folders together when extracting. This is an
unsigned portable test candidate, not an installer or a public release, and
does not itself prove GUI, external browser OAuth, or Windows WebView2
acceptance on a supported graphical account. Use ordinary Windows security
protections; do not disable SmartScreen or other security mechanisms.
