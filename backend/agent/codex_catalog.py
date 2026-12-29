"""Discover model metadata using the installed Codex app-server, without inference."""
from __future__ import annotations

import asyncio
import json
import os
import shutil
from pathlib import Path

from backend.agent.codex_provider import is_codex_model_allowed
from backend.agent.codex_reasoning import effort_ids

CATALOG_TIMEOUT = 15
MAX_MODELS = 500
MAX_CACHE_BYTES = 8 * 1024 * 1024


def _find_cli() -> str | None:
    # GUI applications on macOS do not inherit the interactive shell PATH.
    directories = [*(d for d in os.get_exec_path() if os.path.isabs(d)), "/opt/homebrew/bin", "/usr/local/bin",
                   str(Path.home() / ".local" / "bin"), str(Path.home() / ".cargo" / "bin")]
    if os.name == "nt":
        directories.append(str(Path(os.environ.get("APPDATA", "")) / "npm"))
    return shutil.which("codex", path=os.pathsep.join(directories))


def _visible_models(items: list, *, cache: bool) -> list[dict]:
    result = {}
    for item in items[:MAX_MODELS]:
        if not isinstance(item, dict):
            continue
        visible = item.get("visibility") == "list" if cache else item.get("hidden") is False
        model = item.get("slug" if cache else "model")
        if not visible or not isinstance(model, str) or not is_codex_model_allowed(model):
            continue
        name = item.get("display_name" if cache else "displayName")
        entry = {"id": model, "name": name if isinstance(name, str) and name else model, "provider": "codex"}
        default = item.get("default_reasoning_level" if cache else "defaultReasoningEffort")
        if not isinstance(default, str):
            default = item.get("defaultReasoningEffort") or item.get("default_reasoning_level")
        supported = effort_ids(
            item.get("supported_reasoning_levels" if cache else "supportedReasoningEfforts")
            or item.get("supportedReasoningEfforts")
            or item.get("supported_reasoning_levels")
        )
        updates = item.get("supports_reasoning_effort_updates")
        if updates is None:
            updates = item.get("supportsReasoningEffortUpdates")
        multi = item.get("multi_agent_reasoning_effort") or item.get("multiAgentReasoningEffort")
        if isinstance(default, str) and default:
            entry["default_reasoning_level"] = default
        if supported:
            entry["supported_reasoning_levels"] = supported
        if isinstance(updates, bool):
            entry["supports_reasoning_effort_updates"] = updates
        if isinstance(multi, str) and multi:
            entry["multi_agent_reasoning_effort"] = multi
        result.setdefault(model, entry)
    return list(result.values())


async def _cli_models(binary: str) -> list[dict]:
    process = await asyncio.create_subprocess_exec(
        binary, "app-server", "--stdio", stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL,
        limit=MAX_CACHE_BYTES,
    )

    async def request(message: dict) -> dict:
        assert process.stdin is not None and process.stdout is not None
        process.stdin.write((json.dumps({"jsonrpc": "2.0", **message}) + "\n").encode())
        await process.stdin.drain()
        if "id" not in message:
            return {}
        while line := await process.stdout.readline():
            try:
                reply = json.loads(line)
            except ValueError:
                continue
            if isinstance(reply, dict) and reply.get("id") == message["id"]:
                if "error" in reply or not isinstance(reply.get("result"), dict):
                    raise ValueError("Codex model catalog request failed")
                return reply["result"]
        raise ValueError("Codex app-server exited")

    try:
        async with asyncio.timeout(CATALOG_TIMEOUT):
            await request({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "winkterm", "version": "0.4.0"}}})
            await request({"method": "initialized"})
            cursor = None
            seen = set()
            items = []
            for i in range(10):
                params = {"includeHidden": False, "limit": 100, "modelProvider": "openai"}
                if cursor:
                    params["cursor"] = cursor
                page = await request({"id": i + 2, "method": "model/list", "params": params})
                if not isinstance(page.get("data"), list):
                    raise ValueError("Invalid model catalog")
                items.extend(page["data"])
                cursor = page.get("nextCursor")
                if not cursor:
                    return _visible_models(items, cache=False)
                if not isinstance(cursor, str) or cursor in seen or len(items) >= MAX_MODELS:
                    raise ValueError("Incomplete model catalog")
                seen.add(cursor)
            raise ValueError("Too many catalog pages")
    finally:
        if process.returncode is None:
            try:
                process.terminate()
            except ProcessLookupError:
                pass
            try:
                await asyncio.wait_for(process.wait(), timeout=2)
            except asyncio.TimeoutError:
                process.kill()
                await process.wait()


def _cache_reasoning_extras() -> dict[str, dict]:
    home = Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex")
    path = home / "models_cache.json"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    extras = {}
    for item in data.get("models") or []:
        if not isinstance(item, dict):
            continue
        slug = item.get("slug")
        if not isinstance(slug, str):
            continue
        extra = {}
        updates = item.get("supports_reasoning_effort_updates")
        multi = item.get("multi_agent_reasoning_effort")
        if isinstance(updates, bool):
            extra["supports_reasoning_effort_updates"] = updates
        if isinstance(multi, str) and multi:
            extra["multi_agent_reasoning_effort"] = multi
        if extra:
            extras[slug] = extra
    return extras


def _overlay_cache_reasoning(models: list[dict]) -> list[dict]:
    # The app-server catalog currently omits some cache-only reasoning fields.
    extras = _cache_reasoning_extras()
    if not extras:
        return models
    for model in models:
        extra = extras.get(model.get("id"))
        if not extra:
            continue
        for key, value in extra.items():
            model.setdefault(key, value)
    return models


def _cached_catalog() -> dict:
    home = Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex")
    path = home / "models_cache.json"
    try:
        with path.open("rb") as stream:
            raw = stream.read(MAX_CACHE_BYTES + 1)
        if len(raw) > MAX_CACHE_BYTES:
            return {}
        data = json.loads(raw)
        if not isinstance(data, dict) or not isinstance(data.get("models"), list):
            return {}
        models = _visible_models(data["models"], cache=True)
        fetched_at = data.get("fetched_at")
        return {"models": models, "source": "cache", "fetched_at": fetched_at if isinstance(fetched_at, str) else None}
    except (OSError, ValueError):
        return {}


async def discover_codex_models() -> dict:
    binary = _find_cli()
    if binary:
        try:
            models = await _cli_models(binary)
            if models:
                return {"models": _overlay_cache_reasoning(models), "source": "cli"}
        except (OSError, ValueError, NotImplementedError, asyncio.TimeoutError):
            pass
    cached = _cached_catalog()
    if cached.get("models"):
        return cached
    # Existing configured models remain intact; don't report presets as discovery.
    return {"models": [], "source": "unavailable"}
