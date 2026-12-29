from __future__ import annotations

import errno
import json
import sys
from pathlib import Path

import pytest
from fastapi import FastAPI
from fastapi.testclient import TestClient

from backend.agent.mcp_manager import McpManager, McpServerStatus
from backend.agent.mcp_store import McpStore
from backend.main import app

ECHO = Path(__file__).parent / "mcp_fakes" / "echo_server.py"
BASE = "/api/settings/mcp"
SECRET = "Bearer secret-token"
CONTEXT7 = {
    "name": "context7",
    "transport": "http",
    "url": "https://mcp.context7.com/mcp",
    "headers": {"Authorization": SECRET},
}
CORRUPT_DETAIL = {"detail": "mcp.json is unreadable or invalid"}


class FakeManager:
    """Record connection changes without starting processes or using the network."""

    def __init__(self) -> None:
        self.calls: list[tuple[str, str]] = []
        self.statuses: list[McpServerStatus] = []
        self.store_error = ""

    async def reload_server(self, name: str) -> None:
        self.calls.append(("reload", name))

    async def disconnect_server(self, name: str) -> None:
        self.calls.append(("disconnect", name))

    def list_status(self) -> list[McpServerStatus]:
        return self.statuses


@pytest.fixture
def store(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> McpStore:
    # The store ensures the real config dir on write; keep tests out of ~/.winkterm.
    monkeypatch.setattr("backend.agent.mcp_store._ensure_config_dir", lambda: None)
    store = McpStore(config_file=tmp_path / "mcp.json")
    monkeypatch.setattr("backend.api.routes.get_mcp_store", lambda: store)
    return store


@pytest.fixture
def manager(monkeypatch: pytest.MonkeyPatch) -> FakeManager:
    manager = FakeManager()
    monkeypatch.setattr("backend.api.routes.get_mcp_manager", lambda: manager)
    return manager


@pytest.fixture
def graph_reloads(monkeypatch: pytest.MonkeyPatch) -> list[None]:
    """One entry per `AgentFactory().reload()` call."""
    reloads: list[None] = []
    monkeypatch.setattr(
        "backend.api.routes.AgentFactory.reload", lambda self: reloads.append(None)
    )
    return reloads


@pytest.fixture
def client(store: McpStore, manager: FakeManager, graph_reloads: list[None]) -> TestClient:
    # require_web_auth only exempts localhost; the default client host is "testclient".
    return TestClient(app, client=("127.0.0.1", 50000))


@pytest.fixture
def created(client: TestClient, manager: FakeManager, graph_reloads: list[None]) -> None:
    """Store context7, then forget the reloads that caused."""
    assert client.post(BASE, json=CONTEXT7).status_code == 200
    manager.calls.clear()
    graph_reloads.clear()


def test_parse_route_is_not_captured_as_server_name(client: TestClient, store: McpStore) -> None:
    response = client.post(f"{BASE}/parse", json={"text": '{"command":"npx","args":["-y","demo"]}'})
    assert response.status_code == 200
    assert response.json()["servers"][0]["transport"] == "stdio"
    assert not store.config_file.exists()


def test_parse_rejects_invalid_text(client: TestClient) -> None:
    response = client.post(f"{BASE}/parse", json={"text": "not json"})
    assert response.status_code == 400
    assert "invalid JSON" in response.json()["detail"]


def test_create_persists_and_reloads(
    client: TestClient, store: McpStore, manager: FakeManager, graph_reloads: list[None]
) -> None:
    response = client.post(BASE, json=CONTEXT7)
    assert response.status_code == 200
    assert SECRET not in response.text
    # A second store proves the server reached the disk.
    saved = McpStore(config_file=store.config_file).get_server("context7")
    assert saved.headers == {"Authorization": SECRET}
    assert manager.calls == [("reload", "context7")]
    assert len(graph_reloads) == 1


def test_list_omits_secrets(client: TestClient, created: None) -> None:
    response = client.get(BASE)
    listed = response.json()["servers"][0]
    assert "headers" not in listed
    assert "env" not in listed
    assert SECRET not in response.text
    detail = client.get(f"{BASE}/context7").json()
    assert detail["headers"]["Authorization"] != SECRET
    assert detail["url"] == CONTEXT7["url"]


def test_list_merges_manager_status(
    client: TestClient, created: None, manager: FakeManager
) -> None:
    manager.statuses = [
        McpServerStatus(name="context7", status="connected", tool_count=2, oauth_logged_in=True)
    ]
    assert client.get(BASE).json()["servers"] == [
        {
            "name": "context7",
            "transport": "http",
            "enabled": True,
            "require_approval": False,
            "status": "connected",
            "error": "",
            "tool_count": 2,
            "oauth_logged_in": True,
        }
    ]


def test_list_status_of_server_unknown_to_manager(
    client: TestClient, created: None, manager: FakeManager
) -> None:
    assert client.get(BASE).json()["servers"][0]["status"] == "connecting"
    # start() gave up on a corrupt file that has since been repaired by hand.
    manager.store_error = "mcp.json is unreadable or invalid"
    listed = client.get(BASE).json()["servers"][0]
    assert (listed["status"], listed["error"]) == ("error", manager.store_error)


def test_disabled_server_is_always_listed_as_disabled(
    client: TestClient, created: None, manager: FakeManager
) -> None:
    client.put(f"{BASE}/context7/enabled", json={"enabled": False})
    manager.statuses = [McpServerStatus(name="context7", status="connected", tool_count=2)]
    listed = client.get(BASE).json()["servers"][0]
    assert (listed["status"], listed["tool_count"]) == ("disabled", 0)


@pytest.mark.parametrize(
    "changes",
    [
        {"name": "Bad_Name"},
        {"name": "../etc"},
        {"name": ""},
        {"transport": "sse"},
        {"url": ""},
        {"command": "npx"},
    ],
    ids=["name", "traversal", "no-name", "transport", "no-url", "mixed"],
)
def test_create_rejects_invalid_server(
    client: TestClient,
    store: McpStore,
    manager: FakeManager,
    graph_reloads: list[None],
    changes: dict,
) -> None:
    response = client.post(BASE, json={**CONTEXT7, **changes})
    assert response.status_code == 400
    assert not store.config_file.exists()
    assert manager.calls == []
    assert graph_reloads == []


def test_create_rejects_duplicate(client: TestClient, created: None) -> None:
    response = client.post(BASE, json=CONTEXT7)
    assert response.status_code == 400
    assert "context7" in response.json()["detail"]


def test_batch_import_creates_all_servers(
    client: TestClient, manager: FakeManager, graph_reloads: list[None]
) -> None:
    servers = {
        "local": {"command": "npx", "env": {"API_KEY": "secret-token-value"}},
        "remote": {"url": "https://example.com/mcp"},
    }
    response = client.post(BASE, json={"mcpServers": servers})
    assert response.status_code == 200
    assert "secret-token-value" not in response.text
    assert [item["name"] for item in response.json()["servers"]] == ["local", "remote"]
    assert sorted(manager.calls) == [("reload", "local"), ("reload", "remote")]
    assert len(graph_reloads) == 1


@pytest.mark.parametrize("bad", ["context7", "Bad_Name"], ids=["duplicate", "invalid"])
def test_batch_import_is_all_or_nothing(
    client: TestClient, created: None, manager: FakeManager, bad: str
) -> None:
    servers = {"fine": {"command": "npx"}, bad: {"command": "npx"}}
    response = client.post(BASE, json={"mcpServers": servers})
    assert response.status_code == 400
    assert bad in response.json()["detail"]
    assert [item["name"] for item in client.get(BASE).json()["servers"]] == ["context7"]
    assert manager.calls == []


def test_empty_batch_is_rejected(client: TestClient) -> None:
    assert client.post(BASE, json={"mcpServers": {}}).status_code == 400


def test_update_with_masked_secret_keeps_stored_value(
    client: TestClient,
    created: None,
    store: McpStore,
    manager: FakeManager,
    graph_reloads: list[None],
) -> None:
    masked = client.get(f"{BASE}/context7").json()["headers"]
    response = client.put(
        f"{BASE}/context7", json={"url": "https://example.com/mcp", "headers": masked}
    )
    assert response.status_code == 200
    assert response.json()["headers"] == masked
    saved = store.get_server("context7")
    assert saved.url == "https://example.com/mcp"
    assert saved.headers == {"Authorization": SECRET}
    assert manager.calls == [("reload", "context7")]
    assert len(graph_reloads) == 1


def test_update_leaves_omitted_fields_unchanged(
    client: TestClient, created: None, store: McpStore
) -> None:
    before = store.get_server("context7")
    assert client.put(f"{BASE}/context7", json={"name": "context7"}).status_code == 200
    assert store.get_server("context7") == before


def test_update_cannot_rename(client: TestClient, created: None, manager: FakeManager) -> None:
    response = client.put(f"{BASE}/context7", json={"name": "renamed"})
    assert response.status_code == 400
    assert "renaming" in response.json()["detail"]
    assert manager.calls == []


def test_set_enabled_reloads(
    client: TestClient,
    created: None,
    store: McpStore,
    manager: FakeManager,
    graph_reloads: list[None],
) -> None:
    for enabled in (False, True):
        response = client.put(f"{BASE}/context7/enabled", json={"enabled": enabled})
        assert response.status_code == 200
        assert response.json()["enabled"] is enabled
        assert "headers" not in response.json()
        assert store.get_server("context7").enabled is enabled
    assert manager.calls == [("reload", "context7")] * 2
    assert len(graph_reloads) == 2


def test_require_approval_only_writes_store(
    client: TestClient,
    created: None,
    store: McpStore,
    manager: FakeManager,
    graph_reloads: list[None],
) -> None:
    response = client.put(f"{BASE}/context7/require-approval", json={"require_approval": True})
    assert response.status_code == 200
    assert response.json()["require_approval"] is True
    assert store.get_server("context7").require_approval is True
    assert manager.calls == []
    assert graph_reloads == []


def test_delete_disconnects_and_empties_list(
    client: TestClient, created: None, manager: FakeManager, graph_reloads: list[None]
) -> None:
    assert client.delete(f"{BASE}/context7").status_code == 200
    assert client.get(BASE).json()["servers"] == []
    assert manager.calls == [("disconnect", "context7")]
    assert len(graph_reloads) == 1


def test_delete_succeeds_when_oauth_store_is_unreadable(
    client: TestClient,
    created: None,
    store: McpStore,
    manager: FakeManager,
    graph_reloads: list[None],
    caplog: pytest.LogCaptureFixture,
) -> None:
    # A file where the OAuth directory should be makes login cleanup fail.
    (store.config_file.parent / "mcp-oauth").write_text("not a directory", encoding="utf-8")
    with caplog.at_level("ERROR"):
        response = client.delete(f"{BASE}/context7")
    assert response.status_code == 200
    assert client.get(BASE).json()["servers"] == []
    assert manager.calls == [("disconnect", "context7")]
    assert len(graph_reloads) == 1
    assert "context7" in caplog.text
    assert str(store.config_file.parent) not in response.text


SERVER_REQUESTS = [
    pytest.param("GET", "/context7", None, id="get"),
    pytest.param("PUT", "/context7", {"url": "https://example.com"}, id="update"),
    pytest.param("PUT", "/context7/enabled", {"enabled": True}, id="enable"),
    pytest.param("PUT", "/context7/require-approval", {"require_approval": True}, id="approval"),
    pytest.param("DELETE", "/context7", None, id="delete"),
]


@pytest.mark.parametrize(("method", "path", "body"), SERVER_REQUESTS)
def test_missing_server_returns_404(
    client: TestClient, manager: FakeManager, method: str, path: str, body: dict | None
) -> None:
    response = client.request(method, f"{BASE}{path}", json=body)
    assert response.status_code == 404
    # Distinguishes the handler's 404 from the router's generic "Not Found".
    assert response.json()["detail"] == "context7"
    assert manager.calls == []


@pytest.mark.parametrize(
    ("method", "path", "body"),
    [
        pytest.param("GET", "", None, id="list"),
        pytest.param("POST", "", CONTEXT7, id="create"),
        *SERVER_REQUESTS,
    ],
)
def test_corrupt_file_returns_500_and_is_unchanged(
    client: TestClient, store: McpStore, method: str, path: str, body: dict | None
) -> None:
    store.config_file.write_text("{broken", encoding="utf-8")
    response = client.request(method, f"{BASE}{path}", json=body)
    assert response.status_code == 500
    assert response.json() == CORRUPT_DETAIL
    assert store.config_file.read_text(encoding="utf-8") == "{broken"


def test_write_failure_returns_detail_without_path(
    client: TestClient,
    created: None,
    store: McpStore,
    manager: FakeManager,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    def fail_write(path: Path, *args: object) -> None:
        raise OSError(errno.ENOSPC, "No space left on device", str(path))

    monkeypatch.setattr("backend.agent.mcp_store._atomic_write", fail_write)
    response = client.put(f"{BASE}/context7/enabled", json={"enabled": False})
    assert response.status_code == 500
    assert response.json() == {"detail": "Failed to update mcp server: No space left on device"}
    assert manager.calls == []


def test_real_manager_connects_and_disconnects(
    store: McpStore, graph_reloads: list[None], monkeypatch: pytest.MonkeyPatch
) -> None:
    from backend.api.routes import router

    manager = McpManager(store=store)
    monkeypatch.setattr("backend.api.routes.get_mcp_manager", lambda: manager)
    # A bare app avoids the real lifespan; `with` keeps one event loop, which
    # the connection needs to outlive the request that opened it.
    bare = FastAPI()
    bare.include_router(router, prefix="/api")
    with TestClient(bare) as client:
        payload = {
            "name": "echo",
            "transport": "stdio",
            "command": sys.executable,
            "args": [str(ECHO)],
        }
        assert client.post(BASE, json=payload).status_code == 200
        listed = client.get(BASE).json()["servers"][0]
        assert listed["status"] == "connected", listed["error"]
        assert listed["tool_count"] > 0
        assert client.delete(f"{BASE}/echo").status_code == 200
        assert manager.list_status() == []
    assert json.loads(store.config_file.read_text(encoding="utf-8")) == {"servers": {}}


def test_remote_client_requires_auth(client: TestClient, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr("backend.api.auth_routes.resolve_web_key", lambda: "secret")
    remote = TestClient(app, client=("203.0.113.5", 50000))
    assert remote.get(BASE).status_code == 401
