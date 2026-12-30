import asyncio
import json

import pytest

from backend.agent.cursor_provider import (
    CursorProviderError,
    cursor_status,
    discover_cursor_models,
    ensure_cursor_workspace_policy,
    ensure_cursor_workspace_user_mcp_disabled,
    map_acp_model_value,
    require_cursor_login,
    require_cursor_model,
    stream_cursor_turn,
)
from backend.config import UserConfig


def test_cursor_status_uses_cli_login(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: "/tmp/cursor-agent")
    monkeypatch.setattr("backend.agent.cursor_provider.cursor_cli_version", lambda binary: "2026.12.15")
    monkeypatch.setattr(
        "backend.agent.cursor_provider.cursor_cli_status",
        lambda binary: {"logged_in": True, "message": "Logged in with Cursor CLI"},
    )
    monkeypatch.setattr(UserConfig, "load", lambda: {"cursor_api_key": "crsr_saved_key_value"})
    status = cursor_status()
    assert status["installed"] is True
    assert status["logged_in"] is True
    assert "has_api_key" not in status
    assert "crsr_saved_key_value" not in str(status)


def test_require_cursor_login_raises_when_logged_out(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: "/tmp/cursor-agent")
    monkeypatch.setattr(
        "backend.agent.cursor_provider.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    with pytest.raises(CursorProviderError, match="login"):
        require_cursor_login()


def test_require_cursor_login_ignores_saved_api_key(monkeypatch):
    monkeypatch.setattr(UserConfig, "load", lambda: {"cursor_api_key": "crsr_saved_key_value"})
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: "/tmp/cursor-agent")
    monkeypatch.setattr(
        "backend.agent.cursor_provider.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    with pytest.raises(CursorProviderError, match="login"):
        require_cursor_login()


def test_require_cursor_model_raises_when_missing(monkeypatch):
    monkeypatch.setattr(UserConfig, "load", lambda: {"selected_model": ""})
    with pytest.raises(CursorProviderError, match="model"):
        require_cursor_model("")


@pytest.mark.asyncio
async def test_discover_cursor_models_prefers_cli_catalog(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: "/tmp/agent")
    monkeypatch.setattr(
        "backend.agent.cursor_provider.cursor_cli_status",
        lambda binary: {"logged_in": True, "message": "Logged in with Cursor CLI"},
    )
    monkeypatch.setattr(
        "backend.agent.cursor_provider.list_cursor_cli_models",
        lambda binary: [{"id": "auto", "name": "Auto", "provider": "cursor"}],
    )
    result = await discover_cursor_models()
    assert result["source"] == "cli"
    assert result["models"][0]["id"] == "auto"


@pytest.mark.asyncio
async def test_discover_cursor_models_errors_without_cli(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: None)
    result = await discover_cursor_models()
    assert result["models"] == []
    assert result["source"] == "unavailable"


@pytest.mark.asyncio
async def test_discover_cursor_models_errors_when_logged_out(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: "/tmp/agent")
    monkeypatch.setattr(
        "backend.agent.cursor_provider.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    result = await discover_cursor_models()
    assert result["models"] == []
    assert "login" in result["error"].lower()


@pytest.mark.asyncio
async def test_discover_cursor_models_runs_cli_status_off_event_loop(monkeypatch):
    called = []

    async def fake_to_thread(fn, /, *args, **kwargs):
        called.append(fn)
        return fn(*args, **kwargs)

    def fake_find():
        return "/tmp/agent"

    def fake_status(binary):
        return {"logged_in": True, "message": "Logged in with Cursor CLI"}

    def fake_models(binary):
        return [{"id": "auto", "name": "Auto", "provider": "cursor"}]

    monkeypatch.setattr("backend.agent.cursor_provider.asyncio.to_thread", fake_to_thread)
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", fake_find)
    monkeypatch.setattr("backend.agent.cursor_provider.cursor_cli_status", fake_status)
    monkeypatch.setattr("backend.agent.cursor_provider.list_cursor_cli_models", fake_models)
    result = await discover_cursor_models()
    assert result["source"] == "cli"
    assert fake_find in called
    assert fake_status in called


def test_map_acp_model_value_matches_bracket_variant():
    options = [
        {"value": "default[]", "name": "Auto"},
        {"value": "composer-2.5[fast=true]", "name": "composer-2.5"},
    ]
    assert map_acp_model_value("composer-2.5", options) == "composer-2.5[fast=true]"
    assert map_acp_model_value("auto", options) == "default[]"


def test_ensure_cursor_workspace_policy_writes_deny_rules(tmp_path):
    workspace = tmp_path / "cursor-workspace"
    ensure_cursor_workspace_policy(str(workspace))
    data = json.loads((workspace / ".cursor" / "cli.json").read_text(encoding="utf-8"))
    assert data["permissions"]["allow"] == ["Mcp(winkterm:*)"]
    assert "Write(**)" in data["permissions"]["deny"]
    assert "Shell(*)" in data["permissions"]["deny"]
    assert "Read(**)" in data["permissions"]["deny"]
    assert "WebFetch(*)" in data["permissions"]["deny"]
    assert "WebSearch(*)" in data["permissions"]["deny"]
    assert "Mcp(*)" in data["permissions"]["deny"]


def test_ensure_cursor_workspace_user_mcp_disabled_is_project_scoped(tmp_path, monkeypatch):
    home = tmp_path / "home"
    workspace = home / ".winkterm" / "cursor-workspace"
    cursor_dir = home / ".cursor"
    cursor_dir.mkdir(parents=True)
    (cursor_dir / "mcp.json").write_text(
        json.dumps({"mcpServers": {"console-ninja": {}, "knowledge-base": {}}}),
        encoding="utf-8",
    )
    monkeypatch.setattr("backend.agent.cursor_provider.Path.home", lambda: home)
    path = ensure_cursor_workspace_user_mcp_disabled(str(workspace))
    disabled = json.loads(open(path, encoding="utf-8").read())
    assert disabled == ["console-ninja", "knowledge-base"]
    assert (cursor_dir / "mcp.json").read_text(encoding="utf-8")
    other = home / ".cursor" / "projects" / "Users-other"
    assert not (other / "mcp-disabled.json").exists()


def test_builder_and_cursor_provider_import_together():
    from backend.agent.core.builder import AgentBuilder
    from backend.agent.cursor_provider import stream_cursor_turn

    assert AgentBuilder is not None
    assert stream_cursor_turn is not None


@pytest.mark.asyncio
async def test_stream_cursor_turn_uses_acp_without_api_key(monkeypatch):
    monkeypatch.setattr(UserConfig, "load", lambda: {
        "selected_model": "composer-2.5",
        "cursor_api_key": "crsr_saved_key_value",
    })
    monkeypatch.setattr("backend.agent.cursor_provider.require_cursor_login", lambda: "/tmp/agent")
    monkeypatch.setattr("backend.agent.cursor_provider._workspace_dir", lambda: "/tmp/ws")
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_policy", lambda workspace: workspace)
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_user_mcp_disabled", lambda workspace: workspace)

    class FakeClient:
        def __init__(self):
            self.closed = False
            self.cancelled = []

        async def start(self, binary, cwd):
            assert binary == "/tmp/agent"
            assert cwd == "/tmp/ws"

        async def initialize(self):
            return {}

        async def authenticate(self):
            return None

        async def new_session(self, mcp_servers):
            assert mcp_servers == []
            return {
                "sessionId": "s1",
                "configOptions": [{"id": "model", "options": [{"value": "composer-2.5[fast=true]"}]}],
            }

        async def set_mode(self, session_id, mode):
            assert mode == "agent"

        async def set_model(self, session_id, model_value):
            assert model_value == "composer-2.5[fast=true]"

        async def prompt(self, session_id, text):
            yield {"type": "token", "content": "OK"}

        async def cancel(self, session_id):
            self.cancelled.append(session_id)

        async def close(self):
            self.closed = True

    fake = FakeClient()
    monkeypatch.setattr("backend.agent.cursor_acp.CursorAcpClient", lambda: fake)

    from backend.agent.cursor_provider import stream_cursor_turn

    events = []
    async for event in stream_cursor_turn(
        instructions="Reply",
        messages=[],
        model="composer-2.5",
        tools=[],
    ):
        events.append(event)
    assert events == [{"type": "token", "content": "OK"}]
    assert fake.closed is True


@pytest.mark.asyncio
async def test_stream_cursor_turn_cancel_closes_acp(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.require_cursor_login", lambda: "/tmp/agent")
    monkeypatch.setattr("backend.agent.cursor_provider.require_cursor_model", lambda model=None: "composer-2.5")
    monkeypatch.setattr("backend.agent.cursor_provider._workspace_dir", lambda: "/tmp/ws")
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_policy", lambda workspace: workspace)
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_user_mcp_disabled", lambda workspace: workspace)

    class FakeClient:
        def __init__(self):
            self.closed = False
            self.cancelled = False

        async def start(self, binary, cwd):
            return None

        async def initialize(self):
            return {}

        async def authenticate(self):
            return None

        async def new_session(self, mcp_servers):
            return {
                "sessionId": "s1",
                "configOptions": [{"id": "model", "options": [{"value": "composer-2.5[fast=true]"}]}],
            }

        async def set_mode(self, session_id, mode):
            return None

        async def set_model(self, session_id, model_value):
            return None

        async def prompt(self, session_id, text):
            yield {"type": "token", "content": "partial"}
            yield {"type": "token", "content": "more"}

        async def cancel(self, session_id):
            self.cancelled = True

        async def close(self):
            self.closed = True

    fake = FakeClient()
    monkeypatch.setattr("backend.agent.cursor_acp.CursorAcpClient", lambda: fake)
    from backend.agent.cursor_provider import stream_cursor_turn

    events = []
    async for event in stream_cursor_turn(
        instructions="",
        messages=[],
        model="composer-2.5",
        tools=[],
        stop_check=lambda: True,
    ):
        events.append(event)
    assert fake.cancelled is True
    assert fake.closed is True


def _patch_stream_cursor_turn(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.require_cursor_login", lambda: "/tmp/agent")
    monkeypatch.setattr("backend.agent.cursor_provider.require_cursor_model", lambda model=None: "composer-2.5")
    monkeypatch.setattr("backend.agent.cursor_provider._workspace_dir", lambda: "/tmp/ws")
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_policy", lambda workspace: workspace)
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_user_mcp_disabled", lambda workspace: workspace)


class _FakeAcpClient:
    def __init__(self):
        self.closed = False
        self.cancelled = False
        self.prompt_started = asyncio.Event()
        self._hang = asyncio.Event()

    async def start(self, binary, cwd):
        return None

    async def initialize(self):
        return {}

    async def authenticate(self):
        return None

    async def new_session(self, mcp_servers):
        return {
            "sessionId": "s1",
            "configOptions": [{"id": "model", "options": [{"value": "composer-2.5[fast=true]"}]}],
        }

    async def set_mode(self, session_id, mode):
        return None

    async def set_model(self, session_id, model_value):
        return None

    async def prompt(self, session_id, text):
        self.prompt_started.set()
        await self._hang.wait()
        if False:
            yield {}

    async def cancel(self, session_id):
        self.cancelled = True
        self._hang.set()

    async def close(self):
        self.closed = True
        self._hang.set()


@pytest.mark.asyncio
async def test_stream_cursor_turn_emits_one_tool_pair_from_mcp(monkeypatch):
    _patch_stream_cursor_turn(monkeypatch)

    class FakeHandle:
        def __init__(self):
            self.url = "http://127.0.0.1:9/mcp"
            self.halt_event = asyncio.Event()
            self.closed = False

        async def close(self):
            self.closed = True

    async def fake_start(tools, *, ask_mode=False, approval_emit=None, on_event=None):
        if on_event:
            await on_event({"type": "tool_start", "tool": "get_terminal_context", "args": {}})
            await on_event({"type": "tool_end", "tool": "get_terminal_context", "result": "screen"})
        return FakeHandle()

    class FakeClient(_FakeAcpClient):
        async def prompt(self, session_id, text):
            yield {"type": "tool_start", "tool": "MCP: tool", "args": {}}
            yield {"type": "tool_end", "tool": "MCP: tool", "result": "screen"}
            yield {"type": "token", "content": "OK"}

        async def cancel(self, session_id):
            self.cancelled = True

    fake = FakeClient()
    monkeypatch.setattr("backend.agent.cursor_acp.CursorAcpClient", lambda: fake)
    monkeypatch.setattr("backend.agent.cursor_mcp.start_cursor_mcp", fake_start)

    class Tool:
        name = "get_terminal_context"

    from backend.agent.cursor_provider import stream_cursor_turn

    events = []
    async for event in stream_cursor_turn(
        instructions="",
        messages=[],
        model="composer-2.5",
        tools=[Tool()],
    ):
        events.append(event)

    tool_events = [event for event in events if event.get("type") in {"tool_start", "tool_end"}]
    assert tool_events == [
        {"type": "tool_start", "tool": "get_terminal_context", "args": {}},
        {"type": "tool_end", "tool": "get_terminal_context", "result": "screen"},
    ]
    assert {"type": "token", "content": "OK"} in events
    assert fake.closed is True


@pytest.mark.asyncio
async def test_stream_cursor_turn_stop_cancels_without_prompt_event(monkeypatch):
    _patch_stream_cursor_turn(monkeypatch)
    fake = _FakeAcpClient()
    monkeypatch.setattr("backend.agent.cursor_acp.CursorAcpClient", lambda: fake)
    stop = {"requested": False}

    from backend.agent.cursor_provider import stream_cursor_turn

    async def consume():
        events = []
        async for event in stream_cursor_turn(
            instructions="",
            messages=[],
            model="composer-2.5",
            tools=[],
            stop_check=lambda: stop["requested"],
        ):
            events.append(event)
        return events

    task = asyncio.create_task(consume())
    await asyncio.wait_for(fake.prompt_started.wait(), timeout=1)
    stop["requested"] = True
    await asyncio.wait_for(task, timeout=1)
    assert fake.cancelled is True
    assert fake.closed is True


@pytest.mark.asyncio
async def test_stream_cursor_turn_halt_cancels_without_prompt_event(monkeypatch):
    _patch_stream_cursor_turn(monkeypatch)
    fake = _FakeAcpClient()
    monkeypatch.setattr("backend.agent.cursor_acp.CursorAcpClient", lambda: fake)
    handle_box = {}

    class FakeHandle:
        def __init__(self):
            self.url = "http://127.0.0.1:9/mcp"
            self.halt_event = asyncio.Event()

        async def close(self):
            return None

    async def fake_start(tools, *, ask_mode=False, approval_emit=None, on_event=None):
        handle = FakeHandle()
        handle_box["handle"] = handle
        return handle

    monkeypatch.setattr("backend.agent.cursor_mcp.start_cursor_mcp", fake_start)

    class Tool:
        name = "terminal_input"

    from backend.agent.cursor_provider import stream_cursor_turn

    async def consume():
        async for _event in stream_cursor_turn(
            instructions="",
            messages=[],
            model="composer-2.5",
            tools=[Tool()],
        ):
            pass

    task = asyncio.create_task(consume())
    await asyncio.wait_for(fake.prompt_started.wait(), timeout=1)
    handle_box["handle"].halt_event.set()
    await asyncio.wait_for(task, timeout=1)
    assert fake.cancelled is True
    assert fake.closed is True


@pytest.mark.asyncio
async def test_stream_cursor_turn_consumer_abort_closes_acp_and_mcp(monkeypatch):
    _patch_stream_cursor_turn(monkeypatch)
    handle_box = {}

    class FakeHandle:
        def __init__(self):
            self.url = "http://127.0.0.1:9/mcp"
            self.halt_event = asyncio.Event()
            self.closed = False

        async def close(self):
            await asyncio.sleep(0)
            self.closed = True

    async def fake_start(tools, *, ask_mode=False, approval_emit=None, on_event=None):
        handle = FakeHandle()
        handle_box["handle"] = handle
        return handle

    monkeypatch.setattr("backend.agent.cursor_mcp.start_cursor_mcp", fake_start)

    class Tool:
        name = "terminal_input"

    from backend.agent.cursor_provider import stream_cursor_turn

    class HangingClient(_FakeAcpClient):
        async def prompt(self, session_id, text):
            yield {"type": "token", "content": "partial"}
            self.prompt_started.set()
            await self._hang.wait()
            if False:
                yield {}

        async def cancel(self, session_id):
            await asyncio.sleep(0)
            self.cancelled = True
            self._hang.set()

        async def close(self):
            await asyncio.sleep(0)
            self.closed = True
            self._hang.set()
            current = asyncio.current_task()
            if current is not None and current.cancelling():
                raise asyncio.CancelledError

    fake = HangingClient()
    monkeypatch.setattr("backend.agent.cursor_acp.CursorAcpClient", lambda: fake)

    stream = stream_cursor_turn(
        instructions="",
        messages=[],
        model="composer-2.5",
        tools=[Tool()],
    )
    event = await stream.__anext__()
    assert event == {"type": "token", "content": "partial"}
    await stream.aclose()
    assert fake.closed is True
    assert handle_box["handle"].closed is True


@pytest.mark.asyncio
async def test_stream_cursor_turn_runs_login_check_off_event_loop(monkeypatch):
    called = []

    async def fake_to_thread(fn, /, *args, **kwargs):
        called.append(fn)
        return fn(*args, **kwargs)

    def fake_login():
        return "/tmp/agent"

    monkeypatch.setattr("backend.agent.cursor_provider.asyncio.to_thread", fake_to_thread)
    monkeypatch.setattr("backend.agent.cursor_provider.require_cursor_login", fake_login)
    monkeypatch.setattr("backend.agent.cursor_provider.require_cursor_model", lambda model=None: "composer-2.5")
    monkeypatch.setattr("backend.agent.cursor_provider._workspace_dir", lambda: "/tmp/ws")
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_policy", lambda workspace: workspace)
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_user_mcp_disabled", lambda workspace: workspace)

    class FakeClient:
        async def start(self, binary, cwd):
            return None

        async def initialize(self):
            return {}

        async def authenticate(self):
            return None

        async def new_session(self, mcp_servers):
            return {
                "sessionId": "s1",
                "configOptions": [{
                    "id": "model",
                    "options": [{"value": "composer-2.5[fast=true]", "name": "composer-2.5"}],
                }],
            }

        async def set_mode(self, session_id, mode):
            return None

        async def set_model(self, session_id, model):
            return None

        async def prompt(self, session_id, text):
            yield {"type": "token", "content": "OK"}

        async def close(self):
            return None

        async def cancel(self, session_id):
            return None

    monkeypatch.setattr("backend.agent.cursor_acp.CursorAcpClient", FakeClient)
    events = []
    async for event in stream_cursor_turn(
        instructions="Reply",
        messages=[],
        model="composer-2.5",
        tools=[],
    ):
        events.append(event)
    assert events == [{"type": "token", "content": "OK"}]
    assert fake_login in called
