"""MCP tools reach every built-in agent, and calls that need approval never run without it."""

from __future__ import annotations

import asyncio
import copy
import json
from collections.abc import AsyncIterator, Iterator
from pathlib import Path
from types import SimpleNamespace
from typing import Any

import pytest
from langchain_core.messages import AIMessage
from pydantic import BaseModel

from backend import main
from backend.agent import graph as graph_module
from backend.agent.core import builder as builder_module
from backend.agent.factory import AgentFactory, get_agent
from backend.agent.mcp_manager import McpManager
from backend.agent.mcp_store import McpServerConfig, McpStore
from backend.agent.tools import mcp_tools
from backend.api import chat_store, ws_chat
from backend.tests.test_mcp_manager import _UnauthorizedServer

AGENTS = ("chat", "terminal", "craft")
NO_CHANNEL = "This MCP tool requires user approval, but no approval channel is available."


class FakeTool:
    """Stand-in for an MCP tool that records its calls."""

    description = "Ping"

    def __init__(self, name: str = "echo__ping", args_schema: Any = None) -> None:
        self.name = name
        self.args_schema = args_schema
        self.calls: list[dict] = []

    async def ainvoke(self, args: dict) -> str:
        self.calls.append(args)
        return "pong"


class FakeManager:
    """Require approval for the given tool names."""

    def __init__(self, *needs_approval: str) -> None:
        self.needs_approval = needs_approval

    def requires_approval(self, exposed_name: str) -> bool:
        return exposed_name in self.needs_approval


@pytest.fixture(autouse=True)
def clean_factory() -> Iterator[None]:
    """The factory is a process-wide singleton, so do not leak fake tools into other tests."""
    AgentFactory().reload()
    yield
    AgentFactory().reload()


# --- factory and terminal graph ---


def test_factory_records_mcp_tool_names(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(
        "backend.agent.factory.build_mcp_langchain_tools", lambda: [FakeTool()]
    )
    factory = AgentFactory()
    for name in AGENTS:
        factory.compile(name, lang="en")
        names = factory.compiled_tool_names(name, "en")
        assert "echo__ping" in names
        assert "read_skill" in names


def test_reload_forgets_tool_names() -> None:
    factory = AgentFactory()
    factory.compile("chat")
    factory.compile("craft")
    factory.reload("chat", lang="en")
    assert factory.compiled_tool_names("chat") == []
    assert factory.compiled_tool_names("craft") != []
    factory.reload("craft")
    assert factory.compiled_tool_names("craft") == []
    factory.compile("chat")
    factory.reload()
    assert factory.compiled_tool_names("chat") == []


def test_terminal_graph_is_rebuilt_after_reload() -> None:
    before = graph_module.get_graph()
    assert graph_module.get_graph() is before
    AgentFactory().reload()
    assert graph_module.get_graph() is not before


# --- approval in the graph's tool node ---


def _run_tool_node(
    monkeypatch: pytest.MonkeyPatch,
    tool: FakeTool,
    *,
    manager: FakeManager,
    decision: bool = False,
    has_channel: bool = True,
    ask_mode: bool = False,
) -> tuple[list[str], list[str]]:
    """Run one tool call; return the tool messages and the tools the user was asked about."""
    asked: list[str] = []

    async def fake_request(emit: Any, tool_name: str, tool_args: Any) -> bool:
        asked.append(tool_name)
        return decision

    async def emit(message: dict) -> None:
        pass

    monkeypatch.setattr(builder_module, "request_approval", fake_request)
    monkeypatch.setattr(builder_module, "get_mcp_manager", lambda: manager)
    agent = builder_module.AgentBuilder(name="test", prompt="", tools=[tool])
    call = {"name": tool.name, "args": {"text": "hi"}, "id": "call-1"}
    result = asyncio.run(
        agent._tool_node(
            {
                "messages": [AIMessage(content="", tool_calls=[call])],
                "ask_mode": ask_mode,
                "approval_emit": emit if has_channel else None,
            }
        )
    )
    return [message.content for message in result["messages"]], asked


def test_denied_mcp_tool_is_not_called(monkeypatch: pytest.MonkeyPatch) -> None:
    tool = FakeTool()
    messages, asked = _run_tool_node(monkeypatch, tool, manager=FakeManager("echo__ping"))
    assert asked == ["echo__ping"]
    assert tool.calls == []
    assert "denied" in messages[0]


def test_approved_mcp_tool_is_called(monkeypatch: pytest.MonkeyPatch) -> None:
    tool = FakeTool()
    messages, asked = _run_tool_node(
        monkeypatch, tool, manager=FakeManager("echo__ping"), decision=True
    )
    assert asked == ["echo__ping"]
    assert tool.calls == [{"text": "hi"}]
    assert messages == ["pong"]


def test_tool_without_approval_setting_runs_directly(monkeypatch: pytest.MonkeyPatch) -> None:
    tool = FakeTool()
    messages, asked = _run_tool_node(monkeypatch, tool, manager=FakeManager())
    assert asked == []
    assert messages == ["pong"]


@pytest.mark.parametrize("ask_mode", [False, True])
def test_mcp_tool_is_refused_without_approval_channel(
    monkeypatch: pytest.MonkeyPatch, ask_mode: bool
) -> None:
    tool = FakeTool()
    messages, asked = _run_tool_node(
        monkeypatch,
        tool,
        manager=FakeManager("echo__ping"),
        has_channel=False,
        ask_mode=ask_mode,
    )
    assert asked == []
    assert tool.calls == []
    assert messages == [NO_CHANNEL]


@pytest.mark.parametrize("name", ["echo__ping", "terminal_input"])
def test_ask_mode_asks_for_every_tool(monkeypatch: pytest.MonkeyPatch, name: str) -> None:
    tool = FakeTool(name)
    _, asked = _run_tool_node(monkeypatch, tool, manager=FakeManager(), ask_mode=True)
    assert asked == [name]
    assert tool.calls == []


# --- Codex tool schemas ---


@pytest.mark.parametrize("module", [builder_module, ws_chat])
def test_codex_schema_accepts_dict_without_changing_it(module: Any) -> None:
    schema = {"title": "Ping", "properties": {"text": {"type": "string", "title": "Text"}}}
    original = copy.deepcopy(schema)
    parameters = module._codex_tool_schema(FakeTool(args_schema=schema))["parameters"]
    assert parameters == {
        "type": "object",
        "properties": original["properties"],
        "required": [],
        "additionalProperties": False,
    }
    assert schema == original


@pytest.mark.parametrize("module", [builder_module, ws_chat])
def test_codex_schema_keeps_free_form_arguments(module: Any) -> None:
    schema = {"type": "object", "additionalProperties": {"type": "string"}}
    parameters = module._codex_tool_schema(FakeTool(args_schema=schema))["parameters"]
    assert parameters["additionalProperties"] == {"type": "string"}


@pytest.mark.parametrize("module", [builder_module, ws_chat])
def test_codex_schema_still_accepts_pydantic_and_missing_schemas(module: Any) -> None:
    class Args(BaseModel):
        text: str

    parameters = module._codex_tool_schema(FakeTool(args_schema=Args))["parameters"]
    assert parameters["required"] == ["text"]
    assert parameters["additionalProperties"] is False
    parameters = module._codex_tool_schema(FakeTool())["parameters"]
    assert parameters["properties"] == {}


# --- sidebar chat ---


class FakeWebSocket:
    async def send_text(self, data: str) -> None:
        pass


@pytest.fixture
def sidebar(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> ws_chat.ChatWSHandler:
    """A chat handler without disk, network or terminal access."""

    async def skip_usage(self: ws_chat.ChatWSHandler, conv_id: str) -> None:
        pass

    monkeypatch.setattr(chat_store, "_STORE_PATH", tmp_path / "chat_history.json")
    monkeypatch.setattr(chat_store, "_conversations", {})
    monkeypatch.setattr(chat_store, "_loaded", True)
    monkeypatch.setattr(chat_store, "_dirty", False)
    monkeypatch.setattr(ws_chat, "get_terminal_context_raw", lambda _lines: "")
    monkeypatch.setattr(ws_chat, "count_tokens", lambda _text: 0)
    monkeypatch.setattr(ws_chat, "count_history_tokens", lambda _history: 0)
    monkeypatch.setattr(ws_chat.ChatWSHandler, "_send_usage", skip_usage)
    handler = ws_chat.ChatWSHandler(FakeWebSocket())  # type: ignore[arg-type]
    handler.agents = {"chat": object(), "craft": object()}  # type: ignore[dict-item]
    return handler


@pytest.mark.parametrize(
    ("mode", "needs_approval", "decision", "asked", "called"),
    [
        ("chat", True, False, True, False),
        ("craft", True, True, True, True),
        ("craft", False, False, False, True),
        ("ask", False, False, True, False),
    ],
)
def test_codex_sidebar_offers_and_approves_mcp_tools(
    sidebar: ws_chat.ChatWSHandler,
    monkeypatch: pytest.MonkeyPatch,
    mode: str,
    needs_approval: bool,
    decision: bool,
    asked: bool,
    called: bool,
) -> None:
    tool = FakeTool(args_schema={"type": "object", "properties": {"text": {"type": "string"}}})
    offered: list[list[str]] = []
    requests: list[str] = []

    async def fake_stream(
        *, input_items: list[dict], tools: list[dict], **_: Any
    ) -> AsyncIterator[dict]:
        offered.append([item["name"] for item in tools])
        if input_items[-1].get("type") == "function_call_output":
            yield {"type": "response.output_text.delta", "delta": "ok"}
            return
        yield {
            "type": "response.output_item.done",
            "item": {
                "type": "function_call",
                "call_id": "call-1",
                "name": "echo__ping",
                "arguments": json.dumps({"text": "hi"}),
            },
        }

    async def fake_request(emit: Any, tool_name: str, tool_args: Any) -> bool:
        requests.append(tool_name)
        return decision

    manager = FakeManager(*(["echo__ping"] if needs_approval else []))
    monkeypatch.setattr(ws_chat.UserConfig, "load", lambda: {"api_format": "codex"})
    monkeypatch.setattr(ws_chat, "normalize_codex_model", lambda _model: "test-model")
    monkeypatch.setattr(ws_chat, "stream_codex_response", fake_stream)
    monkeypatch.setattr(ws_chat, "build_mcp_langchain_tools", lambda: [tool])
    monkeypatch.setattr(ws_chat, "get_mcp_manager", lambda: manager)
    monkeypatch.setattr(ws_chat, "request_approval", fake_request)
    sidebar.current_mode = mode

    asyncio.run(sidebar._handle_chat("hi", "conv"))

    assert len(offered) == 2
    assert "echo__ping" in offered[0] and "read_skill" in offered[0]
    assert requests == (["echo__ping"] if asked else [])
    assert tool.calls == ([{"text": "hi"}] if called else [])


@pytest.mark.parametrize("mode", ["chat", "craft", "ask"])
def test_graph_sidebar_uses_current_graph_with_approval_channel(
    sidebar: ws_chat.ChatWSHandler, monkeypatch: pytest.MonkeyPatch, mode: str
) -> None:
    """An open sidebar must not keep the graph it loaded when it connected."""
    states: list[dict] = []
    requested: list[str] = []

    class FakeGraph:
        async def astream_events(self, state: dict, **_: Any) -> AsyncIterator[dict]:
            states.append(state)
            return
            yield

    def fake_get_agent(name: str, lang: str = "en") -> FakeGraph:
        requested.append(name)
        return FakeGraph()

    monkeypatch.setattr(ws_chat.UserConfig, "load", lambda: {"api_format": "openai"})
    monkeypatch.setattr(ws_chat, "get_agent", fake_get_agent)
    sidebar.current_mode = mode

    asyncio.run(sidebar._handle_chat("first", "conv"))
    asyncio.run(sidebar._handle_chat("second", "conv"))

    assert requested == ["chat" if mode == "chat" else "craft"] * 2
    assert all(state["approval_emit"] is not None for state in states)
    assert [state["ask_mode"] for state in states] == [mode == "ask"] * 2


# --- reload when the manager's tools change ---


@pytest.fixture
def store(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> McpStore:
    monkeypatch.setattr("backend.agent.mcp_store._ensure_config_dir", lambda: None)
    return McpStore(config_file=tmp_path / "mcp.json")


@pytest.mark.asyncio
async def test_needs_login_during_a_call_removes_tools_from_agents(
    store: McpStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    metadata = {"resource": "x", "authorization_servers": ["https://auth.example.com"]}
    manager = McpManager(store=store)
    manager.on_tools_changed = AgentFactory().reload
    monkeypatch.setattr(mcp_tools, "get_mcp_manager", lambda: manager)
    with _UnauthorizedServer(metadata, authorized=True) as server:
        store.create_server(McpServerConfig(name="remote", transport="http", url=server.url))
        await manager.start()
        try:
            for name in AGENTS:
                get_agent(name)
                assert "remote__ping" in AgentFactory().compiled_tool_names(name)

            server.authorized = False
            assert "log in" in await manager.call_tool("remote__ping", {"text": "hi"})

            for name in AGENTS:
                get_agent(name)
                assert "remote__ping" not in AgentFactory().compiled_tool_names(name)
        finally:
            await manager.stop()


@pytest.mark.asyncio
async def test_agents_compiled_during_a_reconnect_get_the_tools_afterwards(
    store: McpStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    manager = McpManager(store=store)
    manager.on_tools_changed = AgentFactory().reload
    monkeypatch.setattr(mcp_tools, "get_mcp_manager", lambda: manager)
    with _UnauthorizedServer(None, authorized=True) as server:
        store.create_server(McpServerConfig(name="remote", transport="http", url=server.url))
        connecting = asyncio.create_task(manager.start())
        await asyncio.sleep(0)
        try:
            get_agent("chat")
            assert "remote__ping" not in AgentFactory().compiled_tool_names("chat")
            await connecting
            get_agent("chat")
            assert "remote__ping" in AgentFactory().compiled_tool_names("chat")
        finally:
            await manager.stop()


@pytest.mark.asyncio
async def test_failing_change_callback_does_not_break_the_manager(
    store: McpStore, caplog: pytest.LogCaptureFixture
) -> None:
    def fail() -> None:
        raise RuntimeError("callback failed")

    manager = McpManager(store=store)
    manager.on_tools_changed = fail
    with _UnauthorizedServer(None, authorized=True) as server:
        store.create_server(McpServerConfig(name="remote", transport="http", url=server.url))
        await manager.start()
        assert manager.list_status()[0].status == "connected"
        await manager.stop()
    assert manager.list_status() == []
    assert "callback failed" in caplog.text


# --- application lifespan ---


@pytest.fixture
def lifecycle(monkeypatch: pytest.MonkeyPatch) -> SimpleNamespace:
    """Replace both managers and record the order in which they are used."""
    events: list[str] = []
    failing: set[str] = set()

    def step(name: str) -> Any:
        async def run() -> None:
            events.append(name)
            if name in failing:
                raise RuntimeError(f"{name} failed")

        return run

    mcp = SimpleNamespace(start=step("mcp start"), stop=step("mcp stop"), on_tools_changed=None)
    sessions = SimpleNamespace(
        begin_startup=lambda: None, shutdown=step("sessions shutdown")
    )
    monkeypatch.setattr(main, "get_mcp_manager", lambda: mcp)
    monkeypatch.setattr(main, "get_session_manager", lambda: sessions)
    return SimpleNamespace(events=events, failing=failing, mcp=mcp)


async def _run_lifespan(events: list[str]) -> None:
    async with main.lifespan(main.app):
        events.append("serving")


@pytest.mark.parametrize("failing", [set(), {"mcp start"}, {"mcp stop"}])
def test_lifespan_starts_and_stops_mcp(lifecycle: SimpleNamespace, failing: set[str]) -> None:
    lifecycle.failing.update(failing)
    asyncio.run(_run_lifespan(lifecycle.events))
    assert lifecycle.events == ["mcp start", "serving", "mcp stop", "sessions shutdown"]


def test_lifespan_reloads_agents_when_mcp_tools_change(lifecycle: SimpleNamespace) -> None:
    asyncio.run(_run_lifespan(lifecycle.events))
    AgentFactory().compile("chat")
    lifecycle.mcp.on_tools_changed()
    assert AgentFactory().compiled_tool_names("chat") == []


def test_desktop_exit_stops_mcp(
    lifecycle: SimpleNamespace, monkeypatch: pytest.MonkeyPatch
) -> None:
    # exit_app ends the process from a thread; keep the test process alive.
    monkeypatch.setattr("threading.Thread", lambda **_: SimpleNamespace(start=lambda: None))
    asyncio.run(main.exit_app())
    assert lifecycle.events == ["mcp stop", "sessions shutdown"]
