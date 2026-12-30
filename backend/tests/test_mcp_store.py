from __future__ import annotations

import json
from pathlib import Path

import pytest

from backend.agent import mcp_store
from backend.tests.private_file_assertions import assert_private_file
from backend.agent.mcp_store import McpServerConfig, McpStore, McpStoreCorruptError, McpStoreError


@pytest.fixture
def store(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> McpStore:
    monkeypatch.setattr("backend.agent.mcp_store._ensure_config_dir", lambda: None)
    return McpStore(config_file=tmp_path / "mcp.json")


def test_missing_file_means_no_servers(store: McpStore) -> None:
    assert store.list_servers() == []


def test_create_stdio_and_http_servers(store: McpStore) -> None:
    store.create_server(
        McpServerConfig(
            name="local-demo",
            transport="stdio",
            command="npx",
            args=["-y", "demo"],
            env={"TOKEN": "secret-value-1234"},
        )
    )
    store.create_server(
        McpServerConfig(
            name="context7",
            transport="http",
            url="https://mcp.context7.com/mcp",
            headers={"Authorization": "Bearer ctx7sk-secret"},
        )
    )
    names = [item.name for item in store.list_servers()]
    assert names == ["context7", "local-demo"]
    masked = store.masked_server("local-demo")
    assert masked["env"]["TOKEN"] != "secret-value-1234"
    assert "secret-value-1234" not in json.dumps(masked)


def test_rejects_mixed_transport_fields(store: McpStore) -> None:
    with pytest.raises(McpStoreError, match="stdio"):
        store.create_server(
            McpServerConfig(
                name="bad",
                transport="stdio",
                command="npx",
                url="https://example.com/mcp",
            )
        )


def test_update_keeps_masked_secret(store: McpStore) -> None:
    store.create_server(
        McpServerConfig(
            name="context7",
            transport="http",
            url="https://mcp.context7.com/mcp",
            headers={"Authorization": "Bearer ctx7sk-secret"},
        )
    )
    masked = store.masked_server("context7")["headers"]["Authorization"]
    store.update_server(
        "context7",
        {"headers": {"Authorization": masked}, "require_approval": True},
    )
    assert store.get_server("context7").headers["Authorization"] == "Bearer ctx7sk-secret"
    assert store.get_server("context7").require_approval is True


def test_corrupt_file_is_not_overwritten(store: McpStore) -> None:
    store.config_file.write_text("{not-json", encoding="utf-8")
    with pytest.raises(McpStoreCorruptError):
        store.list_servers()
    with pytest.raises(McpStoreCorruptError):
        store.create_server(
            McpServerConfig(name="context7", transport="http", url="https://mcp.context7.com/mcp")
        )
    assert store.config_file.read_text(encoding="utf-8") == "{not-json"


def test_parse_cursor_mcp_servers_block(store: McpStore) -> None:
    parsed = store.parse_pasted(
        json.dumps(
            {
                "mcpServers": {
                    "context7": {
                        "url": "https://mcp.context7.com/mcp",
                        "headers": {"Authorization": "Bearer abc"},
                    }
                }
            }
        )
    )
    assert len(parsed) == 1
    assert parsed[0].name == "context7"
    assert parsed[0].transport == "http"


def _stdio(name: str = "local-demo", **overrides: object) -> McpServerConfig:
    fields: dict = {"transport": "stdio", "command": "npx", **overrides}
    return McpServerConfig(name=name, **fields)


@pytest.mark.parametrize(
    "config",
    [
        _stdio(name="../etc"),
        _stdio(name=None),
        _stdio(transport="sse"),
        _stdio(transport=[]),
        _stdio(command="  "),
        _stdio(command=1),
        _stdio(args="-y"),
        _stdio(args=[1]),
        _stdio(enabled="yes"),
        _stdio(env={"PORT": 1}),
        _stdio(env=None),
        McpServerConfig(name="web", transport="http", url="ftp://example.com"),
        McpServerConfig(name="web", transport="http", url="https://a.test", command="npx"),
    ],
)
def test_invalid_config_is_rejected_without_writing(
    store: McpStore, config: McpServerConfig
) -> None:
    with pytest.raises(McpStoreError):
        store.create_server(config)
    assert not store.config_file.exists()


@pytest.mark.parametrize(
    "second",
    [_stdio(name="Bad Name"), _stdio(name="fresh"), _stdio(name="existing")],
    ids=["invalid", "duplicate-in-batch", "duplicate-on-disk"],
)
def test_batch_create_is_all_or_nothing(store: McpStore, second: McpServerConfig) -> None:
    store.create_server(_stdio(name="existing"))
    before = store.config_file.read_bytes()
    with pytest.raises(McpStoreError):
        store.create_servers([_stdio(name="fresh"), second])
    assert store.config_file.read_bytes() == before


def test_config_file_is_private_and_leaves_no_temp_file(store: McpStore) -> None:
    store.create_server(_stdio())
    assert_private_file(store.config_file)
    assert list(store.config_file.parent.iterdir()) == [store.config_file]


def test_update_secret_blank_keeps_new_replaces_missing_removes(store: McpStore) -> None:
    store.create_server(_stdio(env={"KEEP": "old-keep", "CHANGE": "old-change", "DROP": "old-drop"}))
    store.update_server("local-demo", {"env": {"KEEP": "", "CHANGE": "new", "ADD": "added"}})
    assert store.get_server("local-demo").env == {
        "KEEP": "old-keep",
        "CHANGE": "new",
        "ADD": "added",
    }


@pytest.mark.parametrize(
    ("patch", "message"),
    [
        ({"name": "other"}, "renaming an mcp server is not allowed"),
        ({"unknown": 1}, "unknown"),
        ({"env": ["TOKEN"]}, "string maps"),
        ({"url": "https://example.com"}, "stdio"),
    ],
)
def test_rejected_update_keeps_file(store: McpStore, patch: dict, message: str) -> None:
    store.create_server(_stdio())
    before = store.config_file.read_bytes()
    with pytest.raises(McpStoreError, match=message):
        store.update_server("local-demo", patch)
    assert store.config_file.read_bytes() == before


def test_toggle_and_delete(store: McpStore) -> None:
    store.create_server(_stdio())
    assert store.set_enabled("local-demo", False).enabled is False
    assert store.set_require_approval("local-demo", True).require_approval is True
    saved = store.get_server("local-demo")
    assert (saved.enabled, saved.require_approval) == (False, True)
    store.delete_server("local-demo")
    assert store.list_servers() == []


def test_unknown_server_raises_file_not_found(store: McpStore) -> None:
    for call in (
        lambda: store.get_server("nope"),
        lambda: store.masked_server("nope"),
        lambda: store.update_server("nope", {}),
        lambda: store.set_enabled("nope", True),
        lambda: store.delete_server("nope"),
    ):
        with pytest.raises(FileNotFoundError):
            call()


@pytest.mark.parametrize(
    "raw",
    [
        b"\xff\xfe not utf-8",
        b"[]",
        b'{"servers": []}',
        b'{"servers": {"demo": "text"}}',
        b'{"servers": {"demo": {"transport": "stdio"}}}',
    ],
)
def test_invalid_file_contents_are_reported_and_kept(store: McpStore, raw: bytes) -> None:
    store.config_file.write_bytes(raw)
    with pytest.raises(McpStoreCorruptError):
        store.list_servers()
    with pytest.raises(McpStoreCorruptError):
        store.create_server(_stdio())
    assert store.config_file.read_bytes() == raw


def test_parse_single_object_without_name(store: McpStore) -> None:
    parsed = store.parse_pasted('{"command": "npx", "args": ["-y", "demo"]}')
    assert parsed == [McpServerConfig(name="", transport="stdio", command="npx", args=["-y", "demo"])]
    assert not store.config_file.exists()


@pytest.mark.parametrize(
    "text",
    [
        "{not-json",
        "[]",
        "{}",
        '{"command": "npx", "url": "https://example.com"}',
        '{"command": "npx", "args": "-y"}',
        '{"mcpServers": {}}',
        '{"mcpServers": []}',
        '{"mcpServers": {"demo": "npx"}}',
        '{"mcpServers": {"Bad Name": {"command": "npx"}}}',
    ],
)
def test_parse_rejects_invalid_text(store: McpStore, text: str) -> None:
    with pytest.raises(McpStoreError):
        store.parse_pasted(text)


def test_get_mcp_store_returns_singleton(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(mcp_store, "_STORE", None)
    assert mcp_store.get_mcp_store() is mcp_store.get_mcp_store()


def test_failed_file_permission_protection_never_publishes_secrets(store: McpStore, monkeypatch: pytest.MonkeyPatch) -> None:
    store.create_server(_stdio())
    old = store.config_file.read_bytes()
    def reject(path: Path) -> None:
        assert path.stat().st_size == 0  # no secret was written before protection
        raise OSError("test denial")
    monkeypatch.setattr(mcp_store, "restrict_private_file", reject)
    with pytest.raises(OSError, match="test denial"):
        store.update_server("local-demo", {"env": {"SECRET": "mock-sensitive"}})
    assert store.config_file.read_bytes() == old
    assert list(store.config_file.parent.iterdir()) == [store.config_file]
