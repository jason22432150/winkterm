# WinkTerm Rust CLI (alpha: read-only)

Source and license: [Cznorth/winkterm](https://github.com/Cznorth/winkterm),
preserving the original MITNC-1.0 license and earlier MIT contribution notices.
This is the first CLI-only migration step, not a replacement for every
existing Node CLI/MCP command.

## Install and run
```sh
cargo build --locked --release
export WINKTERM_BASE_URL=http://127.0.0.1:8000
./target/release/winkterm-rust-cli health
# For authenticated calls, set WINKTERM_ACCESS_KEY to your Rust backend access key.
./target/release/winkterm-rust-cli sessions list
# Alias for sessions list:
./target/release/winkterm-rust-cli list
```

- `health`: calls the unauthenticated `GET /health`, verifies that the
  server declares `engine: "rust"` and `status: "ok"`.
- `sessions list` / `list`: verifies Rust health first, then uses the
  same origin's authenticated `GET /api/sessions` with the `X-Access-Key`
  header. The server must grant the caller Operator or Administrator role.
- Both commands print JSON on stdout; diagnostic errors are generic stderr
  messages and a non-zero exit. No raw backend error bodies or keys are
  printed.
- `WINKTERM_BASE_URL` defaults to `http://127.0.0.1:8000` and must be an
  HTTP(S) origin (not an API path). Plain HTTP is restricted to literal
  loopback hosts (127.0.0.1, ::1, localhost, whose resolution is pinned
  to 127.0.0.1). Remote servers must use HTTPS with valid TLS certificates.
- No redirects, proxy environment, fallback to the Python server, CLI config
  file, or legacy bearer token are used. The dedicated `WINKTERM_ACCESS_KEY`
  environment variable keeps secrets out of command-line arguments.
  Environment variables may still be readable by other privileged local
  processes; protect your shell and runtime environment.

## Limitations
The original npm CLI retains its own independent behavior and is unchanged
for unsupported commands. There is no Rust `login`, `logout`, `whoami`,
generic `call`, execution, terminal input, mutating session command, SSH
command/file transfer, streaming or MCP server in this milestone. Do not
silently route those commands to a legacy API; they require separate
authorized migration work and approval-aware integration tests.

Run isolated automated tests using:
```sh
cargo test --locked
```
Tests only contact disposable loopback mock servers; no credential store,
real external host, live provider, or shell execution is involved.
