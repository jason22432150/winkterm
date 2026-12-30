import asyncio
import signal

import pytest

from backend.agent.cursor_mcp import _make_handler, tool_summaries, wrap_tool_call


class FakeTool:
    name = "get_terminal_context"
    description = "read terminal"
    args_schema = {"type": "object", "properties": {}}

    async def ainvoke(self, args):
        return "screen"


def test_tool_summaries_keep_winkterm_names():
    assert tool_summaries([FakeTool()])[0]["name"] == "get_terminal_context"


@pytest.mark.asyncio
async def test_ask_mode_denies_before_invoke(monkeypatch):
    called = {"n": 0}

    class Tool(FakeTool):
        name = "terminal_input"

        async def ainvoke(self, args):
            called["n"] += 1
            return "ran"

    async def deny(emit, name, args):
        return False

    monkeypatch.setattr("backend.agent.cursor_mcp.request_approval", deny)
    result = await wrap_tool_call(
        Tool(),
        {"cmd": "ls"},
        ask_mode=True,
        approval_emit=lambda msg: None,
        halt_event=asyncio.Event(),
        on_event=None,
    )
    assert called["n"] == 0
    assert "Skipped" in result or "denied" in result.lower()


@pytest.mark.asyncio
async def test_require_approval_mcp_tool_waits(monkeypatch):
    called = {"n": 0}

    class Tool(FakeTool):
        name = "files__search"

        async def ainvoke(self, args):
            called["n"] += 1
            return "ran"

    class Manager:
        def requires_approval(self, name):
            return name == "files__search"

    async def deny(emit, name, args):
        return False

    monkeypatch.setattr("backend.agent.cursor_mcp.get_mcp_manager", lambda: Manager())
    monkeypatch.setattr("backend.agent.cursor_mcp.request_approval", deny)
    result = await wrap_tool_call(
        Tool(),
        {},
        ask_mode=False,
        approval_emit=lambda msg: None,
        halt_event=asyncio.Event(),
        on_event=None,
    )
    assert called["n"] == 0
    assert "Skipped" in result


@pytest.mark.asyncio
async def test_write_command_sets_halt():
    halt = asyncio.Event()

    class Tool(FakeTool):
        name = "write_command"

        async def ainvoke(self, args):
            return {"ok": True, "_halt_for_user": True}

    result = await wrap_tool_call(
        Tool(),
        {"command": "ls"},
        ask_mode=False,
        approval_emit=None,
        halt_event=halt,
        on_event=None,
    )
    assert halt.is_set()
    assert "ok" in result


class TerminalInputTool:
    name = "terminal_input"
    description = "send input"
    args_schema = {
        "type": "object",
        "properties": {
            "terminal_id": {"type": "string"},
            "data": {"type": "string", "default": ""},
            "keys": {
                "anyOf": [{"type": "array", "items": {"type": "string"}}, {"type": "null"}],
                "default": None,
            },
            "enter": {"type": "boolean", "default": True},
            "wait": {"type": "boolean", "default": False},
            "timeout": {"type": "number", "default": 10.0},
            "idle": {"type": "number", "default": 0.6},
            "strip_echo": {"type": "boolean", "default": False},
            "halt_for_user": {"type": "boolean", "default": False},
        },
        "required": ["terminal_id"],
    }

    def __init__(self):
        self.calls = []

    async def ainvoke(self, args):
        self.calls.append(args)
        if args.get("wait") is None or args.get("timeout") is None:
            raise ValueError("optional terminal_input fields cannot be null")
        return {"ok": True}


@pytest.mark.asyncio
async def test_mcp_handler_drops_null_optional_defaults():
    tool = TerminalInputTool()
    handler = _make_handler(
        tool,
        ask_mode=False,
        approval_emit=None,
        halt_event=asyncio.Event(),
        on_event=None,
    )
    result = await handler(
        terminal_id="tab-2",
        data="echo CRAFT_WRITE_OK",
        keys=None,
        enter=False,
        wait=None,
        timeout=None,
        idle=None,
        strip_echo=None,
        halt_for_user=True,
    )
    assert result
    assert tool.calls == [{
        "terminal_id": "tab-2",
        "data": "echo CRAFT_WRITE_OK",
        "keys": None,
        "enter": False,
        "halt_for_user": True,
    }]


def test_mcp_handler_signature_keeps_schema_defaults():
    handler = _make_handler(
        TerminalInputTool(),
        ask_mode=False,
        approval_emit=None,
        halt_event=asyncio.Event(),
        on_event=None,
    )
    import inspect

    params = inspect.signature(handler).parameters
    assert params["wait"].default is False
    assert params["enter"].default is True
    assert params["timeout"].default == 10.0
    assert params["halt_for_user"].default is False
    assert params["keys"].default is None


@pytest.mark.asyncio
async def test_start_cursor_mcp_closes_server_when_wait_ready_fails(monkeypatch):
    closed = {"should_exit": False, "serve_done": False}

    class FakeServer:
        def __init__(self, config):
            self.config = config
            self.started = False
            self.should_exit = False

        async def serve(self):
            try:
                while not self.should_exit:
                    await asyncio.sleep(0.01)
            except asyncio.CancelledError:
                closed["serve_done"] = True
                raise
            closed["should_exit"] = True
            closed["serve_done"] = True

    async def instant_sleep(_delay):
        return None

    serve_tasks = []
    real_create_task = asyncio.create_task

    def tracking_create_task(coro, **kwargs):
        task = real_create_task(coro, **kwargs)
        serve_tasks.append(task)
        return task

    monkeypatch.setattr("backend.agent.cursor_mcp.uvicorn.Server", FakeServer)
    monkeypatch.setattr("backend.agent.cursor_mcp.asyncio.sleep", instant_sleep)
    monkeypatch.setattr("backend.agent.cursor_mcp.asyncio.create_task", tracking_create_task)

    from backend.agent.cursor_mcp import start_cursor_mcp

    try:
        with pytest.raises(RuntimeError, match="failed to start"):
            await asyncio.wait_for(start_cursor_mcp([FakeTool()]), timeout=2)
        assert serve_tasks
        assert serve_tasks[0].done()
        assert closed["serve_done"] is True
    finally:
        for task in serve_tasks:
            if not task.done():
                task.cancel()
                try:
                    await task
                except (asyncio.CancelledError, Exception):
                    pass


@pytest.mark.asyncio
async def test_start_cursor_mcp_closes_server_when_wait_ready_cancelled(monkeypatch):
    servers = []

    class FakeServer:
        def __init__(self, config):
            self.config = config
            self.started = False
            self.should_exit = False
            self.serve_task = None
            servers.append(self)

        async def serve(self):
            self.serve_task = asyncio.current_task()
            try:
                while not self.should_exit:
                    await asyncio.sleep(0.01)
            except asyncio.CancelledError:
                raise

    monkeypatch.setattr("backend.agent.cursor_mcp.uvicorn.Server", FakeServer)

    from backend.agent.cursor_mcp import start_cursor_mcp

    start_task = asyncio.create_task(start_cursor_mcp([FakeTool()]))
    try:
        for _ in range(50):
            if servers and servers[0].serve_task is not None:
                break
            await asyncio.sleep(0.01)
        assert servers and servers[0].serve_task is not None
        start_task.cancel()
        with pytest.raises(asyncio.CancelledError):
            await start_task
        assert servers[0].serve_task.done()
    finally:
        if not start_task.done():
            start_task.cancel()
            try:
                await start_task
            except (asyncio.CancelledError, Exception):
                pass
        for server in servers:
            task = server.serve_task
            if task is not None and not task.done():
                task.cancel()
                try:
                    await task
                except (asyncio.CancelledError, Exception):
                    pass


@pytest.mark.asyncio
async def test_start_cursor_mcp_does_not_replace_sigint_handler():
    original = signal.getsignal(signal.SIGINT)
    from backend.agent.cursor_mcp import start_cursor_mcp

    handle = await start_cursor_mcp([FakeTool()])
    try:
        assert signal.getsignal(signal.SIGINT) is original
    finally:
        await handle.close()
    assert signal.getsignal(signal.SIGINT) is original
