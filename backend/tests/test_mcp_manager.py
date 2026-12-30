from __future__ import annotations

import asyncio
import json
import os
import signal
import socket
import subprocess
import sys
import threading
import time
from collections.abc import Iterator
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from types import SimpleNamespace

import pytest
from langchain_core.utils.function_calling import convert_to_openai_tool

from backend.agent import mcp_manager
from backend.agent.mcp_manager import McpManager, McpToolSpec, sanitize_tool_name
from backend.agent.mcp_store import McpServerConfig, McpStore
from backend.agent.tools import mcp_tools
from backend.agent.tools.truncate import TOOL_RESULT_LIMIT
from backend.tests.mcp_fakes import schemaless_server

FAKES = Path(__file__).parent / "mcp_fakes"
ECHO = Path(__file__).parent / "mcp_fakes" / "echo_server.py"
HTTP = FAKES / "http_server.py"
TRICKY = FAKES / "tricky_server.py"
SCHEMALESS = FAKES / "schemaless_server.py"
LONG_NAME = FAKES / "long_name_server.py"


@pytest.fixture
def store(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> McpStore:
    monkeypatch.setattr("backend.agent.mcp_store._ensure_config_dir", lambda: None)
    return McpStore(config_file=tmp_path / "mcp.json")


def _stdio(name: str, script: Path, **extra) -> McpServerConfig:
    return McpServerConfig(
        name=name, transport="stdio", command=sys.executable, args=[str(script)], **extra
    )


def _is_running(pid: int) -> bool:
    if sys.platform == "win32":
        import pywintypes
        import win32api
        import win32process

        # Open a read-only handle. Windows interprets os.kill(pid, 0) as
        # TerminateProcess, not a liveness probe.
        try:
            handle = win32api.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        except pywintypes.error as exc:
            if exc.winerror == 87:  # ERROR_INVALID_PARAMETER (missing PID)
                return False
            raise
        try:
            return win32process.GetExitCodeProcess(handle) == 259  # STILL_ACTIVE
        finally:
            handle.Close()
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


def _terminate_fake_process(pid: int) -> None:
    """Terminate only the test subprocess identified by its MCP pid tool."""
    # On Windows SIGTERM maps to TerminateProcess; SIGKILL does not exist.
    # On POSIX retain SIGKILL to exercise an abrupt connection loss.
    os.kill(pid, signal.SIGTERM if sys.platform == "win32" else signal.SIGKILL)


def test_windows_process_probe_is_read_only(monkeypatch: pytest.MonkeyPatch) -> None:
    """Windows' os.kill(pid, 0) terminates a process, unlike POSIX."""
    class Win32Error(Exception):
        def __init__(self, code: int) -> None:
            self.winerror = code

    closed: list[int] = []
    opened: list[tuple[int, bool, int]] = []
    class ProcessHandle:
        def Close(self) -> None:
            closed.append(1)

    def open_process(access: int, inherit: bool, pid: int) -> ProcessHandle:
        opened.append((access, inherit, pid))
        if pid == 42:
            raise Win32Error(87)  # ERROR_INVALID_PARAMETER: process no longer exists
        if pid == 43:
            raise Win32Error(5)  # ERROR_ACCESS_DENIED is not evidence of a dead process.
        return ProcessHandle()

    def forbidden_kill(*_args: object) -> None:
        pytest.fail("the Windows liveness probe must never use os.kill")

    monkeypatch.setattr(sys, "platform", "win32")
    monkeypatch.setattr(os, "kill", forbidden_kill)
    monkeypatch.setitem(sys.modules, "pywintypes", SimpleNamespace(error=Win32Error))
    monkeypatch.setitem(sys.modules, "win32api", SimpleNamespace(OpenProcess=open_process))
    monkeypatch.setitem(sys.modules, "win32process", SimpleNamespace(GetExitCodeProcess=lambda _handle: 259))
    assert _is_running(41)
    monkeypatch.setitem(sys.modules, "win32process", SimpleNamespace(GetExitCodeProcess=lambda _handle: 0))
    assert not _is_running(41)
    assert not _is_running(42)
    with pytest.raises(Win32Error):
        _is_running(43)
    assert opened == [(0x1000, False, pid) for pid in (41, 41, 42, 43)]
    assert len(closed) == 2


def test_process_probe_does_not_terminate_a_live_child() -> None:
    """Exercise the actual OS process API, never a production MCP process."""
    child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"])
    try:
        assert _is_running(child.pid)
        assert _is_running(child.pid)
        assert child.poll() is None
    finally:
        child.terminate()
        child.wait(timeout=10)
    assert not _is_running(child.pid)


async def _wait_until_gone(pid: int) -> None:
    for _ in range(100):
        if not _is_running(pid):
            return
        await asyncio.sleep(0.05)
    raise AssertionError(f"process {pid} is still running")


async def _wait_until_closed(manager: McpManager, name: str) -> None:
    """Wait until the client has noticed that the server's pipe is closed."""
    connection = manager._servers[name].connection
    for _ in range(100):
        if connection.closed:
            return
        await asyncio.sleep(0.05)
    raise AssertionError(f"connection to {name} is still open")


def test_sanitize_tool_name() -> None:
    assert sanitize_tool_name("context7", "query-docs") == "context7__query-docs"
    assert sanitize_tool_name("context7", "query docs") == "context7__query_docs"


def test_exposed_name_at_openai_limit_is_kept() -> None:
    # OpenAI function names may be 64 characters; the sanitizer itself does not truncate.
    name = sanitize_tool_name("srv", "a" * 59)
    assert name == "srv__" + "a" * 59
    assert len(name) == 64


@pytest.mark.asyncio
async def test_stdio_lists_and_calls_ping(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr("backend.agent.mcp_store._ensure_config_dir", lambda: None)
    store = McpStore(config_file=tmp_path / "mcp.json")
    store.create_server(
        McpServerConfig(
            name="echo",
            transport="stdio",
            command=sys.executable,
            args=[str(ECHO)],
        )
    )
    manager = McpManager(store=store)
    await manager.start()
    try:
        tools = manager.cached_tools()
        assert [tool.exposed_name for tool in tools] == ["echo__ping"]
        result = await manager.call_tool("echo__ping", {"text": "hi"})
        assert "pong:hi" in result
        status = manager.list_status()[0]
        assert status.status == "connected"
        assert status.tool_count == 1
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_missing_command_marks_error_and_keeps_other_server(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr("backend.agent.mcp_store._ensure_config_dir", lambda: None)
    store = McpStore(config_file=tmp_path / "mcp.json")
    store.create_server(
        McpServerConfig(name="missing", transport="stdio", command="definitely-not-a-real-mcp-bin")
    )
    store.create_server(
        McpServerConfig(
            name="echo",
            transport="stdio",
            command=sys.executable,
            args=[str(ECHO)],
        )
    )
    manager = McpManager(store=store)
    await manager.start()
    try:
        statuses = {item.name: item for item in manager.list_status()}
        assert statuses["missing"].status == "error"
        assert "definitely-not-a-real-mcp-bin" in statuses["missing"].error
        assert statuses["echo"].status == "connected"
        assert [tool.exposed_name for tool in manager.cached_tools()] == ["echo__ping"]
    finally:
        await manager.stop()


# --- start, reload, disconnect ---


@pytest.mark.asyncio
async def test_corrupt_store_exposes_no_tools_and_records_error(store: McpStore) -> None:
    store.config_file.write_text("{broken", encoding="utf-8")
    manager = McpManager(store=store)
    await manager.start()
    assert manager.cached_tools() == []
    assert manager.list_status() == []
    assert manager.store_error == "mcp.json is unreadable or invalid"
    await manager.stop()


@pytest.mark.asyncio
async def test_disabled_server_is_not_started(store: McpStore) -> None:
    store.create_server(_stdio("echo", ECHO, enabled=False))
    manager = McpManager(store=store)
    await manager.start()
    assert [(s.name, s.status) for s in manager.list_status()] == [("echo", "disabled")]
    assert manager.cached_tools() == []
    await manager.stop()


@pytest.mark.asyncio
async def test_disabling_then_reloading_stops_the_process(store: McpStore) -> None:
    store.create_server(_stdio("tricky", TRICKY))
    manager = McpManager(store=store)
    await manager.start()
    try:
        pid = int(await manager.call_tool("tricky__pid", {}))
        store.set_enabled("tricky", False)
        await manager.reload_server("tricky")
        assert manager.list_status()[0].status == "disabled"
        assert manager.cached_tools() == []
        await _wait_until_gone(pid)
        assert (await manager.call_tool("tricky__pid", {})).startswith("Error:")
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_disconnect_and_stop_end_child_processes(store: McpStore) -> None:
    store.create_server(_stdio("one", TRICKY))
    store.create_server(_stdio("two", TRICKY))
    manager = McpManager(store=store)
    await manager.start()
    try:
        first = int(await manager.call_tool("one__pid", {}))
        second = int(await manager.call_tool("two__pid", {}))
        await manager.disconnect_server("one")
        assert [s.name for s in manager.list_status()] == ["two"]
        await _wait_until_gone(first)
        assert _is_running(second)
    finally:
        await manager.stop()
    await _wait_until_gone(second)
    assert manager.list_status() == []


@pytest.mark.asyncio
async def test_reload_from_another_task_and_unknown_server(store: McpStore) -> None:
    store.create_server(_stdio("echo", ECHO))
    manager = McpManager(store=store)
    await asyncio.create_task(manager.start())
    try:
        await asyncio.create_task(manager.reload_server("echo"))
        assert "pong:x" in await manager.call_tool("echo__ping", {"text": "x"})
        store.delete_server("echo")
        with pytest.raises(FileNotFoundError):
            await manager.reload_server("echo")
        assert manager.list_status() == []
    finally:
        await asyncio.create_task(manager.stop())


@pytest.mark.asyncio
async def test_connect_timeout_marks_error(store: McpStore, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(mcp_manager, "CONNECT_TIMEOUT_SECONDS", 0.3)
    store.create_server(
        McpServerConfig(
            name="silent",
            transport="stdio",
            command=sys.executable,
            args=["-c", "import time; time.sleep(60)"],
        )
    )
    manager = McpManager(store=store)
    await manager.start()
    status = manager.list_status()[0]
    assert status.status == "error"
    assert "timed out" in status.error
    await manager.stop()


@pytest.mark.asyncio
async def test_process_that_exits_at_once_marks_error(store: McpStore) -> None:
    store.create_server(
        McpServerConfig(name="gone", transport="stdio", command=sys.executable, args=["-c", "pass"])
    )
    manager = McpManager(store=store)
    await manager.start()
    status = manager.list_status()[0]
    assert status.status == "error"
    assert status.error
    await manager.stop()


@pytest.mark.asyncio
async def test_too_long_exposed_name_is_skipped_and_sibling_stays(
    store: McpStore,
) -> None:
    store.create_server(_stdio("names", LONG_NAME))
    manager = McpManager(store=store)
    await manager.start()
    try:
        tools = manager.cached_tools()
        assert [tool.exposed_name for tool in tools] == ["names__ping"]
        assert tools[0].original_name == "ping"
        assert all(len(tool.exposed_name) <= 64 for tool in tools)
        assert await manager.call_tool("names__ping", {}) == "pong"
        skipped = sanitize_tool_name("names", "a" * 58)
        assert len(skipped) == 65
        assert (await manager.call_tool(skipped, {})).startswith("Error:")
        status = manager.list_status()[0]
        assert status.status == "connected"
        assert status.tool_count == 1
        assert "a" * 58 in status.error
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_name_collision_keeps_first_tool_and_reports_it(store: McpStore) -> None:
    store.create_server(_stdio("tricky", TRICKY))
    manager = McpManager(store=store)
    await manager.start()
    try:
        names = [tool.exposed_name for tool in manager.cached_tools()]
        assert names.count("tricky__same_name") == 1
        assert await manager.call_tool("tricky__same_name", {}) == "first"
        status = manager.list_status()[0]
        assert status.status == "connected"
        assert "same_name" in status.error
        assert status.tool_count == len(names)
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_tool_without_input_schema_does_not_disable_its_server(store: McpStore) -> None:
    store.create_server(_stdio("raw", SCHEMALESS))
    manager = McpManager(store=store)
    await manager.start()
    try:
        status = manager.list_status()[0]
        assert (status.status, status.error, status.tool_count) == ("connected", "", 3)
        assert {tool.exposed_name: tool.input_schema for tool in manager.cached_tools()} == {
            "raw__ping": schemaless_server.PING_SCHEMA,
            "raw__no_schema": {"type": "object", "properties": {}},
            "raw__null_schema": {"type": "object", "properties": {}},
        }
        assert await manager.call_tool("raw__ping", {"text": "hi"}) == 'ping:{"text": "hi"}'
        assert await manager.call_tool("raw__no_schema", {}) == "no_schema:{}"
    finally:
        await manager.stop()


# --- calling tools ---


@pytest.mark.asyncio
async def test_env_reaches_server_and_tool_errors_become_text(store: McpStore) -> None:
    store.create_server(_stdio("tricky", TRICKY, env={"MCP_TEST_TOKEN": "s3cret-value"}))
    manager = McpManager(store=store)
    await manager.start()
    try:
        assert await manager.call_tool("tricky__read_env", {"name": "MCP_TEST_TOKEN"}) == "s3cret-value"
        assert await manager.call_tool("tricky__read_env", {"name": "PATH"}) == os.environ["PATH"]
        failed = await manager.call_tool("tricky__fail", {"text": "x"})
        assert failed.startswith("Error:")
        assert (await manager.call_tool("tricky__nope", {})).startswith("Error:")
        assert (await manager.call_tool("nope", {})).startswith("Error:")
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_backend_secrets_reach_a_stdio_server_only_when_configured(
    store: McpStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("ANTHROPIC_API_KEY", "backend-anthropic")
    monkeypatch.setenv("OPENAI_API_KEY", "backend-openai")
    store.create_server(_stdio("plain", TRICKY))
    store.create_server(
        _stdio("configured", TRICKY, env={"OPENAI_API_KEY": "from-config", "PATH": "/custom/bin"})
    )
    manager = McpManager(store=store)
    await manager.start()

    async def read_env(server: str, name: str) -> str:
        return await manager.call_tool(f"{server}__read_env", {"name": name})

    try:
        # The fake server returns an empty text for a variable that is not set.
        assert await read_env("plain", "ANTHROPIC_API_KEY") == ""
        assert await read_env("plain", "OPENAI_API_KEY") == ""
        assert await read_env("plain", "PATH") == os.environ["PATH"]
        assert await read_env("configured", "ANTHROPIC_API_KEY") == ""
        assert await read_env("configured", "OPENAI_API_KEY") == "from-config"
        assert await read_env("configured", "PATH") == "/custom/bin"
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_call_timeout_returns_error_and_keeps_connection(
    store: McpStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    store.create_server(_stdio("tricky", TRICKY))
    manager = McpManager(store=store)
    await manager.start()
    try:
        monkeypatch.setattr(mcp_manager, "CALL_TIMEOUT_SECONDS", 0.3)
        result = await manager.call_tool("tricky__hang", {})
        assert result.startswith("Error:")
        assert "timed out" in result
        monkeypatch.setattr(mcp_manager, "CALL_TIMEOUT_SECONDS", 10.0)
        assert (await manager.call_tool("tricky__pid", {})).isdigit()
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_call_reconnects_when_the_connection_was_already_lost(store: McpStore) -> None:
    store.create_server(_stdio("tricky", TRICKY))
    manager = McpManager(store=store)
    await manager.start()
    try:
        old = int(await manager.call_tool("tricky__pid", {}))
        _terminate_fake_process(old)
        await _wait_until_closed(manager, "tricky")
        # Concurrent callers must share one reconnect.
        results = await asyncio.gather(*(manager.call_tool("tricky__pid", {}) for _ in range(3)))
        assert len(set(results)) == 1
        assert int(results[0]) != old
        assert manager.list_status()[0].status == "connected"
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_call_lost_midway_reconnects_without_running_the_tool_twice(
    store: McpStore, tmp_path: Path
) -> None:
    log = tmp_path / "calls.log"
    store.create_server(_stdio("tricky", TRICKY))
    manager = McpManager(store=store)
    await manager.start()
    try:
        result = await manager.call_tool("tricky__crash", {"log": str(log)})
        assert result.startswith("Error:")
        assert "may have run" in result
        assert log.read_text(encoding="utf-8") == "called\n"
        assert (await manager.call_tool("tricky__pid", {})).isdigit()
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_failed_reconnect_returns_error_and_drops_tools(store: McpStore, tmp_path: Path) -> None:
    script = tmp_path / "server.py"
    script.write_text(TRICKY.read_text(encoding="utf-8"), encoding="utf-8")
    store.create_server(_stdio("tricky", script))
    manager = McpManager(store=store)
    await manager.start()
    try:
        old = int(await manager.call_tool("tricky__pid", {}))
        script.unlink()
        _terminate_fake_process(old)
        await _wait_until_closed(manager, "tricky")
        assert (await manager.call_tool("tricky__pid", {})).startswith("Error:")
        assert manager.list_status()[0].status == "error"
        assert manager.cached_tools() == []
    finally:
        await manager.stop()


@pytest.mark.asyncio
async def test_requires_approval_follows_the_store_without_reconnecting(store: McpStore) -> None:
    store.create_server(_stdio("echo", ECHO))
    manager = McpManager(store=store)
    await manager.start()
    try:
        assert manager.requires_approval("echo__ping") is False
        store.set_require_approval("echo", True)
        assert manager.requires_approval("echo__ping") is True
        assert manager.requires_approval("terminal_input") is False
        assert manager.requires_approval("unknown__ping") is False
        store.config_file.write_text("{broken", encoding="utf-8")
        assert manager.requires_approval("echo__ping") is True
        assert manager.requires_approval("terminal_input") is False
    finally:
        await manager.stop()


# --- HTTP ---


@pytest.fixture
def http_server() -> Iterator[tuple[str, subprocess.Popen]]:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    process = subprocess.Popen(
        [sys.executable, str(HTTP)], env={**os.environ, "MCP_FAKE_PORT": str(port)}
    )
    try:
        deadline = time.monotonic() + 5
        while True:
            try:
                socket.create_connection(("127.0.0.1", port), timeout=0.2).close()
                break
            except OSError:
                if process.poll() is not None or time.monotonic() > deadline:
                    raise
                time.sleep(0.05)
        yield f"http://127.0.0.1:{port}/mcp", process
    finally:
        process.terminate()
        process.wait(timeout=10)


@pytest.mark.asyncio
async def test_http_lists_and_calls_ping(
    store: McpStore, http_server: tuple[str, subprocess.Popen]
) -> None:
    http_url, process = http_server
    store.create_server(
        McpServerConfig(name="remote", transport="http", url=http_url, headers={"X-Test": "1"})
    )
    manager = McpManager(store=store)
    await manager.start()
    try:
        assert [tool.exposed_name for tool in manager.cached_tools()] == ["remote__ping"]
        assert "pong:hi" in await manager.call_tool("remote__ping", {"text": "hi"})
        assert manager.list_status()[0].status == "connected"

        process.terminate()
        process.wait(timeout=10)
        assert "could not reconnect" in await manager.call_tool("remote__ping", {"text": "hi"})
        status = manager.list_status()[0]
        assert (status.status, status.tool_count) == ("error", 0)
        assert "could not connect" in status.error
    finally:
        await manager.stop()


class _UnauthorizedServer:
    """HTTP server that answers MCP requests with 401 unless `authorized`, and records headers."""

    def __init__(self, metadata: dict | None, authorized: bool = False) -> None:
        self.authorized = authorized
        self.requests: list[tuple[str, str, dict[str, str]]] = []
        outer = self

        class Handler(BaseHTTPRequestHandler):
            def _reply(self, status: int, body: bytes) -> None:
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def _record(self) -> None:
                headers = {key.lower(): value for key, value in self.headers.items()}
                outer.requests.append((self.command, self.path, headers))

            def do_POST(self) -> None:
                self._record()
                body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
                if not outer.authorized:
                    self._reply(401, b"{}")
                    return
                response = schemaless_server.respond(json.loads(body))
                if response is None:
                    self._reply(202, b"")
                else:
                    self._reply(200, json.dumps(response).encode())

            def do_GET(self) -> None:
                self._record()
                if metadata is not None and self.path == "/.well-known/oauth-protected-resource/mcp":
                    self._reply(200, json.dumps(metadata).encode())
                else:
                    self._reply(404, b"{}")

            def log_message(self, *args) -> None:
                pass

        self._server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self._server.server_port}/mcp"
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)

    def __enter__(self) -> _UnauthorizedServer:
        self._thread.start()
        return self

    def __exit__(self, *exc) -> None:
        self._server.shutdown()
        self._server.server_close()
        self._thread.join()


@pytest.mark.asyncio
@pytest.mark.parametrize(
    ("metadata", "expected"),
    [
        ({"resource": "x", "authorization_servers": ["https://auth.example.com"]}, "needs_login"),
        ({"unrelated": True}, "error"),
        (None, "error"),
    ],
)
async def test_http_401_status_depends_on_oauth_metadata(
    store: McpStore, metadata: dict | None, expected: str
) -> None:
    with _UnauthorizedServer(metadata) as server:
        store.create_server(
            McpServerConfig(
                name="remote", transport="http", url=server.url, headers={"X-Test": "s3cret-value"}
            )
        )
        manager = McpManager(store=store)
        await manager.start()
        status = manager.list_status()[0]
        await manager.stop()
    assert status.status == expected
    assert "401" in status.error or expected == "needs_login"
    assert manager.cached_tools() == []
    posts = [headers for method, _, headers in server.requests if method == "POST"]
    probes = [headers for method, _, headers in server.requests if method == "GET"]
    assert posts and all(headers["x-test"] == "s3cret-value" for headers in posts)
    # Metadata probes are unauthenticated, so they must not carry the user's secrets.
    assert probes and all("x-test" not in headers for headers in probes)


@pytest.mark.asyncio
async def test_http_401_on_a_later_call_requires_login(store: McpStore) -> None:
    metadata = {"resource": "x", "authorization_servers": ["https://auth.example.com"]}
    with _UnauthorizedServer(metadata, authorized=True) as server:
        store.create_server(McpServerConfig(name="remote", transport="http", url=server.url))
        store.create_server(_stdio("echo", ECHO))
        manager = McpManager(store=store)
        await manager.start()
        try:
            assert await manager.call_tool("remote__no_schema", {}) == "no_schema:{}"
            connection = manager._servers["remote"].connection

            server.authorized = False
            # Concurrent callers must not close the connection twice or reconnect it.
            results = await asyncio.gather(
                *(manager.call_tool("remote__ping", {"text": "hi"}) for _ in range(3))
            )
            assert all(result.startswith("Error:") for result in results)
            assert "Error: MCP server remote requires the user to log in" in results

            status = {item.name: item for item in manager.list_status()}["remote"]
            assert (status.status, status.error, status.tool_count) == ("needs_login", "", 0)
            assert connection.closed
            assert [tool.exposed_name for tool in manager.cached_tools()] == ["echo__ping"]
            posts = sum(method == "POST" for method, _, _ in server.requests)
            assert "not available" in await manager.call_tool("remote__ping", {"text": "hi"})
            assert sum(method == "POST" for method, _, _ in server.requests) == posts

            # Reloading connects again once the server accepts requests.
            server.authorized = True
            await manager.reload_server("remote")
            assert await manager.call_tool("remote__no_schema", {}) == "no_schema:{}"
        finally:
            await manager.stop()


@pytest.mark.asyncio
async def test_http_401_on_a_later_call_without_oauth_keeps_the_connection(store: McpStore) -> None:
    with _UnauthorizedServer(None, authorized=True) as server:
        store.create_server(McpServerConfig(name="remote", transport="http", url=server.url))
        manager = McpManager(store=store)
        await manager.start()
        try:
            server.authorized = False
            result = await manager.call_tool("remote__ping", {"text": "hi"})
            assert result.startswith("Error:")
            assert "401" in result
            assert manager.list_status()[0].status == "connected"
            server.authorized = True
            assert await manager.call_tool("remote__no_schema", {}) == "no_schema:{}"
        finally:
            await manager.stop()


@pytest.mark.asyncio
async def test_http_connection_failure_is_reported(store: McpStore) -> None:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    store.create_server(
        McpServerConfig(name="down", transport="http", url=f"http://127.0.0.1:{port}/mcp")
    )
    manager = McpManager(store=store)
    await manager.start()
    status = manager.list_status()[0]
    assert status.status == "error"
    assert "could not connect" in status.error
    await manager.stop()


@pytest.mark.asyncio
async def test_invalid_header_error_and_log_hide_the_secret(
    store: McpStore, caplog: pytest.LogCaptureFixture
) -> None:
    secret = "s3cret\nvalue"
    store.create_server(
        McpServerConfig(
            name="bad", transport="http", url="http://127.0.0.1:9/mcp", headers={"X-Key": secret}
        )
    )
    manager = McpManager(store=store)
    with caplog.at_level("DEBUG"):
        await manager.start()
    status = manager.list_status()[0]
    await manager.stop()
    assert status.status == "error"
    assert "s3cret" not in status.error
    assert "s3cret" not in caplog.text


def test_error_text_hides_configured_secrets() -> None:
    config = McpServerConfig(
        name="remote",
        transport="http",
        url="https://example.com/mcp",
        headers={"Authorization": "Bearer s3cret-value", "X-Test": "1"},
    )
    text = mcp_manager._describe_error(RuntimeError("1 bad token s3cret-value"), config)
    assert text == "RuntimeError: 1 bad token ***"


# --- LangChain wrappers ---


class _FakeManager:
    def __init__(self, specs: list[McpToolSpec], result: str = "ok") -> None:
        self.specs = specs
        self.result = result
        self.calls: list[tuple[str, dict]] = []

    def cached_tools(self) -> list[McpToolSpec]:
        return self.specs

    async def call_tool(self, exposed_name: str, arguments: dict) -> str:
        self.calls.append((exposed_name, arguments))
        return self.result


def _spec(name: str, schema: dict) -> McpToolSpec:
    return McpToolSpec(
        server_name="srv",
        original_name=name,
        exposed_name=f"srv__{name}",
        description="",
        input_schema=schema,
    )


@pytest.mark.asyncio
async def test_langchain_tools_keep_schema_and_arguments(monkeypatch: pytest.MonkeyPatch) -> None:
    schema = {
        "type": "object",
        "properties": {
            "limit": {"type": "integer", "description": "Max rows"},
            "filter": {"type": "object", "properties": {"tag": {"enum": ["a", "b"]}}},
            "config": {"type": "string"},
            "self": {"type": "string"},
            "run_manager": {"type": "string"},
        },
        "required": ["limit"],
    }
    fake = _FakeManager([_spec("query", schema), _spec("other", {"type": "object"})])
    monkeypatch.setattr(mcp_tools, "get_mcp_manager", lambda: fake)
    query, other = mcp_tools.build_mcp_langchain_tools()

    assert (query.name, query.description) == ("srv__query", "srv__query")
    # This is what the model receives.
    parameters = convert_to_openai_tool(query)["function"]["parameters"]
    assert parameters["properties"] == schema["properties"]
    assert parameters["required"] == ["limit"]

    # `config`, `self` and `run_manager` clash with LangChain's own parameter names.
    arguments = {"limit": 3, "filter": {"tag": "a"}, "config": "c", "self": "s", "run_manager": "r"}
    assert await query.ainvoke(arguments) == "ok"
    await other.ainvoke({})
    # Omitted optional arguments stay omitted instead of being sent as null.
    assert fake.calls == [("srv__query", arguments), ("srv__other", {})]


@pytest.mark.asyncio
async def test_langchain_tool_truncates_long_results(monkeypatch: pytest.MonkeyPatch) -> None:
    fake = _FakeManager([_spec("big", {"type": "object"})], result="x" * (TOOL_RESULT_LIMIT + 1))
    monkeypatch.setattr(mcp_tools, "get_mcp_manager", lambda: fake)
    [tool] = mcp_tools.build_mcp_langchain_tools()
    result = await tool.ainvoke({})
    assert result.startswith("x" * TOOL_RESULT_LIMIT)
    assert result != fake.result


def test_get_mcp_manager_returns_one_instance() -> None:
    assert mcp_manager.get_mcp_manager() is mcp_manager.get_mcp_manager()
