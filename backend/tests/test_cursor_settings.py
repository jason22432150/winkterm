import pytest
from fastapi import HTTPException

from backend.agent.cursor_provider import CursorProviderError
from backend.api.routes import (
    ModelsRequest,
    SettingsModel,
    StreamTestRequest,
    fetch_models,
    get_settings,
    save_settings,
    stream_test,
)
from backend.config import UserConfig


def _memory_config(monkeypatch, config: dict) -> dict:
    stored = dict(config)

    def load():
        return dict(stored)

    def save(value):
        stored.clear()
        stored.update(value)

    monkeypatch.setattr(UserConfig, "load", staticmethod(load))
    monkeypatch.setattr(UserConfig, "save", staticmethod(save))
    monkeypatch.setattr(UserConfig, "merge_save", staticmethod(lambda value: stored.update(value)))
    monkeypatch.setattr(UserConfig, "get_masked", staticmethod(lambda: UserConfig.get_masked.__func__(UserConfig)))
    return stored


def test_get_masked_hides_cursor_api_key(monkeypatch):
    monkeypatch.setattr(
        UserConfig,
        "load",
        staticmethod(lambda: {"api_key": "", "cursor_api_key": "crsr_saved_key_value"}),
    )
    masked = UserConfig.get_masked()
    assert masked["cursor_api_key"] != "crsr_saved_key_value"
    assert "****" in masked["cursor_api_key"]


@pytest.mark.asyncio
async def test_save_settings_retains_masked_or_blank_cursor_api_key(monkeypatch):
    stored = _memory_config(monkeypatch, {
        "api_format": "cursor",
        "cursor_api_key": "crsr_saved_key_value",
        "selected_model": "composer-2.5",
    })
    await save_settings(SettingsModel(api_format="cursor", cursor_api_key="crsr_sav****alue"))
    assert stored["cursor_api_key"] == "crsr_saved_key_value"
    await save_settings(SettingsModel(api_format="cursor", cursor_api_key=""))
    assert stored["cursor_api_key"] == "crsr_saved_key_value"


@pytest.mark.asyncio
async def test_save_settings_updates_new_cursor_api_key(monkeypatch):
    stored = _memory_config(monkeypatch, {"cursor_api_key": "crsr_old_key_value_xx"})
    await save_settings(SettingsModel(cursor_api_key="crsr_new_key_value_yy"))
    assert stored["cursor_api_key"] == "crsr_new_key_value_yy"


@pytest.mark.asyncio
async def test_get_settings_returns_masked_cursor_key(monkeypatch):
    monkeypatch.setattr(UserConfig, "repair_codex_models_if_needed", staticmethod(lambda: False))
    monkeypatch.setattr(
        UserConfig,
        "get_masked",
        staticmethod(lambda: {"api_format": "cursor", "cursor_api_key": "crsr_sav****alue"}),
    )
    data = await get_settings()
    assert data["cursor_api_key"] == "crsr_sav****alue"


@pytest.mark.asyncio
async def test_fetch_cursor_models_uses_cli_catalog(monkeypatch):
    async def fake_discover():
        return {"models": [{"id": "composer-2.5", "name": "Composer 2.5", "provider": "cursor"}], "source": "cli"}

    monkeypatch.setattr("backend.api.routes.discover_cursor_models", fake_discover)
    result = await fetch_models(ModelsRequest(base_url="", api_key="", api_format="cursor"))
    assert result["source"] == "cli"
    assert result["models"][0]["id"] == "composer-2.5"


@pytest.mark.asyncio
async def test_stream_test_rejects_cursor_without_model(monkeypatch):
    monkeypatch.setattr(
        UserConfig,
        "load",
        staticmethod(lambda: {"api_format": "cursor", "selected_model": "", "cursor_api_key": "crsr_saved_key_value"}),
    )
    with pytest.raises(HTTPException) as exc:
        await stream_test(StreamTestRequest(base_url="", api_key="", api_format="cursor", model=""))
    assert exc.value.status_code == 400


@pytest.mark.asyncio
async def test_cursor_status_reports_cli_login(monkeypatch):
    monkeypatch.setattr(
        "backend.api.routes.cursor_status",
        lambda: {
            "installed": True,
            "logged_in": True,
            "cli_version": "2026.12.15",
            "message": "Logged in with Cursor CLI",
            "login": {"active": False, "auth_url": "", "state": "idle", "message": ""},
        },
    )
    monkeypatch.setattr(
        "backend.api.routes.cursor_login_snapshot",
        lambda: {"active": False, "auth_url": "", "state": "idle", "message": ""},
    )
    from backend.api.routes import get_cursor_status
    data = await get_cursor_status()
    assert data["logged_in"] is True
    assert "has_api_key" not in data


@pytest.mark.asyncio
async def test_cursor_status_merges_live_login_snapshot(monkeypatch):
    monkeypatch.setattr(
        "backend.api.routes.cursor_status",
        lambda: {
            "installed": True,
            "logged_in": False,
            "cli_version": "2026.12.15",
            "message": "Cursor CLI is not logged in",
            "login": {"active": False, "auth_url": "", "state": "idle", "message": ""},
        },
    )
    monkeypatch.setattr(
        "backend.api.routes.cursor_login_snapshot",
        lambda: {
            "active": True,
            "auth_url": "https://cursor.com/loginDeepControl?challenge=abc",
            "state": "pending",
            "message": "",
        },
    )
    from backend.api.routes import get_cursor_status
    data = await get_cursor_status()
    assert data["login"]["state"] == "pending"
    assert data["login"]["active"] is True
    assert data["login"]["auth_url"].startswith("https://cursor.com/loginDeepControl")


@pytest.mark.asyncio
async def test_fetch_cursor_models_does_not_save_api_key(monkeypatch):
    stored = _memory_config(monkeypatch, {"cursor_api_key": "old"})

    async def fake_discover():
        return {"models": [{"id": "composer-2.5", "name": "Composer 2.5", "provider": "cursor"}], "source": "cli"}

    monkeypatch.setattr("backend.api.routes.discover_cursor_models", fake_discover)
    await fetch_models(ModelsRequest(base_url="", api_key="", api_format="cursor", cursor_api_key="crsr_should_ignore"))
    assert stored.get("cursor_api_key") == "old"


@pytest.mark.asyncio
async def test_cursor_login_does_not_start_second_process(monkeypatch):
    starts = {"n": 0}

    monkeypatch.setattr("backend.api.routes.find_cursor_cli", lambda: "/tmp/agent")
    monkeypatch.setattr(
        "backend.api.routes.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    snapshot = {"active": False, "auth_url": "", "state": "idle", "message": ""}

    def fake_snapshot():
        return dict(snapshot)

    def fake_start_once(binary):
        starts["n"] += 1
        snapshot.update({
            "active": True,
            "auth_url": "https://cursor.com/loginDeepControl?challenge=abc",
            "state": "pending",
        })
        return {"auth_url": snapshot["auth_url"], "already_logged_in": False, "state": "pending"}

    monkeypatch.setattr("backend.api.routes.start_cursor_login", fake_start_once)
    monkeypatch.setattr("backend.api.routes.cursor_login_snapshot", fake_snapshot)
    from backend.api.routes import post_cursor_login
    first = await post_cursor_login()
    second = await post_cursor_login()
    assert first["auth_url"].startswith("https://cursor.com/loginDeepControl")
    assert second["auth_url"] == first["auth_url"]
    assert starts["n"] == 1


@pytest.mark.asyncio
async def test_stream_test_cursor_error_without_login(monkeypatch):
    monkeypatch.setattr(
        UserConfig,
        "load",
        staticmethod(lambda: {"api_format": "cursor", "selected_model": "composer-2.5"}),
    )

    async def boom(prompt, model=None):
        raise CursorProviderError("Cursor CLI is not logged in. Log in from AI connection settings.")

    monkeypatch.setattr("backend.api.routes.run_cursor_prompt", boom)
    result = await stream_test(StreamTestRequest(base_url="", api_key="", api_format="cursor", model="composer-2.5"))
    chunks = []
    iterator = result.body_iterator
    try:
        async for chunk in iterator:
            chunks.append(chunk if isinstance(chunk, bytes) else str(chunk).encode())
    finally:
        aclose = getattr(iterator, "aclose", None)
        if aclose:
            await aclose()
    assert b"not logged in" in b"".join(chunks)


@pytest.mark.asyncio
async def test_stream_test_cursor_does_not_save_api_key(monkeypatch):
    stored = _memory_config(monkeypatch, {
        "api_format": "cursor",
        "selected_model": "composer-2.5",
        "cursor_api_key": "old",
    })

    async def fake_prompt(prompt, model=None):
        return "OK"

    monkeypatch.setattr("backend.api.routes.run_cursor_prompt", fake_prompt)
    result = await stream_test(StreamTestRequest(
        base_url="",
        api_key="",
        api_format="cursor",
        model="composer-2.5",
        cursor_api_key="crsr_should_ignore",
    ))
    chunks = []
    iterator = result.body_iterator
    try:
        async for chunk in iterator:
            chunks.append(chunk if isinstance(chunk, bytes) else str(chunk).encode())
    finally:
        aclose = getattr(iterator, "aclose", None)
        if aclose:
            await aclose()
    assert b"OK" in b"".join(chunks)
    assert stored.get("cursor_api_key") == "old"


@pytest.mark.asyncio
async def test_cursor_logout_clears_cli_login(monkeypatch):
    logged_in = {"value": True}

    def fake_status():
        return {
            "installed": True,
            "logged_in": logged_in["value"],
            "cli_version": "2026.12.15",
            "message": "Logged in with Cursor CLI" if logged_in["value"] else "Cursor CLI is not logged in",
            "login": {"active": False, "auth_url": "", "state": "idle", "message": ""},
        }

    def fake_logout(binary):
        logged_in["value"] = False

    monkeypatch.setattr("backend.api.routes.cursor_status", fake_status)
    monkeypatch.setattr("backend.api.routes.find_cursor_cli", lambda: "/tmp/agent")
    monkeypatch.setattr("backend.api.routes.cursor_cli_logout", fake_logout)
    monkeypatch.setattr("backend.api.routes.cancel_cursor_login", lambda: None)
    monkeypatch.setattr(
        "backend.api.routes.cursor_login_snapshot",
        lambda: {"active": False, "auth_url": "", "state": "idle", "message": ""},
    )
    from backend.api.routes import post_cursor_logout
    data = await post_cursor_logout()
    assert data["logged_in"] is False


@pytest.mark.asyncio
async def test_delete_cursor_api_key_runs_cli_logout(monkeypatch):
    logged_in = {"value": True}
    cancelled = {"value": False}

    def fake_status():
        return {
            "installed": True,
            "logged_in": logged_in["value"],
            "cli_version": "2026.12.15",
            "message": "Logged in with Cursor CLI" if logged_in["value"] else "Cursor CLI is not logged in",
            "login": {"active": False, "auth_url": "", "state": "idle", "message": ""},
        }

    def fake_logout(binary):
        logged_in["value"] = False

    def fake_cancel():
        cancelled["value"] = True

    monkeypatch.setattr("backend.api.routes.cursor_status", fake_status)
    monkeypatch.setattr("backend.api.routes.find_cursor_cli", lambda: "/tmp/agent")
    monkeypatch.setattr("backend.api.routes.cursor_cli_logout", fake_logout)
    monkeypatch.setattr("backend.api.routes.cancel_cursor_login", fake_cancel)
    monkeypatch.setattr(
        "backend.api.routes.cursor_login_snapshot",
        lambda: {"active": False, "auth_url": "", "state": "idle", "message": ""},
    )
    from backend.api.routes import post_cursor_logout
    data = await post_cursor_logout()
    assert cancelled["value"] is True
    assert data["logged_in"] is False


@pytest.mark.asyncio
async def test_cursor_status_login_logout_run_blocking_cli_off_event_loop(monkeypatch):
    called = []

    async def fake_to_thread(fn, /, *args, **kwargs):
        called.append(getattr(fn, "__name__", repr(fn)))
        return fn(*args, **kwargs)

    monkeypatch.setattr("backend.api.routes.asyncio.to_thread", fake_to_thread)
    monkeypatch.setattr(
        "backend.api.routes.cursor_status",
        lambda: {
            "installed": True,
            "logged_in": False,
            "cli_version": "2026.12.15",
            "message": "Cursor CLI is not logged in",
            "login": {"active": False, "auth_url": "", "state": "idle", "message": ""},
        },
    )
    monkeypatch.setattr(
        "backend.api.routes.cursor_login_snapshot",
        lambda: {"active": False, "auth_url": "", "state": "idle", "message": ""},
    )
    monkeypatch.setattr("backend.api.routes.find_cursor_cli", lambda: "/tmp/agent")
    monkeypatch.setattr(
        "backend.api.routes.start_cursor_login",
        lambda binary: {"auth_url": "", "already_logged_in": True, "state": "done"},
    )
    monkeypatch.setattr("backend.api.routes.cursor_cli_logout", lambda binary: None)
    monkeypatch.setattr("backend.api.routes.cancel_cursor_login", lambda: None)

    from backend.api.routes import get_cursor_status, post_cursor_login, post_cursor_logout

    await get_cursor_status()
    await post_cursor_login()
    await post_cursor_logout()
    assert "cursor_status" in called or "<lambda>" in called
    assert called, "blocking Cursor CLI helpers should run via asyncio.to_thread"
