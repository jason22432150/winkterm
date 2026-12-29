"""Local MCP server that is also its own OAuth authorization server."""

from __future__ import annotations

import base64
import hashlib
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qsl, urlencode, urlsplit

from backend.tests.mcp_fakes import schemaless_server


class OAuthServer:
    """Accepts `api_key`, or an access token from a PKCE authorization code flow."""

    def __init__(self, *, supports_oauth: bool = True, api_key: str = "") -> None:
        self.supports_oauth = supports_oauth
        self.api_key = api_key
        self.token_lifetime = 3600
        self.accepts_refresh = True
        self.unauthorized_challenge = ""
        """`WWW-Authenticate` header of 401 responses."""
        self.call_scope = ""
        """Scope a tool call needs; only a login that asked for it may call tools."""
        self.granted_scopes: list[str] = []
        self.access_tokens: set[str] = set()
        self.refresh_tokens: set[str] = set()
        self.issued: list[str] = []
        """Every access and refresh token ever issued."""
        self.revoked: list[str] = []
        self.registrations: list[dict] = []
        self.mcp_headers: list[dict[str, str]] = []
        self._codes: dict[str, dict[str, str]] = {}
        outer = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                reply = outer._metadata(self.path)
                self._reply(200 if reply else 404, reply or {})

            def do_POST(self) -> None:
                body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
                if self.path == "/mcp":
                    self._mcp(body)
                elif not outer.supports_oauth:
                    self._reply(404, {})
                elif self.path == "/register":
                    outer.registrations.append(json.loads(body))
                    self._reply(201, {**json.loads(body), "client_id": "client-1"})
                elif self.path == "/token":
                    tokens = outer._issue(dict(parse_qsl(body.decode())))
                    self._reply(200 if tokens else 400, tokens or {"error": "invalid_grant"})
                elif self.path == "/revoke":
                    token = dict(parse_qsl(body.decode()))["token"]
                    outer.revoked.append(token)
                    outer.access_tokens.clear()
                    outer.refresh_tokens.discard(token)
                    self._reply(200, {})
                else:
                    self._reply(404, {})

            def _mcp(self, body: bytes) -> None:
                headers = {key.lower(): value for key, value in self.headers.items()}
                outer.mcp_headers.append(headers)
                token = headers.get("authorization", "").removeprefix("Bearer ")
                if token not in outer.access_tokens and (not token or token != outer.api_key):
                    self._reply(401, {}, outer.unauthorized_challenge)
                    return
                message = json.loads(body)
                is_call = message.get("method") == "tools/call"
                if is_call and outer.call_scope and outer.call_scope not in outer.granted_scopes:
                    challenge = f'Bearer error="insufficient_scope", scope="{outer.call_scope}"'
                    self._reply(403, {}, challenge)
                    return
                response = schemaless_server.respond(message)
                self._reply(202 if response is None else 200, response)

            def _reply(self, status: int, payload: dict | None, challenge: str = "") -> None:
                body = b"" if payload is None else json.dumps(payload).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                if challenge:
                    self.send_header("WWW-Authenticate", challenge)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args) -> None:
                pass

        self._server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.origin = f"http://127.0.0.1:{self._server.server_port}"
        self.url = f"{self.origin}/mcp"
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)

    def __enter__(self) -> OAuthServer:
        self._thread.start()
        return self

    def __exit__(self, *exc) -> None:
        self._server.shutdown()
        self._server.server_close()
        self._thread.join()

    def approve(self, auth_url: str) -> str:
        """Act as a user who approves the login, and return the URL the browser is sent to."""
        assert auth_url.startswith(f"{self.origin}/authorize?")
        params = dict(parse_qsl(urlsplit(auth_url).query))
        assert params["code_challenge_method"] == "S256"
        code = f"code-{len(self._codes)}"
        self._codes[code] = params
        return f"{params['redirect_uri']}?{urlencode({'code': code, 'state': params['state']})}"

    def _metadata(self, path: str) -> dict | None:
        if not self.supports_oauth:
            return None
        if path == "/.well-known/oauth-protected-resource/mcp":
            return {"resource": self.url, "authorization_servers": [self.origin]}
        if path == "/.well-known/oauth-authorization-server":
            return {
                "issuer": self.origin,
                "authorization_endpoint": f"{self.origin}/authorize",
                "token_endpoint": f"{self.origin}/token",
                "registration_endpoint": f"{self.origin}/register",
                "revocation_endpoint": f"{self.origin}/revoke",
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["none"],
            }
        return None

    def _issue(self, form: dict[str, str]) -> dict | None:
        if form["grant_type"] == "refresh_token":
            if not self.accepts_refresh or form["refresh_token"] not in self.refresh_tokens:
                return None
        else:
            request = self._codes.pop(form["code"], None)
            digest = hashlib.sha256(form["code_verifier"].encode()).digest()
            challenge = base64.urlsafe_b64encode(digest).decode().rstrip("=")
            if request is None or request["code_challenge"] != challenge:
                return None
            if request["redirect_uri"] != form["redirect_uri"]:
                return None
            self.granted_scopes = request.get("scope", "").split()
        count = len(self.issued)
        access, refresh = f"access-secret-{count}", f"refresh-secret-{count}"
        self.issued += [access, refresh]
        self.access_tokens = {access}
        self.refresh_tokens = {refresh}
        return {
            "access_token": access,
            "refresh_token": refresh,
            "token_type": "Bearer",
            "expires_in": self.token_lifetime,
        }
