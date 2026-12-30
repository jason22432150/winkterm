"""Cursor ACP JSON-RPC client. Does not own settings UI or PTY I/O."""

from __future__ import annotations

import asyncio
import json
import logging
from collections.abc import AsyncIterator
from pathlib import Path

logger = logging.getLogger("agent.cursor.acp")

ACP_PROTOCOL_VERSION = 1
REQUEST_TIMEOUT = 30.0
PROMPT_TIMEOUT = 300.0
# Default asyncio StreamReader limit is 64KiB; ACP JSON-RPC lines can be larger.
ACP_STREAM_LIMIT = 8 * 1024 * 1024
# session/new must run in the dedicated WinkTerm ACP workspace, not an arbitrary cwd.
ACP_SESSION_CWD = str(Path.home() / ".winkterm" / "cursor-workspace")
_GENERIC_TOOL_TITLES = {"", "MCP: tool"}


class CursorAcpError(Exception):
    """Raised when the local ACP process returns an error."""


class CursorAcpClient:
    def __init__(self) -> None:
        self._proc: asyncio.subprocess.Process | None = None
        self._next_id = 1
        self._pending: dict[int, asyncio.Future] = {}
        self._updates: asyncio.Queue[dict] = asyncio.Queue()
        self._reader_task: asyncio.Task | None = None
        self._stderr_task: asyncio.Task | None = None
        self._closed = False
        self._stdout_closed = False
        self._stdout_error = "ACP process closed stdout"
        self._tool_calls: dict[str, dict] = {}

    async def start(self, binary: str, cwd: str) -> None:
        self._workspace = cwd
        self._proc = await asyncio.create_subprocess_exec(
            binary,
            "--trust",
            "--workspace",
            cwd,
            "acp",
            stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
            cwd=cwd,
            limit=ACP_STREAM_LIMIT,
        )
        self._reader_task = asyncio.create_task(self._read_loop())
        self._stderr_task = asyncio.create_task(self._drain_stderr())

    async def initialize(self) -> dict:
        return await self.request("initialize", {
            "protocolVersion": ACP_PROTOCOL_VERSION,
            "clientCapabilities": {
                "fs": {"readTextFile": False, "writeTextFile": False},
                "terminal": False,
            },
        })

    async def authenticate(self) -> None:
        await self.request("authenticate", {"methodId": "cursor_login"})

    async def new_session(self, mcp_servers: list[dict]) -> dict:
        result = await self.request("session/new", {
            "cwd": self._cwd(),
            "mcpServers": mcp_servers,
        })
        if not result.get("sessionId"):
            raise CursorAcpError("ACP session/new did not return sessionId")
        return result

    async def set_mode(self, session_id: str, mode: str) -> None:
        await self.request("session/set_mode", {"sessionId": session_id, "modeId": mode})

    async def set_model(self, session_id: str, model_value: str) -> None:
        await self.request("session/set_config_option", {
            "sessionId": session_id,
            "configId": "model",
            "value": model_value,
        })

    async def prompt(self, session_id: str, text: str) -> AsyncIterator[dict]:
        task = asyncio.create_task(self.request(
            "session/prompt",
            {"sessionId": session_id, "prompt": [{"type": "text", "text": text}]},
            timeout=PROMPT_TIMEOUT,
        ))
        getter: asyncio.Task | None = None
        try:
            while True:
                getter = asyncio.create_task(self._updates.get())
                done, _ = await asyncio.wait({task, getter}, return_when=asyncio.FIRST_COMPLETED)
                if getter in done:
                    try:
                        update = getter.result()
                    except asyncio.CancelledError:
                        _reraise_if_caller_cancelling()
                        getter = None
                        continue
                    getter = None
                    for event in self._events_from_update(update):
                        yield event
                else:
                    update = await self._take_getter_update(getter)
                    getter = None
                    if update is not None:
                        for event in self._events_from_update(update):
                            yield event
                if task in done:
                    while not self._updates.empty():
                        for event in self._events_from_update(self._updates.get_nowait()):
                            yield event
                    result = task.result()
                    if str(result.get("stopReason") or "") not in {"", "end_turn", "cancelled"}:
                        raise CursorAcpError(f"ACP prompt stopped: {result.get('stopReason')}")
                    break
        finally:
            await self._cancel_task(getter)
            await self._cancel_task(task)
            _reraise_if_caller_cancelling()

    async def cancel(self, session_id: str) -> None:
        await self.notify("session/cancel", {"sessionId": session_id})

    async def close(self) -> None:
        self._closed = True
        cancelled = False
        try:
            await self._cancel_task(self._reader_task)
            await self._cancel_task(self._stderr_task)
            if self._proc and self._proc.returncode is None:
                self._proc.kill()
                try:
                    await self._wait_for_process()
                except asyncio.CancelledError:
                    cancelled = True
                    try:
                        await self._wait_for_process()
                    except Exception:
                        pass
                except Exception:
                    pass
        except asyncio.CancelledError:
            cancelled = True
        finally:
            # Caller cancellation must not skip releasing in-flight ACP waiters.
            self._stdout_closed = True
            self._stdout_error = "ACP client closed"
            self._fail_pending("ACP client closed")
        if cancelled:
            raise asyncio.CancelledError
        _reraise_if_caller_cancelling()

    async def _wait_for_process(self) -> None:
        if not self._proc:
            return
        while True:
            try:
                await asyncio.shield(self._proc.wait())
                return
            except asyncio.CancelledError:
                continue
            except Exception:
                return

    async def request(self, method: str, params: dict, timeout: float | None = None) -> dict:
        if self._closed or self._stdout_closed:
            raise CursorAcpError(self._stdout_error if self._stdout_closed else "ACP client closed")
        req_id = self._next_id
        self._next_id += 1
        loop = asyncio.get_running_loop()
        fut: asyncio.Future = loop.create_future()
        self._pending[req_id] = fut
        await self._send({"jsonrpc": "2.0", "id": req_id, "method": method, "params": params})
        wait_for = REQUEST_TIMEOUT if timeout is None else timeout
        try:
            message = await asyncio.wait_for(fut, timeout=wait_for)
        except TimeoutError as exc:
            self._pending.pop(req_id, None)
            raise CursorAcpError(f"ACP request timed out: {method}") from exc
        except Exception:
            self._pending.pop(req_id, None)
            raise
        if message.get("error"):
            err = message["error"]
            raise CursorAcpError(str(err.get("message") or err))
        result = message.get("result")
        return result if isinstance(result, dict) else {}

    async def notify(self, method: str, params: dict) -> None:
        await self._send({"jsonrpc": "2.0", "method": method, "params": params})

    def _cwd(self) -> str:
        if not getattr(self, "_workspace", ""):
            raise CursorAcpError("ACP process is not started")
        return ACP_SESSION_CWD

    async def _send(self, payload: dict) -> None:
        if not self._proc or not self._proc.stdin:
            raise CursorAcpError("ACP process is not started")
        self._proc.stdin.write((json.dumps(payload) + "\n").encode())
        await self._proc.stdin.drain()

    async def _read_loop(self) -> None:
        assert self._proc and self._proc.stdout
        try:
            while not self._closed:
                try:
                    line = await self._proc.stdout.readline()
                except (asyncio.LimitOverrunError, ValueError):
                    self._stdout_closed = True
                    self._stdout_error = "ACP stdout exceeded the stream limit"
                    self._fail_pending(self._stdout_error)
                    return
                if not line:
                    self._stdout_closed = True
                    if not self._closed:
                        self._stdout_error = "ACP process closed stdout"
                        self._fail_pending(self._stdout_error)
                    break
                try:
                    message = json.loads(line.decode())
                except json.JSONDecodeError:
                    continue
                except UnicodeDecodeError:
                    self._fail_reader("ACP reader failed")
                    return
                if message.get("method") == "session/update":
                    await self._updates.put((message.get("params") or {}).get("update") or {})
                    continue
                if message.get("method") and "id" in message:
                    await self._handle_client_request(message)
                    continue
                req_id = message.get("id")
                fut = self._pending.pop(req_id, None) if isinstance(req_id, int) else None
                if fut and not fut.done():
                    fut.set_result(message)
        except asyncio.CancelledError:
            raise
        except CursorAcpError:
            raise
        except Exception as exc:
            logger.warning("ACP reader failed: %s", type(exc).__name__)
            self._fail_reader("ACP reader failed")
            return

    async def _drain_stderr(self) -> None:
        if not self._proc or not self._proc.stderr:
            return
        try:
            while not self._closed:
                line = await self._proc.stderr.readline()
                if not line:
                    break
        except asyncio.CancelledError:
            raise
        except (asyncio.LimitOverrunError, ValueError):
            # Keep draining so a full stderr PIPE cannot block the ACP process.
            if self._proc.stderr:
                try:
                    await self._proc.stderr.read()
                except Exception:
                    return

    async def _handle_client_request(self, message: dict) -> None:
        method = message.get("method")
        req_id = message.get("id")
        if method == "session/request_permission":
            params = message.get("params") or {}
            tool = params.get("toolCall") or {}
            title = str(tool.get("title") or "")
            allow = title.startswith("winkterm:")
            option = "allow-once" if allow else "reject-once"
            await self._send({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {"outcome": {"outcome": "selected", "optionId": option}},
            })
            return
        await self._send({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": {"code": -32601, "message": "WinkTerm does not expose this ACP client method"},
        })

    def _events_from_update(self, update: dict) -> list[dict]:
        kind = update.get("sessionUpdate")
        content = update.get("content") if isinstance(update.get("content"), dict) else {}
        text = str(content.get("text") or "")
        if kind == "agent_message_chunk" and text:
            return [{"type": "token", "content": text}]
        if kind == "agent_thought_chunk" and text:
            return [{"type": "thinking", "content": text}]
        if kind in {"tool_call", "tool_call_update"}:
            return self._tool_events_from_update(update)
        return []

    def _tool_events_from_update(self, update: dict) -> list[dict]:
        call_id = str(update.get("toolCallId") or "")
        state = self._tool_calls.setdefault(call_id, {"name": "", "args": {}, "started": False})
        raw = update.get("rawInput") if isinstance(update.get("rawInput"), dict) else {}
        extracted_args = _tool_args_from_raw_input(raw)
        if extracted_args:
            state["args"] = extracted_args
        title = str(update.get("title") or "")
        tool_name = str(raw.get("toolName") or "")
        # Freeze the emitted name so later titles cannot desync tool_start/tool_end.
        if not state["started"]:
            if tool_name:
                state["name"] = tool_name
            elif not state["name"] and title.strip() not in _GENERIC_TOOL_TITLES:
                state["name"] = title
        completed = update.get("status") == "completed"
        ready = bool(state["name"]) and (
            bool(tool_name) or bool(state["args"]) or completed
        )
        events: list[dict] = []
        if not state["started"] and ready:
            state["started"] = True
            events.append({"type": "tool_start", "tool": state["name"], "args": state["args"]})
        if completed:
            events.append({
                "type": "tool_end",
                "tool": state["name"] or "tool",
                "result": str(update.get("rawOutput") or ""),
            })
        return events

    def _fail_pending(self, message: str) -> None:
        err = CursorAcpError(message)
        for fut in self._pending.values():
            if not fut.done():
                fut.set_exception(err)
        self._pending.clear()

    def _fail_reader(self, message: str) -> None:
        self._stdout_closed = True
        self._stdout_error = message
        if not self._closed:
            self._fail_pending(message)

    async def _take_getter_update(self, getter: asyncio.Task | None) -> dict | None:
        if getter is None:
            return None
        if getter.done():
            if getter.cancelled():
                return None
            try:
                return getter.result()
            except asyncio.CancelledError:
                _reraise_if_caller_cancelling()
                return None
        getter.cancel()
        try:
            return await getter
        except asyncio.CancelledError:
            _reraise_if_caller_cancelling()
            return None

    async def _cancel_task(self, task: asyncio.Task | None) -> None:
        if task is None:
            return
        if not task.done():
            task.cancel()
        # Keep waiting if the caller is cancelled so later cleanup still runs.
        while not task.done():
            try:
                await asyncio.shield(task)
            except asyncio.CancelledError:
                continue
            except Exception as exc:
                logger.warning("ACP background task failed: %s", type(exc).__name__)
                return
        try:
            await task
        except asyncio.CancelledError:
            pass
        except Exception as exc:
            # close() must finish even if a background task failed.
            logger.warning("ACP background task failed: %s", type(exc).__name__)


def _reraise_if_caller_cancelling() -> None:
    current = asyncio.current_task()
    if current is not None and current.cancelling():
        raise asyncio.CancelledError


def _tool_args_from_raw_input(raw: dict) -> dict:
    """Return MCP nested args, or builtin rawInput such as path/command."""
    if isinstance(raw.get("args"), dict):
        return raw.get("args") or {}
    skip = {"providerIdentifier", "toolName", "args"}
    return {key: value for key, value in raw.items() if key not in skip}
