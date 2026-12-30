"""In-process loopback MCP server for Cursor ACP sessions."""

from __future__ import annotations

import asyncio
import contextlib
import json
import logging
import socket
from collections.abc import Awaitable, Callable, Sequence
from typing import Any

import uvicorn
from mcp.server import MCPServer

from backend.agent.core.approval import request_approval
from backend.agent.mcp_manager import get_mcp_manager

logger = logging.getLogger("agent.cursor.mcp")

ToolEventCallback = Callable[[dict], Awaitable[None]]


def tool_summaries(tools: Sequence) -> list[dict]:
    rows = []
    for tool in tools:
        rows.append({
            "name": tool.name,
            "description": getattr(tool, "description", "") or tool.name,
        })
    return rows


_JSON_TYPES = {
    "string": str,
    "boolean": bool,
    "integer": int,
    "number": float,
    "array": list,
    "object": dict,
}


def _tool_schema(tool) -> dict:
    from backend.agent.core.builder import _codex_tool_schema

    schema = _codex_tool_schema(tool)
    return schema.get("parameters") or {"type": "object", "properties": {}}


def _property_schema(prop: Any) -> dict:
    if not isinstance(prop, dict):
        return {}
    options = prop.get("anyOf") or prop.get("oneOf")
    if isinstance(options, list):
        non_null = [
            item for item in options
            if isinstance(item, dict) and item.get("type") != "null"
        ]
        if len(non_null) == 1:
            merged = dict(non_null[0])
            if "default" in prop:
                merged["default"] = prop["default"]
            return merged
    return prop


def _schema_allows_null(prop: Any) -> bool:
    if not isinstance(prop, dict):
        return False
    type_name = prop.get("type")
    if type_name == "null" or (isinstance(type_name, list) and "null" in type_name):
        return True
    for key in ("anyOf", "oneOf"):
        options = prop.get(key) or []
        if any(isinstance(item, dict) and item.get("type") == "null" for item in options):
            return True
    return False


def _property_python_type(prop: Any):
    schema = _property_schema(prop)
    type_name = schema.get("type")
    if isinstance(type_name, list):
        type_name = next((item for item in type_name if item != "null"), None)
    return _JSON_TYPES.get(type_name, Any)


def normalize_tool_args(tool, args: dict | None) -> dict:
    """Drop null optional values that LangChain schemas do not accept."""
    schema = _tool_schema(tool)
    properties = schema.get("properties") or {}
    required = set(schema.get("required") or [])
    cleaned = {}
    for key, value in (args or {}).items():
        prop = properties.get(key)
        if (
            value is None
            and key not in required
            and prop is not None
            and not _schema_allows_null(prop)
        ):
            continue
        cleaned[key] = value
    return cleaned


def _stringify(result: Any) -> str:
    if isinstance(result, str):
        text = result
    else:
        try:
            text = json.dumps(result, ensure_ascii=False, default=str)
        except Exception:
            text = str(result)
    if len(text) > 5000:
        return text[:5000] + "...(truncated)"
    return text


async def wrap_tool_call(
    tool,
    args: dict,
    *,
    ask_mode: bool,
    approval_emit,
    halt_event: asyncio.Event,
    on_event: ToolEventCallback | None,
) -> str:
    name = tool.name
    tool_args = normalize_tool_args(tool, args if isinstance(args, dict) else {})
    if on_event:
        await on_event({"type": "tool_start", "tool": name, "args": tool_args})
    approved = True
    needs_approval = ask_mode or get_mcp_manager().requires_approval(name)
    if needs_approval:
        if approval_emit is None:
            result = "This tool requires user approval, but no approval channel is available."
            if on_event:
                await on_event({"type": "tool_end", "tool": name, "result": result})
            return result
        approved = await request_approval(approval_emit, name, tool_args)
    if not approved:
        result = "Skipped: the user denied this tool call."
        if on_event:
            await on_event({"type": "tool_end", "tool": name, "result": result})
        return result
    try:
        raw = await tool.ainvoke(tool_args)
    except Exception as exc:
        logger.exception("Cursor MCP tool failed: %s", name)
        raw = f"Tool execution error: {exc}"
    halt = False
    if isinstance(raw, dict) and raw.get("_halt_for_user"):
        raw = dict(raw)
        raw.pop("_halt_for_user", None)
        halt = True
    if name == "write_command" or tool_args.get("halt_for_user"):
        halt = True
    text = _stringify(raw)
    if on_event:
        await on_event({"type": "tool_end", "tool": name, "result": text})
    if halt:
        halt_event.set()
    return text


def _make_handler(tool, *, ask_mode, approval_emit, halt_event, on_event):
    """Build an MCP tool function whose signature matches the LangChain schema."""
    import inspect

    schema = _tool_schema(tool)
    properties = schema.get("properties") or {}
    required = set(schema.get("required") or [])
    params = []
    annotations = {}
    for key, prop in properties.items():
        annotation = _property_python_type(prop)
        annotations[key] = annotation
        if key in required:
            default = inspect.Parameter.empty
        elif isinstance(prop, dict) and "default" in prop:
            default = prop["default"]
        else:
            default = None
        params.append(
            inspect.Parameter(
                key,
                inspect.Parameter.KEYWORD_ONLY,
                default=default,
                annotation=annotation,
            )
        )

    async def handler(**kwargs):
        return await wrap_tool_call(
            tool,
            kwargs,
            ask_mode=ask_mode,
            approval_emit=approval_emit,
            halt_event=halt_event,
            on_event=on_event,
        )

    handler.__name__ = tool.name
    handler.__doc__ = getattr(tool, "description", "") or tool.name
    handler.__signature__ = inspect.Signature(params)
    handler.__annotations__ = annotations
    handler.__annotations__["return"] = str
    return handler


class CursorMcpHandle:
    def __init__(self, url: str, halt_event: asyncio.Event, closer: Callable[[], Awaitable[None]]):
        self.url = url
        self.halt_event = halt_event
        self._closer = closer

    async def close(self) -> None:
        await self._closer()


def _free_port() -> int:
    sock = socket.socket()
    sock.bind(("127.0.0.1", 0))
    port = int(sock.getsockname()[1])
    sock.close()
    return port


async def start_cursor_mcp(
    tools: Sequence,
    *,
    ask_mode: bool = False,
    approval_emit=None,
    on_event: ToolEventCallback | None = None,
) -> CursorMcpHandle:
    halt_event = asyncio.Event()
    mcp = MCPServer("winkterm")

    for tool in tools:
        mcp.add_tool(
            _make_handler(
                tool,
                ask_mode=ask_mode,
                approval_emit=approval_emit,
                halt_event=halt_event,
                on_event=on_event,
            ),
            name=tool.name,
            description=getattr(tool, "description", "") or tool.name,
        )

    port = _free_port()
    app = mcp.streamable_http_app()
    config = uvicorn.Config(app, host="127.0.0.1", port=port, log_level="warning")
    server = uvicorn.Server(config)
    # Nested serve() must not replace the backend process SIGINT/SIGTERM handlers.
    server.capture_signals = contextlib.nullcontext
    task = asyncio.create_task(server.serve())

    async def _wait_ready() -> None:
        for _ in range(50):
            if server.started:
                return
            await asyncio.sleep(0.05)
        raise RuntimeError("WinkTerm MCP server failed to start")

    async def _close() -> None:
        server.should_exit = True
        try:
            await asyncio.wait_for(task, timeout=5)
        except Exception:
            task.cancel()
            try:
                await task
            except (asyncio.CancelledError, Exception):
                pass

    async def _close_despite_cancel() -> None:
        close_task = asyncio.create_task(_close())
        while not close_task.done():
            try:
                await asyncio.shield(close_task)
            except asyncio.CancelledError:
                continue

    try:
        await _wait_ready()
    except BaseException as exc:
        # stream_cursor_turn never receives a handle if startup fails or is cancelled.
        if isinstance(exc, asyncio.CancelledError):
            await _close_despite_cancel()
        else:
            await _close()
        raise

    return CursorMcpHandle(f"http://127.0.0.1:{port}/mcp", halt_event, _close)
