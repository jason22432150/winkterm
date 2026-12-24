# WinkTerm Rust CLI and MCP (alpha: read-only)

Source and license: [Cznorth/winkterm](https://github.com/Cznorth/winkterm),
preserving the original MITNC-1.0 license and earlier MIT contribution notices.
This read-only migration is not a replacement for every existing Node CLI/MCP command.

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

## Read-only MCP stdio

After building the CLI, configure an MCP client to launch
`winkterm-rust-cli mcp` using an **absolute executable path**. For a client
that uses an `mcpServers` JSON configuration (replace the example path and
port with your installation):

```json
{
  "mcpServers": {
    "winkterm-rust": {
      "command": "/absolute/path/winkterm-rust-cli",
      "args": ["mcp"],
      "env": {
        "WINKTERM_BASE_URL": "http://127.0.0.1:8001"
      }
    }
  }
}
```

Set `WINKTERM_ACCESS_KEY` in the host's securely injected environment for
authenticated session listing. Do not put a real key in a committed JSON
file, tool arguments or command line. Some desktop clients do not inherit
the interactive shell's environment: use their supported secret-injection
setting. Health works without a key. The Rust access key must grant the
Operator or Administrator role for session listing.

The only two tools are:

| Name | Effect | Arguments |
| --- | --- | --- |
| `winkterm_health` | Public Rust health check | None |
| `winkterm_sessions_list` | Read current accessible sessions | None |

There are no generic request/execute tools. Both MCP tools reuse the same
origin validation, key handling, fixed HTTP endpoints, redirects disabled,
response-size limit and Rust health gate as the CLI. Server errors return
generic tool errors; raw backend responses and unexpected fields are never
forwarded. stdout contains only newline-delimited JSON-RPC. A client must
finish initialization before calling tools.

Supported negotiated stdio handshake revisions: **2025-11-25**, 2025-06-18,
2025-03-26 and 2024-11-05. Older revisions receive JSON text content; the
two newer revisions also receive structured content. The newer 2026-07-28
stateless protocol is not implemented; clients that support legacy
handshake discovery can select/fall back to one of the supported revisions.
Requests are processed sequentially with bounded frames (64 KiB), replies
(4 MiB) and HTTP request timeouts (10 seconds per request). Cancellation
notifications are accepted without a response but cannot interrupt an
in-flight read; close stdin to end the adapter after pending work. There
is no MCP HTTP transport, resource or prompt provider.

Protocol references: [lifecycle](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle),
[stdio transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports),
[tool discovery/calls](https://modelcontextprotocol.io/specification/2025-11-25/server/tools).

## Limitations
The original npm CLI and Node MCP retain their own independent behavior and
are unchanged for unsupported commands. There is no Rust `login`, `logout`,
`whoami`, generic `call`, execution, terminal input, mutating session command,
SSH command/file transfer or streaming in this milestone. Do not silently
route those commands to a legacy API; they require separate authorized
migration work and approval-aware integration tests.

Run isolated automated tests using:
```sh
cargo test --locked
```
Tests only contact disposable loopback mock servers; no credential store,
real external host, live provider, or shell execution is involved.
