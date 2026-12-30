"""Cursor provider: CLI login status, ACP stream, and workspace policy."""

from __future__ import annotations

import asyncio
import json
import logging
from collections.abc import AsyncIterator, Callable, Sequence
from pathlib import Path

from backend.agent.cursor_cli import (
    cursor_cli_status,
    cursor_cli_version,
    find_cursor_cli,
    list_cursor_cli_models,
)
from backend.config import UserConfig, _ensure_config_dir

logger = logging.getLogger("agent.cursor")

WINKTERM_HOME = Path.home() / ".winkterm"
CURSOR_WORKSPACE = WINKTERM_HOME / "cursor-workspace"


class CursorProviderError(Exception):
    """Raised when Cursor cannot start or complete a request."""


CURSOR_WORKSPACE_POLICY = {
    "permissions": {
        "allow": ["Mcp(winkterm:*)"],
        "deny": ["Shell(*)", "Read(**)", "Write(**)", "WebFetch(*)", "WebSearch(*)", "Mcp(*)"],
    }
}


def require_cursor_model(model: str | None = None) -> str:
    selected = (model or UserConfig.load().get("selected_model") or "").strip()
    if not selected:
        raise CursorProviderError("Cursor model is missing. Choose a model in settings.")
    return selected


def require_cursor_login() -> str:
    """Return the CLI path when Cursor is installed and logged in."""
    binary = find_cursor_cli()
    if not binary:
        raise CursorProviderError("Cursor CLI is missing. Install agent / cursor-agent first.")
    status = cursor_cli_status(binary)
    if not status.get("logged_in"):
        raise CursorProviderError("Cursor CLI login is required. Log in from AI connection settings.")
    return binary


def cursor_status() -> dict:
    """Return CLI install and login state. Saved API keys are ignored."""
    binary = find_cursor_cli()
    version = cursor_cli_version(binary) if binary else ""
    login = cursor_cli_status(binary) if binary else {
        "logged_in": False,
        "message": "Cursor CLI is missing",
    }
    return {
        "installed": bool(binary),
        "cli_path": binary or "",
        "cli_version": version,
        "logged_in": bool(binary and login.get("logged_in")),
        "message": login.get("message") or "",
        "login": {"active": False, "auth_url": "", "state": "idle", "message": ""},
    }


def clear_cursor_api_key() -> dict:
    """Compatibility logout until Task 6. Public status follows CLI login."""
    config = UserConfig.load()
    if config.get("cursor_api_key"):
        config["cursor_api_key"] = ""
        UserConfig.save(config)
    return cursor_status()


def map_acp_model_value(selected: str, options: list[dict]) -> str:
    """Map a CLI catalog id onto an ACP model config value."""
    values = [str(item.get("value") or "") for item in options if isinstance(item, dict)]
    if selected in values:
        return selected
    if selected in {"auto", "default"}:
        for value in values:
            if value == "default[]" or value.startswith("default["):
                return value
    prefix = f"{selected}["
    matches = [value for value in values if value.startswith(prefix)]
    if len(matches) == 1:
        return matches[0]
    if matches:
        return matches[0]
    raise CursorProviderError(f"Cursor model is not available in the ACP session: {selected}")


def ensure_cursor_workspace_policy(workspace: str) -> str:
    """Write project deny rules so Cursor builtin tools cannot touch this workspace."""
    root = Path(workspace)
    config_dir = root / ".cursor"
    config_dir.mkdir(parents=True, exist_ok=True)
    path = config_dir / "cli.json"
    path.write_text(json.dumps(CURSOR_WORKSPACE_POLICY, indent=2) + "\n", encoding="utf-8")
    return str(root)


def _cursor_project_dir(workspace: str) -> Path:
    """Return the CLI project dir that stores mcp-disabled.json for this workspace."""
    resolved = str(Path(workspace).expanduser().resolve())
    sanitized = "".join(ch if ch.isalnum() else "-" for ch in resolved)
    while "--" in sanitized:
        sanitized = sanitized.replace("--", "-")
    sanitized = sanitized.strip("-")
    return Path.home() / ".cursor" / "projects" / sanitized


def ensure_cursor_workspace_user_mcp_disabled(workspace: str) -> str:
    """Disable current user MCP servers only for this WinkTerm workspace."""
    mcp_path = Path.home() / ".cursor" / "mcp.json"
    names: list[str] = []
    if mcp_path.exists():
        data = json.loads(mcp_path.read_text(encoding="utf-8"))
        servers = data.get("mcpServers") if isinstance(data, dict) else None
        if isinstance(servers, dict):
            names = sorted(str(name) for name in servers)
    project_dir = _cursor_project_dir(workspace)
    project_dir.mkdir(parents=True, exist_ok=True)
    path = project_dir / "mcp-disabled.json"
    path.write_text(json.dumps(names, indent=2) + "\n", encoding="utf-8")
    return str(path)


def _workspace_dir() -> str:
    _ensure_config_dir()
    CURSOR_WORKSPACE.mkdir(parents=True, exist_ok=True)
    return str(CURSOR_WORKSPACE)


def _history_prompt(messages: Sequence) -> str:
    lines: list[str] = []
    for message in messages:
        role = getattr(message, "type", "") or getattr(message, "role", "")
        content = getattr(message, "content", "")
        if isinstance(content, list):
            content = "".join(
                part.get("text", "") if isinstance(part, dict) else str(part)
                for part in content
            )
        text = str(content or "").strip()
        if not text or role == "system":
            continue
        label = "USER" if role in {"human", "user"} else "ASSISTANT"
        lines.append(f"{label}: {text}")
    return "\n\n".join(lines)


async def discover_cursor_models() -> dict:
    """Return the local CLI catalog. Do not fall back to the SDK."""
    binary = await asyncio.to_thread(find_cursor_cli)
    if not binary:
        return {
            "models": [],
            "error": "Cursor CLI is missing. Install agent / cursor-agent first.",
            "source": "unavailable",
        }
    status = await asyncio.to_thread(cursor_cli_status, binary)
    if not status.get("logged_in"):
        return {
            "models": [],
            "error": "Cursor CLI login is required. Log in from AI connection settings.",
            "source": "unavailable",
        }
    try:
        models = await asyncio.to_thread(list_cursor_cli_models, binary)
    except Exception as exc:
        logger.warning("Cursor CLI catalog failed: %s", exc)
        return {"models": [], "error": str(exc), "source": "unavailable"}
    if not models:
        return {
            "models": [],
            "error": "Cursor CLI catalog unavailable",
            "source": "unavailable",
        }
    return {"models": models, "source": "cli"}


async def stream_cursor_turn(
    *,
    instructions: str,
    messages: Sequence,
    model: str,
    tools: Sequence,
    ask_mode: bool = False,
    approval_emit=None,
    stop_check: Callable[[], bool] | None = None,
) -> AsyncIterator[dict]:
    """Run one Cursor ACP turn and yield token / tool events."""
    from backend.agent.cursor_acp import CursorAcpClient, CursorAcpError
    from backend.agent.cursor_mcp import start_cursor_mcp

    binary = await asyncio.to_thread(require_cursor_login)
    model_name = require_cursor_model(model)
    workspace = _workspace_dir()
    ensure_cursor_workspace_policy(workspace)
    ensure_cursor_workspace_user_mcp_disabled(workspace)
    queue: asyncio.Queue[dict | None] = asyncio.Queue()

    async def on_event(event: dict) -> None:
        await queue.put(event)

    async def runner() -> None:
        client = CursorAcpClient()
        mcp_handle = None
        session_id = ""
        try:
            mcp_servers = []
            if tools:
                mcp_handle = await start_cursor_mcp(
                    tools,
                    ask_mode=ask_mode,
                    approval_emit=approval_emit,
                    on_event=on_event,
                )
                mcp_servers = [{
                    "type": "http",
                    "name": "winkterm",
                    "url": mcp_handle.url,
                    "headers": [],
                }]
            await client.start(binary, workspace)
            await client.initialize()
            await client.authenticate()
            session = await client.new_session(mcp_servers)
            session_id = str(session.get("sessionId") or "")
            model_options = []
            for item in session.get("configOptions") or []:
                if isinstance(item, dict) and item.get("id") == "model":
                    model_options = item.get("options") or []
            await client.set_mode(session_id, "ask" if ask_mode else "agent")
            await client.set_model(session_id, map_acp_model_value(model_name, model_options))
            prompt = (instructions or "").strip()
            history = _history_prompt(messages)
            if history:
                prompt = f"{prompt}\n\n{history}" if prompt else history
            prompt = prompt or "Continue."
            prompt_iter = client.prompt(session_id, prompt).__aiter__()

            async def _stop_or_halt() -> bool:
                if stop_check and stop_check():
                    return True
                return bool(mcp_handle and mcp_handle.halt_event.is_set())

            async def _wait_stop_or_halt() -> None:
                halt_wait = None
                if mcp_handle is not None:
                    halt_wait = asyncio.create_task(mcp_handle.halt_event.wait())
                try:
                    while True:
                        if stop_check and stop_check():
                            return
                        if halt_wait is not None and halt_wait.done():
                            return
                        await asyncio.sleep(0.05)
                finally:
                    if halt_wait is not None and not halt_wait.done():
                        halt_wait.cancel()

            while True:
                if await _stop_or_halt():
                    await client.cancel(session_id)
                    break
                next_event = asyncio.create_task(prompt_iter.__anext__())
                stop_watch = asyncio.create_task(_wait_stop_or_halt())
                done, _pending = await asyncio.wait(
                    {next_event, stop_watch},
                    return_when=asyncio.FIRST_COMPLETED,
                )
                if stop_watch in done:
                    next_event.cancel()
                    try:
                        await next_event
                    except (asyncio.CancelledError, StopAsyncIteration, Exception):
                        pass
                    if not stop_watch.cancelled():
                        try:
                            await stop_watch
                        except (asyncio.CancelledError, Exception):
                            pass
                    await client.cancel(session_id)
                    break
                stop_watch.cancel()
                try:
                    await stop_watch
                except (asyncio.CancelledError, Exception):
                    pass
                try:
                    event = next_event.result()
                except StopAsyncIteration:
                    break
                # Sidebar tool cards come from MCP on_event, which has the real
                # LangChain name, args, approval skip, and execution result.
                if event.get("type") in {"tool_start", "tool_end"}:
                    continue
                await queue.put(event)
        except asyncio.CancelledError:
            raise
        except (CursorProviderError, CursorAcpError, Exception) as exc:
            logger.exception("Cursor turn failed")
            await queue.put({"type": "error", "message": str(exc)})
        finally:
            current = asyncio.current_task()
            caller_cancelled = bool(current is not None and current.cancelling())

            async def _cleanup() -> None:
                if session_id:
                    try:
                        await client.cancel(session_id)
                    except Exception:
                        pass
                try:
                    await client.close()
                except asyncio.CancelledError:
                    # CursorAcpClient.close() re-raises if the caller is cancelling.
                    pass
                except Exception:
                    logger.exception("Cursor ACP close failed")
                if mcp_handle:
                    try:
                        await mcp_handle.close()
                    except Exception:
                        logger.exception("Cursor MCP close failed")
                await queue.put(None)

            # Run cleanup on a fresh task so runner cancellation cannot skip close().
            cleanup_task = asyncio.create_task(_cleanup())
            while not cleanup_task.done():
                try:
                    await asyncio.shield(cleanup_task)
                except asyncio.CancelledError:
                    caller_cancelled = True
            if caller_cancelled:
                raise asyncio.CancelledError

    task = asyncio.create_task(runner())
    try:
        while True:
            event = await queue.get()
            if event is None:
                break
            yield event
    finally:
        current = asyncio.current_task()
        caller_cancelled = bool(current is not None and current.cancelling())
        if not task.done():
            task.cancel()
        while not task.done():
            try:
                await asyncio.shield(task)
            except asyncio.CancelledError:
                # Runner cancellation raises here even when the consumer is not cancelled.
                if current is not None and current.cancelling():
                    caller_cancelled = True
                if task.done():
                    break
                continue
            except Exception:
                break
        if caller_cancelled:
            raise asyncio.CancelledError


async def run_cursor_prompt(prompt: str, *, model: str | None = None) -> str:
    """Run a tool-less Cursor prompt and return the final text."""
    collected = ""
    async for event in stream_cursor_turn(
        instructions="Reply with exactly the requested text.",
        messages=[type("Msg", (), {"type": "human", "content": prompt})()],
        model=require_cursor_model(model),
        tools=[],
    ):
        if event.get("type") == "token":
            collected += str(event.get("content") or "")
        elif event.get("type") == "error":
            raise CursorProviderError(str(event.get("message") or "Cursor run failed"))
    return collected
