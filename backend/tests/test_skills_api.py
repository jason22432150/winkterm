from __future__ import annotations

import errno
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from backend.agent.skills import SkillStore
from backend.main import app


VALID = """---
name: nginx-502
description: Diagnose nginx 502.
---

Check nginx -t first.
"""


@pytest.fixture
def store(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> SkillStore:
    # The store ensures the real config dir on write; keep tests out of ~/.winkterm.
    monkeypatch.setattr("backend.agent.skills._ensure_config_dir", lambda: None)
    store = SkillStore(root=tmp_path / "skills", state_file=tmp_path / "skills.json")
    monkeypatch.setattr("backend.api.routes.get_skill_store", lambda: store)
    return store


@pytest.fixture
def client(store: SkillStore) -> TestClient:
    # require_web_auth only exempts localhost; the default client host is "testclient".
    return TestClient(app, client=("127.0.0.1", 50000))


def _create(client: TestClient) -> None:
    response = client.post("/api/settings/skills", json={"name": "nginx-502", "content": VALID})
    assert response.status_code == 200


def test_create_list_disable_delete_skill(client: TestClient) -> None:
    _create(client)
    listed = client.get("/api/settings/skills")
    assert listed.json()["skills"] == [
        {
            "name": "nginx-502",
            "description": "Diagnose nginx 502.",
            "enabled": True,
            "valid": True,
            "error": "",
        }
    ]
    disabled = client.put("/api/settings/skills/nginx-502/enabled", json={"enabled": False})
    assert disabled.status_code == 200
    assert disabled.json()["enabled"] is False
    assert client.get("/api/settings/skills").json()["skills"][0]["enabled"] is False
    deleted = client.delete("/api/settings/skills/nginx-502")
    assert deleted.status_code == 200
    assert client.get("/api/settings/skills").json()["skills"] == []


def test_create_rejects_invalid_frontmatter(client: TestClient) -> None:
    response = client.post("/api/settings/skills", json={"name": "nginx-502", "content": "nope"})
    assert response.status_code == 400


@pytest.mark.parametrize("name", ["../etc", "/tmp/evil", "Bad_Name", ""])
def test_create_rejects_unsafe_or_invalid_name(
    client: TestClient, store: SkillStore, name: str
) -> None:
    # Matching frontmatter ensures the name check itself is what rejects the request.
    content = VALID.replace("nginx-502", name, 1)
    response = client.post("/api/settings/skills", json={"name": name, "content": content})
    assert response.status_code == 400
    assert "invalid skill name" in response.json()["detail"]
    assert not store.root.exists()


def test_create_rejects_name_mismatch(client: TestClient, store: SkillStore) -> None:
    response = client.post("/api/settings/skills", json={"name": "other", "content": VALID})
    assert response.status_code == 400
    assert not (store.root / "other").exists()


def test_create_rejects_duplicate(client: TestClient) -> None:
    _create(client)
    response = client.post("/api/settings/skills", json={"name": "nginx-502", "content": VALID})
    assert response.status_code == 400


def test_get_skill_includes_content(client: TestClient) -> None:
    _create(client)
    response = client.get("/api/settings/skills/nginx-502")
    assert response.status_code == 200
    assert response.json() == {
        "name": "nginx-502",
        "description": "Diagnose nginx 502.",
        "enabled": True,
        "valid": True,
        "error": "",
        "content": VALID,
    }


def test_update_replaces_content_and_keeps_enabled_state(client: TestClient) -> None:
    _create(client)
    client.put("/api/settings/skills/nginx-502/enabled", json={"enabled": False})
    updated = VALID + "Then check the logs.\n"
    response = client.put("/api/settings/skills/nginx-502", json={"content": updated})
    assert response.status_code == 200
    assert response.json()["content"] == updated
    assert response.json()["enabled"] is False


def test_update_cannot_rename(client: TestClient) -> None:
    _create(client)
    renamed = VALID.replace("name: nginx-502", "name: renamed")
    response = client.put("/api/settings/skills/nginx-502", json={"content": renamed})
    assert response.status_code == 400
    assert client.get("/api/settings/skills/nginx-502").json()["content"] == VALID
    assert client.get("/api/settings/skills/renamed").status_code == 404


@pytest.mark.parametrize(
    ("method", "suffix", "body"),
    [
        ("PUT", "", {"content": VALID}),
        ("PUT", "/enabled", {"enabled": True}),
        ("DELETE", "", None),
    ],
    ids=["update", "enable", "delete"],
)
# "..%5Cetc" decodes to a backslash traversal, which still fits in one path segment.
@pytest.mark.parametrize("name", ["Bad_Name", "..%5Cetc"])
def test_write_routes_reject_invalid_name(
    client: TestClient, method: str, suffix: str, body: dict | None, name: str
) -> None:
    response = client.request(method, f"/api/settings/skills/{name}{suffix}", json=body)
    assert response.status_code == 400
    assert "invalid skill name" in response.json()["detail"]


@pytest.mark.parametrize(
    ("method", "suffix", "body"),
    [
        ("GET", "", None),
        ("PUT", "", {"content": VALID}),
        ("PUT", "/enabled", {"enabled": True}),
    ],
    ids=["get", "update", "enable"],
)
def test_missing_skill_returns_404(
    client: TestClient, method: str, suffix: str, body: dict | None
) -> None:
    response = client.request(method, f"/api/settings/skills/nginx-502{suffix}", json=body)
    assert response.status_code == 404
    # Distinguishes the handler's 404 from the router's generic "Not Found".
    assert response.json()["detail"] == "nginx-502"


def test_invalid_skill_is_listed_but_cannot_be_enabled(
    client: TestClient, store: SkillStore
) -> None:
    folder = store.root / "broken"
    folder.mkdir(parents=True)
    (folder / "SKILL.md").write_text("# no frontmatter\n", encoding="utf-8")
    listed = client.get("/api/settings/skills").json()["skills"]
    assert listed[0]["valid"] is False
    assert listed[0]["error"]
    response = client.put("/api/settings/skills/broken/enabled", json={"enabled": True})
    assert response.status_code == 400


@pytest.mark.parametrize(
    ("method", "path", "body", "action"),
    [
        ("POST", "", {"name": "new-skill", "content": VALID.replace("nginx-502", "new-skill")}, "create"),
        ("PUT", "/nginx-502", {"content": VALID}, "update"),
        ("PUT", "/nginx-502/enabled", {"enabled": False}, "update"),
        ("DELETE", "/nginx-502", None, "delete"),
    ],
    ids=["create", "update", "enable", "delete"],
)
def test_store_write_failure_returns_json_detail(
    client: TestClient,
    monkeypatch: pytest.MonkeyPatch,
    caplog: pytest.LogCaptureFixture,
    method: str,
    path: str,
    body: dict | None,
    action: str,
) -> None:
    _create(client)

    def fail_write(self: Path, *args: object, **kwargs: object) -> int:
        raise OSError(errno.ENOSPC, "No space left on device", str(self))

    monkeypatch.setattr(Path, "write_text", fail_write)
    response = client.request(method, f"/api/settings/skills{path}", json=body)
    assert response.status_code == 500
    # The UI toasts this text, so it names the cause but not the server path.
    assert response.json() == {"detail": f"Failed to {action} skill: No space left on device"}
    assert any(r.name == "routes" and r.exc_info for r in caplog.records)


def test_remote_client_requires_auth(store: SkillStore, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr("backend.api.auth_routes.resolve_web_key", lambda: "secret")
    remote = TestClient(app, client=("203.0.113.5", 50000))
    assert remote.get("/api/settings/skills").status_code == 401
