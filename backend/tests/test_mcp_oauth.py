from __future__ import annotations

import os
import sys
from collections.abc import Iterator
from pathlib import Path
from urllib.parse import parse_qsl, urlsplit

import pytest
from fastapi import FastAPI
from fastapi.testclient import TestClient

from backend.agent.mcp_manager import McpManager, McpServerStatus
from backend.agent.mcp_store import McpServerConfig, McpStore, McpStoreError
from backend.main import app
from backend.tests.mcp_fakes.oauth_server import OAuthServer
from backend.tests.private_file_assertions import assert_private_file
from backend.agent.mcp_oauth import _load_or_create_key

BASE = "/api/settings/mcp"
UNKNOWN_CALLBACK = "http://127.0.0.1:8000/callback?code=abc&state=unknown"


@pytest.fixture
def store(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> McpStore:
    # Logins are saved next to mcp.json, so this also keeps them out of ~/.winkterm.
    monkeypatch.setattr("backend.agent.mcp_store._ensure_config_dir", lambda: None)
    store = McpStore(config_file=tmp_path / "mcp.json")
    monkeypatch.setattr("backend.api.routes.get_mcp_store", lambda: store)
    return store


@pytest.fixture
def server() -> Iterator[OAuthServer]:
    with OAuthServer() as server:
        yield server


def _add_remote(store: McpStore, url: str, name: str = "remote", **extra) -> None:
    store.create_server(McpServerConfig(name=name, transport="http", url=url, **extra))


async def _log_in(manager: McpManager, server: OAuthServer, name: str = "remote") -> McpServerStatus:
    auth_url = (await manager.start_oauth(name))["auth_url"]
    return await manager.finish_oauth(name, server.approve(auth_url))


def _saved_files(store: McpStore) -> dict[str, bytes]:
    root = store.config_file.parent
    return {p.relative_to(root).as_posix(): p.read_bytes() for p in root.rglob("*") if p.is_file()}


# --- manager: login ---


@pytest.mark.asyncio
async def test_login_connects_and_keeps_custom_headers(store: McpStore, server: OAuthServer) -> None:
    _add_remote(store, server.url, headers={"X-Test": "1", "Authorization": "Bearer old-key"})
    manager = McpManager(store=store)
    await manager.start()
    try:
        before = manager.list_status()[0]
        assert (before.status, before.oauth_logged_in) == ("needs_login", False)

        server.mcp_headers.clear()
        status = await _log_in(manager, server)
        assert (status.status, status.error, status.tool_count) == ("connected", "", 3)
        assert status.oauth_logged_in is True
        assert manager.list_status() == [status]
        assert await manager.call_tool("remote__no_schema", {}) == "no_schema:{}"

        # SDK discovery sends one request without the user's headers; MCP traffic has them.
        sent = [headers for headers in server.mcp_headers if "x-test" in headers]
        assert sent
        assert {headers["authorization"] for headers in sent} == {f"Bearer {server.issued[0]}"}
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_redirect_uri_is_loopback_with_issuer_hash(store: McpStore, server: OAuthServer) -> None:
    _add_remote(store, server.url)
    manager = McpManager(store=store)
    manager.oauth_callback_port = 8123
    auth_url = (await manager.start_oauth("remote"))["auth_url"]
    redirect = urlsplit(dict(parse_qsl(urlsplit(auth_url).query))["redirect_uri"])
    assert (redirect.scheme, redirect.netloc) == ("http", "127.0.0.1:8123")
    prefix, issuer_hash, suffix = redirect.path.rsplit("/", 2)
    assert (prefix, suffix) == ("/api/settings/mcp/oauth", "callback")
    assert len(issuer_hash) == 32


@pytest.mark.asyncio
async def test_credentials_are_encrypted_and_key_is_private(
    store: McpStore, server: OAuthServer
) -> None:
    _add_remote(store, server.url)
    manager = McpManager(store=store)
    try:
        await _log_in(manager, server)
    finally:
        await manager.stop()
    files = _saved_files(store)
    assert set(files) == {"mcp.json", "mcp-oauth.key", "mcp-oauth/oauth.sqlite3"}
    assert server.issued
    for content in files.values():
        assert not any(token.encode() in content for token in server.issued)
    key_file = store.config_file.parent / "mcp-oauth.key"
    assert len(files["mcp-oauth.key"].strip()) >= 32
    assert_private_file(key_file)
    assert_private_file(store.config_file)


@pytest.mark.asyncio
async def test_login_and_pending_login_survive_a_restart(store: McpStore, server: OAuthServer) -> None:
    _add_remote(store, server.url)
    callback = server.approve((await McpManager(store=store).start_oauth("remote"))["auth_url"])

    second = McpManager(store=store)
    try:
        assert (await second.finish_oauth("remote", callback)).status == "connected"
    finally:
        await second.stop()

    third = McpManager(store=store)
    await third.start()
    try:
        status = third.list_status()[0]
        assert (status.status, status.oauth_logged_in) == ("connected", True)
    finally:
        await third.stop()


@pytest.mark.asyncio
async def test_repeated_callback_succeeds(store: McpStore, server: OAuthServer) -> None:
    """The browser may finish the login before the user also pastes the URL."""
    _add_remote(store, server.url)
    manager = McpManager(store=store)
    try:
        callback = server.approve((await manager.start_oauth("remote"))["auth_url"])
        for _ in range(2):
            status = await manager.finish_oauth("remote", f" {callback}\n")
            assert (status.status, status.oauth_logged_in) == ("connected", True)
        assert len(server.issued) == 2  # One access and one refresh token.
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_expired_token_is_refreshed_and_refusal_needs_login(
    store: McpStore, server: OAuthServer
) -> None:
    server.token_lifetime = 1
    _add_remote(store, server.url)
    manager = McpManager(store=store)
    try:
        await _log_in(manager, server)
        server.access_tokens.clear()
        assert await manager.call_tool("remote__no_schema", {}) == "no_schema:{}"
        assert manager.list_status()[0].status == "connected"

        server.access_tokens.clear()
        server.accepts_refresh = False
        result = await manager.call_tool("remote__no_schema", {})
        assert result == "Error: MCP server remote requires the user to log in"
        status = manager.list_status()[0]
        assert (status.status, status.oauth_logged_in, status.tool_count) == ("needs_login", False, 0)
        assert manager.cached_tools() == []

        # The refused login must not block a new one.
        server.accepts_refresh = True
        assert (await _log_in(manager, server)).status == "connected"
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_login_refused_while_connecting_needs_login(
    store: McpStore, server: OAuthServer
) -> None:
    server.token_lifetime = 1
    _add_remote(store, server.url)
    first = McpManager(store=store)
    await _log_in(first, server)
    await first.stop()

    server.access_tokens.clear()
    server.accepts_refresh = False
    second = McpManager(store=store)
    await second.start()
    status = second.list_status()[0]
    await second.stop()
    assert (status.status, status.error, status.oauth_logged_in) == ("needs_login", "", False)


@pytest.mark.asyncio
async def test_login_asks_for_the_scope_a_call_was_missing(
    store: McpStore, server: OAuthServer
) -> None:
    server.call_scope = "tools:write"
    _add_remote(store, server.url)
    manager = McpManager(store=store)
    try:
        await _log_in(manager, server)
        assert "log in" in await manager.call_tool("remote__no_schema", {})
        assert manager.list_status()[0].status == "needs_login"
        await _log_in(manager, server)
        assert await manager.call_tool("remote__no_schema", {}) == "no_schema:{}"
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_login_metadata_on_another_origin_needs_login(store: McpStore) -> None:
    with OAuthServer(supports_oauth=False) as server:
        server.unauthorized_challenge = 'Bearer resource_metadata="https://auth.example.com/meta"'
        _add_remote(store, server.url)
        manager = McpManager(store=store)
        await manager.start()
        status = manager.list_status()[0]
        await manager.stop()
    assert (status.status, status.error) == ("needs_login", "")


# --- manager: rejected requests ---


@pytest.mark.asyncio
async def test_start_rejects_stdio_and_unknown_servers(store: McpStore) -> None:
    store.create_server(McpServerConfig(name="local", transport="stdio", command="npx"))
    manager = McpManager(store=store)
    with pytest.raises(McpStoreError):
        await manager.start_oauth("local")
    with pytest.raises(McpStoreError):
        await manager.finish_oauth("local", UNKNOWN_CALLBACK)
    with pytest.raises(McpStoreError):
        await manager.logout_oauth("local")
    with pytest.raises(FileNotFoundError):
        await manager.start_oauth("missing")


@pytest.mark.asyncio
async def test_header_only_server_works_and_cannot_start_oauth(store: McpStore) -> None:
    with OAuthServer(supports_oauth=False, api_key="my-api-key") as server:
        _add_remote(store, server.url, headers={"Authorization": "Bearer my-api-key"})
        manager = McpManager(store=store)
        await manager.start()
        try:
            status = manager.list_status()[0]
            assert (status.status, status.oauth_logged_in) == ("connected", False)
            assert set(_saved_files(store)) == {"mcp.json"}
            with pytest.raises(McpStoreError):
                await manager.start_oauth("remote")
            assert manager.list_status()[0].status == "connected"
        finally:
            await manager.stop()


@pytest.mark.asyncio
@pytest.mark.parametrize(
    "callback",
    [
        UNKNOWN_CALLBACK,
        "http://127.0.0.1:8000/callback?state=unknown",
        "http://127.0.0.1:8000/callback?code=abc",
        "http://[broken?code=abc&state=x",
        "",
    ],
    ids=["not-started", "no-code", "no-state", "malformed", "empty"],
)
async def test_invalid_callback_is_rejected(
    store: McpStore, server: OAuthServer, callback: str
) -> None:
    _add_remote(store, server.url)
    with pytest.raises(McpStoreError):
        await McpManager(store=store).finish_oauth("remote", callback)


@pytest.mark.asyncio
async def test_callback_of_another_server_or_url_is_rejected(
    store: McpStore, server: OAuthServer
) -> None:
    _add_remote(store, server.url)
    _add_remote(store, server.url, name="other")
    manager = McpManager(store=store)
    callback = server.approve((await manager.start_oauth("remote"))["auth_url"])
    with pytest.raises(McpStoreError):
        await manager.finish_oauth("other", callback)
    store.update_server("remote", {"url": f"{server.origin}/moved"})
    with pytest.raises(McpStoreError):
        await manager.finish_oauth("remote", callback)
    assert server.issued == []


@pytest.mark.asyncio
async def test_declined_login_is_reported(store: McpStore, server: OAuthServer) -> None:
    _add_remote(store, server.url)
    manager = McpManager(store=store)
    callback = server.approve((await manager.start_oauth("remote"))["auth_url"])
    declined = callback.replace("code=code-0", "error=access_denied")
    with pytest.raises(McpStoreError, match="declined"):
        await manager.finish_oauth("remote", declined)


@pytest.mark.asyncio
async def test_unreadable_login_store_does_not_block_header_only_servers(store: McpStore) -> None:
    (store.config_file.parent / "mcp-oauth").write_text("not a directory", encoding="utf-8")
    with OAuthServer(supports_oauth=False, api_key="my-api-key") as server:
        _add_remote(store, server.url, headers={"Authorization": "Bearer my-api-key"})
        manager = McpManager(store=store)
        await manager.start()
        status = manager.list_status()[0]
        await manager.stop()
    assert (status.status, status.oauth_logged_in) == ("connected", False)


# --- manager: logout ---


@pytest.mark.asyncio
async def test_logout_revokes_and_needs_login_again(store: McpStore, server: OAuthServer) -> None:
    _add_remote(store, server.url)
    manager = McpManager(store=store)
    try:
        await _log_in(manager, server)
        status = await manager.logout_oauth("remote")
        assert (status.status, status.oauth_logged_in) == ("needs_login", False)
        assert server.revoked == [server.issued[1]]
        # Logging out again is harmless.
        assert (await manager.logout_oauth("remote")).status == "needs_login"
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_logout_only_affects_that_server(store: McpStore, server: OAuthServer) -> None:
    with OAuthServer() as second:
        _add_remote(store, server.url)
        _add_remote(store, second.url, name="other")
        manager = McpManager(store=store)
        try:
            await _log_in(manager, server)
            await _log_in(manager, second, "other")
            await manager.logout_oauth("remote")
            assert [(s.name, s.oauth_logged_in) for s in manager.list_status()] == [
                ("other", True),
                ("remote", False),
            ]
        finally:
            await manager.stop()


# --- API ---


@pytest.fixture
def client(store: McpStore, monkeypatch: pytest.MonkeyPatch) -> Iterator[TestClient]:
    """The settings routes with a real manager, on one event loop so connections stay open."""
    from backend.api.routes import router

    manager = McpManager(store=store)
    monkeypatch.setattr("backend.api.routes.get_mcp_manager", lambda: manager)
    monkeypatch.setattr("backend.api.routes.AgentFactory.reload", lambda self: None)
    bare = FastAPI()
    bare.include_router(router, prefix="/api")
    with TestClient(bare, base_url="http://127.0.0.1:8000") as client:
        yield client
        client.portal.call(manager.stop)


def _create(client: TestClient, url: str) -> None:
    payload = {"name": "remote", "transport": "http", "url": url}
    assert client.post(BASE, json=payload).status_code == 200


def _start(client: TestClient) -> str:
    response = client.post(f"{BASE}/remote/oauth/start")
    assert response.status_code == 200, response.text
    return response.json()["auth_url"]


def test_oauth_start_returns_auth_url(client: TestClient, monkeypatch: pytest.MonkeyPatch) -> None:
    async def fake_start(name: str):
        assert name == "context7"
        return {"auth_url": "https://example.com/login"}

    monkeypatch.setattr(
        "backend.api.routes.get_mcp_manager",
        lambda: type("M", (), {"start_oauth": staticmethod(fake_start)})(),
    )
    response = client.post(f"{BASE}/context7/oauth/start")
    assert response.status_code == 200
    assert response.json()["auth_url"] == "https://example.com/login"


def test_api_login_and_logout_never_return_tokens(client: TestClient, server: OAuthServer) -> None:
    _create(client, server.url)
    callback = server.approve(_start(client))
    finished = client.post(f"{BASE}/remote/oauth/callback", json={"callback_url": callback})
    assert finished.status_code == 200
    assert (finished.json()["status"], finished.json()["oauth_logged_in"]) == ("connected", True)
    listed = client.get(BASE)
    assert listed.json()["servers"] == [finished.json()]
    detail = client.get(f"{BASE}/remote")
    logged_out = client.post(f"{BASE}/remote/oauth/logout")
    assert logged_out.status_code == 200
    assert logged_out.json()["status"] == "needs_login"
    assert logged_out.json()["oauth_logged_in"] is False
    for response in (finished, listed, detail, logged_out):
        assert not any(token in response.text for token in server.issued)


def test_browser_redirect_finishes_the_login(client: TestClient, server: OAuthServer) -> None:
    _create(client, server.url)
    response = client.get(server.approve(_start(client)))
    assert response.status_code == 200
    assert response.headers["content-type"].startswith("text/html")
    assert response.headers["cache-control"] == "no-store"
    listed = client.get(BASE).json()["servers"][0]
    assert (listed["status"], listed["oauth_logged_in"]) == ("connected", True)


def test_browser_redirect_with_unknown_state_shows_an_escaped_error(client: TestClient) -> None:
    response = client.get(f"{BASE}/oauth/abc/callback?code=<script>&state=<script>")
    assert response.status_code == 400
    assert response.headers["content-type"].startswith("text/html")
    assert "<script>" not in response.text


def test_disabled_server_keeps_showing_its_login(client: TestClient, server: OAuthServer) -> None:
    _create(client, server.url)
    callback = server.approve(_start(client))
    client.post(f"{BASE}/remote/oauth/callback", json={"callback_url": callback})
    response = client.put(f"{BASE}/remote/enabled", json={"enabled": False})
    assert (response.json()["status"], response.json()["oauth_logged_in"]) == ("disabled", True)


@pytest.mark.parametrize("change", ["delete", "new-url"])
def test_delete_and_url_change_clear_the_login(
    client: TestClient, store: McpStore, server: OAuthServer, change: str
) -> None:
    _create(client, server.url)
    callback = server.approve(_start(client))
    client.post(f"{BASE}/remote/oauth/callback", json={"callback_url": callback})
    if change == "delete":
        assert client.delete(f"{BASE}/remote").status_code == 200
    else:
        moved = {"url": f"{server.origin}/moved"}
        assert client.put(f"{BASE}/remote", json=moved).status_code == 200
        assert client.delete(f"{BASE}/remote").status_code == 200
    assert server.revoked == [server.issued[1]]

    # A new server with the same name and URL must not inherit the login.
    _create(client, server.url)
    listed = client.get(BASE).json()["servers"][0]
    assert (listed["status"], listed["oauth_logged_in"]) == ("needs_login", False)


def test_api_errors(client: TestClient, store: McpStore) -> None:
    store.create_server(McpServerConfig(name="local", transport="stdio", command="npx"))
    body = {"callback_url": UNKNOWN_CALLBACK}
    for action, payload in (("start", None), ("callback", body), ("logout", None)):
        assert client.post(f"{BASE}/local/oauth/{action}", json=payload).status_code == 400
        missing = client.post(f"{BASE}/missing/oauth/{action}", json=payload)
        assert (missing.status_code, missing.json()["detail"]) == (404, "missing")


def test_remote_start_without_oauth_returns_400(client: TestClient) -> None:
    with OAuthServer(supports_oauth=False) as server:
        _create(client, server.url)
        response = client.post(f"{BASE}/remote/oauth/start")
    assert response.status_code == 400
    assert response.json()["detail"]


def test_oauth_routes_require_auth_for_remote_clients(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr("backend.api.auth_routes.resolve_web_key", lambda: "secret")
    remote = TestClient(app, client=("203.0.113.5", 50000))
    assert remote.post(f"{BASE}/remote/oauth/start").status_code == 401
    assert remote.get(f"{BASE}/oauth/abc/callback?code=a&state=b").status_code == 401


def test_existing_oauth_key_is_protected_without_rotation(tmp_path: Path) -> None:
    key_file = tmp_path / "mcp-oauth.key"
    original = "x" * 48
    key_file.write_text(original, encoding="utf-8")
    if sys.platform != "win32":
        os.chmod(key_file, 0o644)
    assert _load_or_create_key(key_file) == original
    assert key_file.read_text(encoding="utf-8") == original
    assert_private_file(key_file)


def test_oauth_key_symlink_is_rejected_without_changing_target(tmp_path: Path) -> None:
    target = tmp_path / "unrelated.txt"
    target.write_text("x" * 48, encoding="utf-8")
    key = tmp_path / "mcp-oauth.key"
    try:
        key.symlink_to(target)
    except OSError:
        pytest.skip("this test runner cannot create symlinks")
    if sys.platform != "win32":
        os.chmod(target, 0o644)
    before = target.stat().st_mode
    with pytest.raises(OSError, match="regular file"):
        _load_or_create_key(key)
    assert target.stat().st_mode == before
    assert target.read_text(encoding="utf-8") == "x" * 48


def test_oauth_key_hardlink_is_rejected_without_changing_target(tmp_path: Path) -> None:
    target = tmp_path / "unrelated.txt"
    target.write_text("y" * 48, encoding="utf-8")
    key = tmp_path / "mcp-oauth.key"
    try:
        os.link(target, key)
    except OSError:
        pytest.skip("this test runner cannot create hardlinks")
    if sys.platform != "win32":
        os.chmod(target, 0o644)
    before = target.stat().st_mode
    with pytest.raises(OSError, match="regular file"):
        _load_or_create_key(key)
    assert target.stat().st_mode == before
    assert target.read_text(encoding="utf-8") == "y" * 48
