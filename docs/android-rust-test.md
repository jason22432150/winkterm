# WinkTerm Rust Android HTTPS test path (not an APK release)

Source: [Cznorth/winkterm](https://github.com/Cznorth/winkterm). Original
MITNC-1.0 and prior MIT notices remain in the repository. Preserve the
legacy UI and web/desktop clients; this opt-in Capacitor client selects
only the Rust remote backend. No local Rust server is embedded in Android.

## Server and transport

- Start a separately managed Rust backend with a private, strong access key
  (or preferably a scoped operator in RBAC), private database, and
  `WINKTERM_BIND=127.0.0.1:8001`. The Rust API is not a TLS terminator.
- Use an independently configured HTTPS reverse proxy trusted by the Android
  OS, with WebSocket upgrades (WSS) and streaming allowed to the same origin.
  Keep the Rust listener private. No HTTP fallback, TLS validation bypass,
  arbitrary proxy, public anonymous shell, or wildcard Origin. Tailscale alone
  does not turn an HTTP IP endpoint into an HTTPS origin.
- Example backend environment: `WINKTERM_ALLOWED_ORIGINS=https://localhost`
  is the Capacitor WebView origin, not the DNS name of the server.
  If serving the browser client too, append its exact HTTPS origin separated
  by comma. Never accept `*`, reflected arbitrary origins or untrusted proxy
  header overrides. Preflight GET/POST/PUT/DELETE and content-type,
  x-access-key, x-ssh-connection-id must reach Rust. WebSockets need the same
  exact Origin, and obtain single-use scoped tickets; never use the
  long-lived key as a Rust WebSocket query parameter.
- Enter the actual server HTTPS origin (e.g. `https://your-server.example`,
  not the `/api` endpoint), then the access key. The opt-in app anonymously
  verifies `/health` is Rust before auth; redirect and mismatched origin fail.
  Rust bootstrap is host-only. Never enter a key on a server not independently
  trusted by you. Credential-bearing Axios requests use Fetch with redirects
  rejected and cookies omitted; existing Rust WS ticket paths reject
  redirects. Android network cleartext and WebView mixed-content are disabled.
  Both Android builds reject cleartext and mixed content; the ordinary legacy
  Android build may still use a trusted HTTPS Python server. Web and desktop
  retain their existing legacy HTTP configuration. Android backup/device-transfer
  exclusions protect app-local files including
  WebView data. The app still stores a key in existing WebView localStorage;
  this is not hardware-backed secure storage, and not a defense against a
  compromised OS or trusted server. Scope and rotate keys.
- VNC requires encrypted SSH credential vault, RBAC and server opt-in.
  SSH credentials are not transmitted over plain HTTP. Preserve ordinary
  web/desktop/legacy configuration behavior; the legacy Android HTTPS client
  is separate from the opt-in Rust health gate.

## Build on Linux/macOS/Windows

Install Node 24, JDK 21, Android SDK platform 36 and compatible build-tools,
configure `ANDROID_HOME` and accept the official SDK licenses locally.
The Gradle wrapper version is 8.14.3, Android Gradle Plugin 8.13.0.
The wrapper JAR and full distribution ZIP checksums match
[official Gradle 8.14.3 checksums](https://gradle.org/release-checksums/).
The wrapper JAR is verified before the script invokes it, and the pinned
distribution SHA-256 is in wrapper properties.

From repository root (no private frontend .env files):

```sh
npm --prefix frontend ci --ignore-scripts --no-audit --no-fund
npm --prefix frontend run build:android:rust
npm --prefix frontend run android:apk:rust
```

The first build syncs static assets and original license notices; the second builds/syncs and runs the OS
appropriate wrapper (`bash gradlew` on Unix; `gradlew.bat` on Windows).
The private debug candidate retains the existing app ID; do not replace an existing
installation without a separately approved device test. Candidate APK path: `frontend/android/app/build/outputs/apk/debug/app-debug.apk`.
No signing credentials are required for an ordinary local debug build.
Do not install or distribute until it is built and validated. These are
build instructions, not proof a package has been generated.

## Verification and limitations

Run `node --experimental-strip-types --test frontend/tests/*.test.mjs`
with Node24 and OpenSSL to exercise exact HTTPS URL rules and an ephemeral
trusted TLS source/redirect sink fixture; the fixture tests anonymous
health, permitted/denied Origin headers and absence of forwarded login body
or access key. For the real backend CORS/login/ticket test, set
WINKTERM_ANDROID_REAL_BACKEND to an existing native Rust daemon binary and
run the same test command. This starts only disposable loopback Rust and TLS
proxy fixtures, verifies the actual CORS/auth contract, and does not open a PTY.
Real Capacitor Android WebView, emulator or physical-device
testing remains a separate gate. Test against a disposable HTTPS Rust
server, wrong key/certificate/origin and redirect rejection, server change
and key clearing, session list/feed, terminal ticket/PTY and SSH host-key
trust, then actual pause/resume and network loss. No production server
or real user secrets should be used in CI.
