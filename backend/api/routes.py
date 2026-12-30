from __future__ import annotations

import asyncio
import html
import logging
import os
import platform
import re
import subprocess
import threading
import time
import uuid
from urllib.parse import urlsplit
import webbrowser
import httpx
from dataclasses import asdict
from datetime import datetime
from pathlib import Path
from typing import Any, Literal, Optional

logger = logging.getLogger("routes")

import json
from fastapi import APIRouter, HTTPException, Request
from fastapi.responses import HTMLResponse, Response, StreamingResponse
from pydantic import BaseModel
from langchain_core.messages import HumanMessage, SystemMessage
from langchain_openai import ChatOpenAI
from langchain_anthropic import ChatAnthropic

from backend.agent.codex_provider import (
    CodexProviderError,
    codex_login,
    codex_logout,
    codex_status,
    complete_codex_oauth_callback,
    is_codex_model_allowed,
    normalize_codex_model,
    run_codex,
    start_codex_oauth,
    validate_codex_authorization,
    validate_codex_model,
)
from backend.agent.codex_catalog import discover_codex_models
from backend.agent.codex_reasoning import (
    KNOWN_REASONING_EFFORTS,
    enrich_models_with_reasoning,
    resolve_codex_reasoning_effort,
)
from backend.agent.cursor_cli import (
    cancel_cursor_login,
    cursor_cli_logout,
    cursor_cli_status,  # re-exported for settings tests to monkeypatch
    cursor_login_snapshot,
    find_cursor_cli,
    start_cursor_login,
)
from backend.agent.cursor_provider import (
    CursorProviderError,
    cursor_status,
    discover_cursor_models,
    run_cursor_prompt,
)
from backend.agent.factory import AgentFactory
from backend.agent.graph import get_graph
from backend.agent.mcp_manager import McpServerStatus, get_mcp_manager
from backend.agent.mcp_oauth import OAUTH_CALLBACK_PATH, McpOAuth
from backend.agent.mcp_store import (
    McpServerConfig,
    McpStoreCorruptError,
    McpStoreError,
    get_mcp_store,
)
from backend.agent.skills import SkillRecord, get_skill_store
from backend.agent.tools.terminal_legacy import get_terminal_context_raw
from backend.config import UserConfig, AgentDocs, settings

router = APIRouter()
APP_VERSION = "0.4.0"
GITHUB_RELEASES_API = "https://api.github.com/repos/Cznorth/winkterm/releases/latest"
_update_jobs: dict[str, dict[str, Any]] = {}

# In-memory analysis history (should be persisted to a database in production)
_analysis_history: list[dict[str, Any]] = []


class AnalyzeRequest(BaseModel):
    message: str
    terminal_context: str = ""


class AnalyzeResponse(BaseModel):
    result: str
    timestamp: str


# === Settings ===
class ModelInfo(BaseModel):
    id: str
    name: str = ""
    provider: str = ""
    default_reasoning_level: Optional[str] = None
    supported_reasoning_levels: Optional[list[str]] = None
    supports_reasoning_effort_updates: Optional[bool] = None
    multi_agent_reasoning_effort: Optional[str] = None


class SettingsModel(BaseModel):
    # All fields optional: only update fields explicitly provided in the request,
    # so partial saves (e.g. language only) do not clear other fields
    api_format: Optional[Literal["openai", "anthropic", "codex", "cursor"]] = None
    base_url: Optional[str] = None
    api_key: Optional[str] = None
    cursor_api_key: Optional[str] = None
    models: Optional[list[ModelInfo]] = None
    selected_model: Optional[str] = None
    language: Optional[str] = None
    theme: Optional[str] = None
    terminal_font_family: Optional[str] = None
    terminal_font_size: Optional[int] = None
    agent_api_token: Optional[str] = None
    web_access_key: Optional[str] = None
    codex_client_version: Optional[str] = None
    reasoning_effort: Optional[str] = None


class ModelsRequest(BaseModel):
    base_url: str
    api_key: str
    api_format: Literal["openai", "anthropic", "codex", "cursor"]
    cursor_api_key: str = ""


class StreamTestRequest(BaseModel):
    base_url: str
    api_key: str
    api_format: Literal["openai", "anthropic", "codex", "cursor"]
    cursor_api_key: str = ""
    model: str = ""


def _parse_version(version: str) -> tuple[int, ...]:
    parts = re.findall(r"\d+", version.lstrip("v"))
    return tuple(int(part) for part in parts[:3]) if parts else (0,)


def _platform_asset_name() -> str | None:
    system = platform.system().lower()
    machine = platform.machine().lower()
    if system == "darwin":
        return "WinkTerm-macOS-arm64.dmg" if "arm" in machine or "aarch64" in machine else "WinkTerm-macOS-x64.dmg"
    if system == "windows":
        return "WinkTerm-Windows-x64.msi"
    return None


async def _fetch_latest_release() -> dict[str, Any]:
    async with httpx.AsyncClient(timeout=10.0, follow_redirects=True, trust_env=False) as client:
        resp = await client.get(GITHUB_RELEASES_API, headers={"Accept": "application/vnd.github+json"})
        resp.raise_for_status()
        return resp.json()


def _open_path(path: Path) -> None:
    system = platform.system().lower()
    if system == "darwin":
        subprocess.Popen(["open", str(path)])
    elif system == "windows":
        os.startfile(str(path))  # type: ignore[attr-defined]
    else:
        subprocess.Popen(["xdg-open", str(path)])


def _run_update_download(job_id: str, url: str, target: Path, version: str, total: int) -> None:
    job = _update_jobs[job_id]
    try:
        downloaded = 0
        started_at = time.monotonic()
        with httpx.stream("GET", url, timeout=120.0, follow_redirects=True, trust_env=False) as resp:
            resp.raise_for_status()
            actual_total = int(resp.headers.get("content-length") or total or 0)
            job["total"] = actual_total
            with target.open("wb") as fh:
                for chunk in resp.iter_bytes():
                    if not chunk:
                        continue
                    fh.write(chunk)
                    downloaded += len(chunk)
                    elapsed = max(time.monotonic() - started_at, 0.001)
                    job["downloaded"] = downloaded
                    job["speed"] = round(downloaded / elapsed)
                    job["progress"] = round(downloaded / actual_total * 100) if actual_total else 0
        job.update({
            "status": "opening",
            "downloaded": downloaded,
            "speed": 0,
            "progress": 100,
            "path": str(target),
        })
        _open_path(target)
        job.update({"status": "done", "done": True, "version": version})
    except Exception as e:
        logger.warning("Update download failed: %s", e)
        job.update({"status": "error", "done": True, "error": str(e)})


@router.get("/settings")
async def get_settings() -> dict:
    """Return settings with API keys masked."""
    UserConfig.repair_codex_models_if_needed()
    data = UserConfig.get_masked()
    if data.get("api_format") == "codex":
        data.setdefault("reasoning_effort", "")
        data["models"] = enrich_models_with_reasoning(data.get("models"))
        data["effective_reasoning_effort"] = resolve_codex_reasoning_effort(data.get("selected_model"))
    return data


@router.get("/app/update/check")
async def check_update() -> dict:
    """Check GitHub Releases for a newer WinkTerm build."""
    try:
        release = await _fetch_latest_release()
    except Exception as e:
        logger.warning("Update check failed: %s", e)
        return {
            "current_version": APP_VERSION,
            "latest_version": APP_VERSION,
            "update_available": False,
            "error": str(e),
        }

    tag = str(release.get("tag_name") or "")
    latest_version = tag.lstrip("v") or APP_VERSION
    asset_name = _platform_asset_name()
    assets = release.get("assets") or []
    asset = next((item for item in assets if item.get("name") == asset_name), None)

    return {
        "current_version": APP_VERSION,
        "latest_version": latest_version,
        "update_available": _parse_version(latest_version) > _parse_version(APP_VERSION),
        "release_url": release.get("html_url") or "",
        "release_notes": release.get("body") or "",
        "asset_name": asset_name or "",
        "asset_url": asset.get("browser_download_url") if asset else "",
        "asset_size": asset.get("size") if asset else 0,
        "platform_supported": asset is not None,
    }


@router.post("/app/update/install")
async def install_update(request: Request) -> dict:
    """Start downloading the latest platform package and open it when ready."""
    from backend.api.auth_routes import is_local_request
    if not is_local_request(request):
        raise HTTPException(status_code=403, detail="仅本机桌面客户端可触发安装包打开")

    release = await _fetch_latest_release()
    asset_name = _platform_asset_name()
    if not asset_name:
        raise HTTPException(status_code=400, detail="当前平台暂不支持一键更新")

    assets = release.get("assets") or []
    asset = next((item for item in assets if item.get("name") == asset_name), None)
    if not asset:
        raise HTTPException(status_code=404, detail="未找到适用于当前平台的安装包")

    tag = str(release.get("tag_name") or "latest")
    url = asset.get("browser_download_url")
    if not url:
        raise HTTPException(status_code=404, detail="安装包下载地址不存在")

    downloads = Path.home() / "Downloads"
    downloads.mkdir(parents=True, exist_ok=True)
    target = downloads / f"WinkTerm-{tag}-{asset_name}"

    job_id = uuid.uuid4().hex
    _update_jobs[job_id] = {
        "job_id": job_id,
        "status": "downloading",
        "done": False,
        "version": tag.lstrip("v"),
        "asset_name": asset_name,
        "downloaded": 0,
        "total": int(asset.get("size") or 0),
        "speed": 0,
        "progress": 0,
        "path": str(target),
        "error": "",
    }
    threading.Thread(
        target=_run_update_download,
        args=(job_id, url, target, tag.lstrip("v"), int(asset.get("size") or 0)),
        daemon=True,
    ).start()

    return {
        "success": True,
        "job_id": job_id,
        "version": tag.lstrip("v"),
        "message": "安装包开始下载。",
    }


@router.get("/app/update/install/{job_id}")
async def get_update_install_job(job_id: str) -> dict:
    """Return download progress for an update install job."""
    job = _update_jobs.get(job_id)
    if not job:
        raise HTTPException(status_code=404, detail="更新任务不存在")
    return job


@router.get("/settings/token/reveal")
async def reveal_agent_token(request: Request) -> dict:
    """Return the full agent_api_token for copy on the settings page.
    Auth: localhost allowed; remote requests require a valid X-Access-Key header.
    """
    from backend.api.auth_routes import is_local_request, verify_web_key
    if not is_local_request(request) and not verify_web_key(request.headers.get("X-Access-Key", "")):
        raise HTTPException(status_code=403, detail="需本机访问或有效的 X-Access-Key")
    token = UserConfig.load().get("agent_api_token") or settings.agent_api_token
    if not token:
        raise HTTPException(status_code=404, detail="未配置 agent_api_token")
    return {"token": token}


@router.get("/settings/export")
async def export_settings(request: Request) -> Response:
    """Export the full config file (including plaintext secrets); requires localhost or valid X-Access-Key."""
    from backend.api.auth_routes import is_local_request, verify_web_key
    if not is_local_request(request) and not verify_web_key(request.headers.get("X-Access-Key", "")):
        raise HTTPException(status_code=403, detail="需本机访问或有效的 X-Access-Key")
    config = UserConfig.load()
    content = json.dumps(config, indent=2, ensure_ascii=False)
    return Response(
        content=content,
        media_type="application/json",
        headers={"Content-Disposition": "attachment; filename=winkterm-config.json"},
    )


@router.post("/settings")
async def save_settings(payload: SettingsModel) -> dict:
    """Save settings: only update fields explicitly provided in the request."""
    data = payload.model_dump(exclude_none=True)
    original = UserConfig.load()
    # Masked values (containing ****) or empty strings (left blank when editing) mean unchanged — keep originals
    for secret in ("api_key", "agent_api_token", "web_access_key", "cursor_api_key"):
        if secret not in data:
            continue
        val = data[secret] or ""
        if "****" in val or (val == "" and original.get(secret)):
            data[secret] = original.get(secret, "")
    merged_format = data.get("api_format", original.get("api_format", "openai"))
    if merged_format == "codex":
        selected = data.get("selected_model", original.get("selected_model"))
        if selected and not is_codex_model_allowed(selected) and "selected_model" in data:
            raise HTTPException(status_code=422, detail="Invalid Codex model ID")
        if not is_codex_model_allowed(selected):
            data["selected_model"] = ""
        if "models" in data and data["models"] is not None:
            data["models"] = [
                m for m in data["models"]
                if isinstance(m, dict) and is_codex_model_allowed(m.get("id"))
            ]
    if "reasoning_effort" in data:
        effort = (data.get("reasoning_effort") or "").strip()
        allowed = set(KNOWN_REASONING_EFFORTS)
        for model in data.get("models") or original.get("models") or []:
            if isinstance(model, dict):
                allowed.update(
                    value for value in (model.get("supported_reasoning_levels") or [])
                    if isinstance(value, str)
                )
        if effort and effort not in allowed:
            raise HTTPException(status_code=422, detail="Invalid reasoning effort")
        data["reasoning_effort"] = effort

    UserConfig.merge_save(data)
    return {"success": True}


def _cursor_status_payload() -> dict:
    """Collect CLI status and the live login snapshot. Safe to run in a worker thread."""
    data = cursor_status()
    data["login"] = cursor_login_snapshot()
    if data["login"].get("state") == "done":
        data = cursor_status()
        data["login"] = cursor_login_snapshot()
    return data


@router.get("/cursor/status")
async def get_cursor_status() -> dict:
    """Return Cursor CLI install and login state."""
    return await asyncio.to_thread(_cursor_status_payload)


@router.post("/cursor/login")
async def post_cursor_login() -> dict:
    """Start a local Cursor CLI login, or return the in-flight login job."""
    binary = await asyncio.to_thread(find_cursor_cli)
    if not binary:
        raise HTTPException(status_code=400, detail="Cursor CLI is missing. Install agent / cursor-agent first.")
    snapshot = cursor_login_snapshot()
    if snapshot.get("active"):
        return {
            "auth_url": snapshot.get("auth_url") or "",
            "already_logged_in": False,
            "state": snapshot.get("state") or "pending",
            "login": snapshot,
        }
    try:
        result = await asyncio.to_thread(start_cursor_login, binary)
    except Exception as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    result["login"] = cursor_login_snapshot()
    return result


@router.post("/cursor/logout")
@router.delete("/cursor/api-key")
async def post_cursor_logout() -> dict:
    """Log out the local Cursor CLI. This clears machine login, not a WinkTerm API key."""
    await asyncio.to_thread(cancel_cursor_login)
    binary = await asyncio.to_thread(find_cursor_cli)
    if binary:
        try:
            await asyncio.to_thread(cursor_cli_logout, binary)
        except Exception as exc:
            raise HTTPException(status_code=400, detail=str(exc)) from exc
    data = await asyncio.to_thread(cursor_status)
    data["login"] = cursor_login_snapshot()
    return data


@router.get("/codex/status")
async def get_codex_status() -> dict:
    """Return local Codex CLI install and login state."""
    return codex_status()


@router.post("/codex/status/check")
async def check_codex_status() -> dict:
    """Validate the saved Codex token against the production service."""
    return await validate_codex_authorization()


class CodexLoginRequest(BaseModel):
    device_auth: bool = True


@router.post("/codex/login")
async def post_codex_login(req: CodexLoginRequest) -> dict:
    """Start Codex CLI login. Device auth is friendlier inside desktop webviews."""
    try:
        return codex_login(device_auth=req.device_auth)
    except CodexProviderError as e:
        raise HTTPException(status_code=400, detail=str(e)) from e


@router.post("/codex/logout")
@router.delete("/codex/logout")
async def post_codex_logout() -> dict:
    """Remove WinkTerm's local Codex OAuth credentials."""
    try:
        return codex_logout()
    except CodexProviderError as e:
        raise HTTPException(status_code=400, detail=str(e)) from e


class CodexOAuthStartRequest(BaseModel):
    open_browser: bool = False


@router.post("/codex/oauth/start")
async def post_codex_oauth_start(req: CodexOAuthStartRequest) -> dict:
    """Start a direct OpenAI/Codex OAuth authorization-code flow."""
    try:
        return start_codex_oauth(open_browser=req.open_browser)
    except CodexProviderError as e:
        raise HTTPException(status_code=400, detail=str(e)) from e


class CodexOAuthCallbackRequest(BaseModel):
    callback_url: str


@router.post("/codex/oauth/callback")
async def post_codex_oauth_callback(req: CodexOAuthCallbackRequest) -> dict:
    """Complete OAuth by pasting the browser redirect URL (for remote deployments)."""
    try:
        return complete_codex_oauth_callback(req.callback_url)
    except CodexProviderError as e:
        raise HTTPException(status_code=400, detail=str(e)) from e


class DocContent(BaseModel):
    content: str


@router.get("/settings/agents-md")
async def get_agents_md() -> dict:
    """Read user-defined operating instructions (agents.md)."""
    return {"content": AgentDocs.read_agents()}


@router.put("/settings/agents-md")
async def put_agents_md(payload: DocContent) -> dict:
    """Save user-defined operating instructions (agents.md)."""
    AgentDocs.write_agents(payload.content)
    return {"success": True}


@router.get("/settings/memory-md")
async def get_memory_md() -> dict:
    """Read AI long-term memory (memory.md)."""
    return {"content": AgentDocs.read_memory()}


@router.put("/settings/memory-md")
async def put_memory_md(payload: DocContent) -> dict:
    """Save AI long-term memory (memory.md); auto-backup to .bak before write."""
    AgentDocs.write_memory(payload.content)
    return {"success": True}


class SkillCreate(BaseModel):
    name: str
    content: str


class SkillUpdate(BaseModel):
    content: str


class SkillEnabled(BaseModel):
    enabled: bool


def _skill_payload(record: SkillRecord, include_content: bool = False) -> dict:
    payload = {
        "name": record.name,
        "description": record.description,
        "enabled": record.enabled,
        "valid": record.valid,
        "error": record.error,
    }
    if include_content:
        payload["content"] = record.content
    return payload


def _skill_write_error(action: str, name: str, exc: OSError) -> HTTPException:
    """Log a failed store write and build a 500 whose detail the UI can toast."""
    logger.error("Failed to %s skill %r", action, name, exc_info=exc)
    # strerror omits the server path that str(exc) includes; the log keeps it.
    return HTTPException(
        status_code=500, detail=f"Failed to {action} skill: {exc.strerror or exc}"
    )


@router.get("/settings/skills")
async def list_skills() -> dict:
    """List all skills, including invalid ones, without their content."""
    return {"skills": [_skill_payload(item) for item in get_skill_store().list_skills()]}


@router.post("/settings/skills")
async def create_skill(payload: SkillCreate) -> dict:
    """Create a skill; the frontmatter name must match the requested name."""
    try:
        record = get_skill_store().create_skill(payload.name, payload.content)
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    except OSError as exc:
        raise _skill_write_error("create", payload.name, exc) from exc
    return _skill_payload(record, include_content=True)


@router.get("/settings/skills/{name}")
async def get_skill(name: str) -> dict:
    """Return one skill with its content; an invalid name is reported as not found."""
    try:
        record = get_skill_store().get_skill(name)
    except (ValueError, FileNotFoundError) as exc:
        raise HTTPException(status_code=404, detail=str(exc)) from exc
    return _skill_payload(record, include_content=True)


@router.put("/settings/skills/{name}")
async def update_skill(name: str, payload: SkillUpdate) -> dict:
    """Replace a skill's content; renaming through the frontmatter is rejected."""
    try:
        record = get_skill_store().update_skill(name, payload.content)
    except FileNotFoundError as exc:
        raise HTTPException(status_code=404, detail=str(exc)) from exc
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    except OSError as exc:
        raise _skill_write_error("update", name, exc) from exc
    return _skill_payload(record, include_content=True)


@router.put("/settings/skills/{name}/enabled")
async def set_skill_enabled(name: str, payload: SkillEnabled) -> dict:
    """Enable or disable a valid skill."""
    try:
        record = get_skill_store().set_enabled(name, payload.enabled)
    except FileNotFoundError as exc:
        raise HTTPException(status_code=404, detail=str(exc)) from exc
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    except OSError as exc:
        raise _skill_write_error("update", name, exc) from exc
    return _skill_payload(record)


@router.delete("/settings/skills/{name}")
async def delete_skill(name: str) -> dict:
    """Delete a skill and its enabled state; deleting a missing skill succeeds."""
    try:
        get_skill_store().delete_skill(name)
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    except OSError as exc:
        raise _skill_write_error("delete", name, exc) from exc
    return {"success": True}


class McpCreate(BaseModel):
    """One server, or a Cursor-style `mcpServers` block that is imported as a batch."""

    # Required values default to empty so the store rejects them with a 400, not a 422.
    name: str = ""
    transport: str = ""
    enabled: bool = True
    require_approval: bool = False
    command: str = ""
    args: list[str] = []
    env: dict[str, str] = {}
    url: str = ""
    headers: dict[str, str] = {}
    mcpServers: Optional[dict[str, Any]] = None


class McpUpdate(BaseModel):
    """Partial update; only fields present in the request are changed."""

    # Accepted only so that the store can reject a rename.
    name: Optional[str] = None
    transport: Optional[str] = None
    enabled: Optional[bool] = None
    require_approval: Optional[bool] = None
    command: Optional[str] = None
    args: Optional[list[str]] = None
    env: Optional[dict[str, str]] = None
    url: Optional[str] = None
    headers: Optional[dict[str, str]] = None


class McpEnabled(BaseModel):
    enabled: bool


class McpRequireApproval(BaseModel):
    require_approval: bool


class McpParse(BaseModel):
    text: str


class McpOAuthCallback(BaseModel):
    callback_url: str


def _mcp_status(config: McpServerConfig) -> McpServerStatus:
    """Return the connection status to show for one stored server."""
    manager = get_mcp_manager()
    known = next((item for item in manager.list_status() if item.name == config.name), None)
    if not config.enabled:
        logged_in = known is not None and known.oauth_logged_in
        return McpServerStatus(name=config.name, status="disabled", oauth_logged_in=logged_in)
    if known is not None:
        return known
    # Not known to the manager: startup has not reached it, or could not read mcp.json.
    return McpServerStatus(
        name=config.name,
        status="error" if manager.store_error else "connecting",
        error=manager.store_error,
    )


def _mcp_summary(config: McpServerConfig, status: McpServerStatus | None = None) -> dict:
    """Build a list entry; it leaves out every field that can hold a secret."""
    status = status or _mcp_status(config)
    return {
        "name": config.name,
        "transport": config.transport,
        "enabled": config.enabled,
        "require_approval": config.require_approval,
        "status": status.status,
        "error": status.error,
        "tool_count": status.tool_count,
        "oauth_logged_in": status.oauth_logged_in,
    }


def _mcp_detail(name: str) -> dict:
    """Build the full payload of one stored server, with masked secrets."""
    store = get_mcp_store()
    return {**store.masked_server(name), **_mcp_summary(store.get_server(name))}


def _mcp_error(action: str, exc: McpStoreError | OSError) -> HTTPException:
    """Map a store error to a response whose detail the UI can toast."""
    if isinstance(exc, McpStoreError):
        return HTTPException(status_code=400, detail=str(exc))
    # Must come before the generic OSError case, which it is a subclass of.
    if isinstance(exc, FileNotFoundError):
        return HTTPException(status_code=404, detail=str(exc))
    logger.error("Failed to %s mcp server", action, exc_info=exc)
    if isinstance(exc, McpStoreCorruptError):
        return HTTPException(status_code=500, detail=str(exc))
    # strerror omits the server path that str(exc) includes; the log keeps it.
    return HTTPException(
        status_code=500, detail=f"Failed to {action} mcp server: {exc.strerror or exc}"
    )


async def _reload_mcp(*names: str) -> None:
    """Reconnect servers after a stored change and rebuild the agents' tool lists."""
    try:
        await asyncio.gather(*(get_mcp_manager().reload_server(name) for name in names))
    finally:
        # The stored change stands even if reconnecting failed, so drop the old graphs.
        AgentFactory().reload()


@router.get("/settings/mcp")
async def list_mcp_servers() -> dict:
    """List all MCP servers with their connection status, without secrets."""
    try:
        servers = get_mcp_store().list_servers()
    except OSError as exc:
        raise _mcp_error("list", exc) from exc
    return {"servers": [_mcp_summary(config) for config in servers]}


@router.post("/settings/mcp")
async def create_mcp_server(payload: McpCreate) -> dict:
    """Create one server, or import an `mcpServers` block as a whole or not at all."""
    store = get_mcp_store()
    try:
        if payload.mcpServers is not None:
            configs = store.parse_pasted(json.dumps({"mcpServers": payload.mcpServers}))
            store.create_servers(configs)
            await _reload_mcp(*(config.name for config in configs))
            return {"servers": [_mcp_summary(config) for config in configs]}
        config = store.create_server(
            McpServerConfig(**payload.model_dump(exclude={"mcpServers"}))
        )
        await _reload_mcp(config.name)
        return _mcp_detail(config.name)
    except (McpStoreError, OSError) as exc:
        raise _mcp_error("create", exc) from exc


# Must stay above the /settings/mcp/{name} routes so "parse" is not taken as a name.
@router.post("/settings/mcp/parse")
async def parse_mcp_config(payload: McpParse) -> dict:
    """Parse pasted JSON without saving; values are unmasked because the client sent them."""
    try:
        servers = get_mcp_store().parse_pasted(payload.text)
    except McpStoreError as exc:
        raise _mcp_error("parse", exc) from exc
    return {"servers": [asdict(config) for config in servers]}


@router.get("/settings/mcp/{name}")
async def get_mcp_server(name: str) -> dict:
    """Return one server with masked secrets."""
    try:
        return _mcp_detail(name)
    except OSError as exc:
        raise _mcp_error("read", exc) from exc


@router.put("/settings/mcp/{name}")
async def update_mcp_server(name: str, payload: McpUpdate) -> dict:
    """Update one server and reconnect; blank or masked secrets keep their stored value."""
    store = get_mcp_store()
    try:
        old = store.get_server(name)
        new = store.update_server(name, payload.model_dump(exclude_unset=True))
        await _reload_mcp(name)
        if new.url != old.url:
            await McpOAuth(store).forget(old)  # A login is only valid for the URL it was made for.
        return _mcp_detail(name)
    except (McpStoreError, OSError) as exc:
        raise _mcp_error("update", exc) from exc


@router.put("/settings/mcp/{name}/enabled")
async def set_mcp_server_enabled(name: str, payload: McpEnabled) -> dict:
    """Enable and connect, or disable and disconnect, one server."""
    try:
        config = get_mcp_store().set_enabled(name, payload.enabled)
        await _reload_mcp(name)
    except (McpStoreError, OSError) as exc:
        raise _mcp_error("update", exc) from exc
    return _mcp_summary(config)


@router.put("/settings/mcp/{name}/require-approval")
async def set_mcp_server_require_approval(name: str, payload: McpRequireApproval) -> dict:
    """Set whether tool calls need approval; read on each call, so nothing is reloaded."""
    try:
        config = get_mcp_store().set_require_approval(name, payload.require_approval)
    except (McpStoreError, OSError) as exc:
        raise _mcp_error("update", exc) from exc
    return _mcp_summary(config)


@router.delete("/settings/mcp/{name}")
async def delete_mcp_server(name: str) -> dict:
    """Delete one server with its saved login, and close its connection."""
    store = get_mcp_store()
    try:
        config = store.get_server(name)
    except OSError as exc:
        raise _mcp_error("delete", exc) from exc
    try:
        await McpOAuth(store).forget(config)
    except Exception:
        # A broken login store must not keep the server listed in Settings.
        logger.exception("Failed to clear the saved login of mcp server %s", name)
    try:
        store.delete_server(name)
    except OSError as exc:
        raise _mcp_error("delete", exc) from exc
    try:
        await get_mcp_manager().disconnect_server(name)
    finally:
        AgentFactory().reload()
    return {"success": True}


@router.post("/settings/mcp/{name}/oauth/start")
async def start_mcp_oauth(name: str, request: Request) -> dict:
    """Start an OAuth login and return the URL to open in the user's browser."""
    manager = get_mcp_manager()
    # The desktop app picks a free port at startup, so take the one this request arrived on.
    if (server := request.scope.get("server")) and server[1]:
        manager.oauth_callback_port = server[1]
    try:
        return await manager.start_oauth(name)
    except (McpStoreError, OSError) as exc:
        raise _mcp_error("log in to", exc) from exc


async def _finish_mcp_oauth(name: str, callback_url: str) -> dict:
    try:
        status = await get_mcp_manager().finish_oauth(name, callback_url)
        return _mcp_summary(get_mcp_store().get_server(name), status)
    except (McpStoreError, OSError) as exc:
        raise _mcp_error("log in to", exc) from exc
    finally:
        AgentFactory().reload()


@router.post("/settings/mcp/{name}/oauth/callback")
async def finish_mcp_oauth(name: str, payload: McpOAuthCallback) -> dict:
    """Finish a login with the callback URL the user pasted, and reconnect."""
    return await _finish_mcp_oauth(name, payload.callback_url)


@router.get(OAUTH_CALLBACK_PATH)
async def finish_mcp_oauth_in_browser(request: Request) -> HTMLResponse:
    """Finish a login when the browser can reach this backend, and tell the user the result."""
    callback_url = str(request.url)
    status_code, message = 200, "WinkTerm MCP login complete. You can close this tab."
    try:
        name = await McpOAuth(get_mcp_store()).server_for(callback_url)
        if name is None:
            raise McpStoreError(
                "this login was not started here or has expired. If you started it in WinkTerm on "
                "another machine, copy this page's address and paste it there"
            )
        await _finish_mcp_oauth(name, callback_url)
    except (HTTPException, McpStoreError, OSError) as exc:
        error = exc if isinstance(exc, HTTPException) else _mcp_error("log in to", exc)
        status_code, message = error.status_code, f"WinkTerm MCP login failed: {error.detail}"
    return HTMLResponse(
        "<!doctype html><meta charset='utf-8'><title>WinkTerm MCP login</title>"
        f"<body style='font:14px system-ui;padding:32px'>{html.escape(message)}</body>",
        status_code=status_code,
        headers={"Cache-Control": "no-store"},
    )


@router.post("/settings/mcp/{name}/oauth/logout")
async def logout_mcp_oauth(name: str) -> dict:
    """Delete the saved login of one server, and reconnect without it."""
    try:
        status = await get_mcp_manager().logout_oauth(name)
        return _mcp_summary(get_mcp_store().get_server(name), status)
    except (McpStoreError, OSError) as exc:
        raise _mcp_error("log out of", exc) from exc
    finally:
        AgentFactory().reload()


@router.post("/models/fetch")
async def fetch_models(req: ModelsRequest) -> dict:
    """Fetch available model list from the API."""
    if req.api_format == "codex":
        return await discover_codex_models()
    if req.api_format == "cursor":
        return await discover_cursor_models()

    # If api_key contains ****, use the original key from the config file
    api_key = req.api_key
    if "****" in api_key:
        config = UserConfig.load()
        api_key = config.get("api_key", "")

    if not api_key.strip():
        try:
            parsed = urlsplit(req.base_url)
            local = (req.api_format == "openai" and parsed.scheme in {"http", "https"}
                     and parsed.hostname in {"localhost", "127.0.0.1", "::1"}
                     and not parsed.username and not parsed.password)
        except ValueError:
            local = False
        if not local:
            return {"models": [], "error": "API key required for non-local providers"}

    try:
        if req.api_format == "anthropic":
            # ChatAnthropic SDK appends /v1 automatically, so strip user-supplied /v1 before building URL
            url = req.base_url.rstrip("/").split("/v1")[0] + "/v1/models"
            headers = {"x-api-key": api_key, "anthropic-version": "2023-06-01"}
        else:
            url = req.base_url.rstrip("/") + "/models"
            headers = {"Authorization": f"Bearer {api_key}"} if api_key.strip() else {}

        async with httpx.AsyncClient(timeout=10.0) as client:
            resp = await client.get(url, headers=headers)
            resp.raise_for_status()
            text = resp.text
            if not text.strip():
                return {"models": [], "error": "Empty response from API"}
            data = resp.json()

        # Support both {"data": [...]} (OpenAI) and [...] (plain list) formats
        if isinstance(data, list):
            items = data
        else:
            items = data.get("data", [])

        models = [
            {"id": m["id"], "name": m.get("id"), "provider": req.api_format}
            for m in items
            if isinstance(m, dict) and "id" in m
        ]
        return {"models": models}
    except Exception as e:
        return {"models": [], "error": str(e)}


@router.post("/models/stream-test")
async def stream_test(req: StreamTestRequest) -> StreamingResponse:
    """Send a short streaming request to verify API config and model streaming support."""
    api_key = req.api_key
    if "****" in api_key:
        config = UserConfig.load()
        api_key = config.get("api_key", "")

    model = req.model.strip()
    if not model:
        user_config = UserConfig.load()
        model = user_config.get("selected_model") or (
            "" if req.api_format in {"codex", "cursor"} else settings.effective_model
        )

    if req.api_format == "codex" and not model:
        raise HTTPException(status_code=400, detail="缺少 model")
    if req.api_format == "cursor" and not model:
        raise HTTPException(status_code=400, detail="缺少 model")
    if req.api_format not in {"codex", "cursor"} and (not api_key or not req.base_url or not model):
        raise HTTPException(status_code=400, detail="缺少 base_url、api_key 或 model")

    async def gen():
        try:
            if req.api_format == "codex":
                UserConfig.repair_codex_models_if_needed()
                effective_model = normalize_codex_model(model)
                content = await run_codex("Reply with exactly: OK", model=effective_model)
                yield f"data: {json.dumps({'type': 'token', 'content': content}, ensure_ascii=False)}\n\n"
                yield f"data: {json.dumps({'type': 'done', 'chunks': 1}, ensure_ascii=False)}\n\n"
                return
            if req.api_format == "cursor":
                try:
                    content = await run_cursor_prompt("Reply with exactly: OK", model=model)
                except CursorProviderError as exc:
                    yield f"data: {json.dumps({'type': 'error', 'message': str(exc)}, ensure_ascii=False)}\n\n"
                    return
                yield f"data: {json.dumps({'type': 'token', 'content': content}, ensure_ascii=False)}\n\n"
                yield f"data: {json.dumps({'type': 'done', 'chunks': 1}, ensure_ascii=False)}\n\n"
                return
            if req.api_format == "anthropic":
                llm = ChatAnthropic(
                    model=model,
                    temperature=1,
                    max_tokens=32,
                    api_key=api_key,
                    base_url=req.base_url.rstrip("/").split("/v1")[0] if req.base_url else None,
                    thinking={"type": "disabled"},
                )
            else:
                llm = ChatOpenAI(
                    model=model,
                    temperature=0,
                    max_tokens=32,
                    api_key=api_key,
                    base_url=req.base_url if req.base_url else None,
                )

            messages = [HumanMessage(content="Reply with exactly: OK")]
            chunk_count = 0
            async for chunk in llm.astream(messages):
                content = chunk.content
                if isinstance(content, list):
                    text_blocks = [
                        b["text"] for b in content
                        if isinstance(b, dict) and b.get("type") == "text"
                    ]
                    content = "".join(text_blocks)
                if content:
                    chunk_count += 1
                    payload = json.dumps(
                        {"type": "token", "content": str(content)},
                        ensure_ascii=False,
                    )
                    yield f"data: {payload}\n\n"

            done_payload = json.dumps(
                {"type": "done", "chunks": chunk_count},
                ensure_ascii=False,
            )
            yield f"data: {done_payload}\n\n"
        except Exception as e:
            logger.warning(f"Stream test failed: {e}")
            err_payload = json.dumps(
                {"type": "error", "message": str(e)},
                ensure_ascii=False,
            )
            yield f"data: {err_payload}\n\n"

    headers = {
        "Cache-Control": "no-cache",
        "Connection": "keep-alive",
        "X-Accel-Buffering": "no",
    }
    return StreamingResponse(gen(), media_type="text/event-stream", headers=headers)


# === Chat history persistence (process-level + file) ===
@router.get("/chat/conversations")
async def list_chat_conversations() -> dict:
    """List all saved conversations (for frontend restore on mount)."""
    from backend.api import chat_store
    return {"conversations": chat_store.list_conversations()}


class TitleUpdate(BaseModel):
    title: str


@router.post("/chat/conversations/{conv_id}/title")
async def set_chat_title(conv_id: str, body: TitleUpdate) -> dict:
    from backend.api import chat_store
    chat_store.update_title(conv_id, body.title)
    return {"ok": True}


@router.delete("/chat/conversations/{conv_id}")
async def delete_chat_conversation(conv_id: str) -> dict:
    from backend.api import chat_store
    ok = chat_store.delete_conversation(conv_id)
    return {"ok": ok}


# === Chat title generation ===
class TitleRequest(BaseModel):
    messages: list[dict]  # [{"role": "user"|"assistant", "content": str}]


@router.post("/chat/title")
async def generate_title(req: TitleRequest) -> dict:
    """Generate a short conversation title from chat content using AI."""
    user_config = UserConfig.load()
    api_format = user_config.get("api_format", "openai")
    base_url = user_config.get("base_url") or settings.effective_base_url
    api_key = user_config.get("api_key") or settings.effective_api_key
    model = user_config.get("selected_model") or (
        "" if api_format in {"codex", "cursor"} else settings.effective_model
    )

    if not req.messages:
        return {"title": ""}
    if api_format not in {"codex", "cursor"} and (not api_key or not model):
        return {"title": ""}
    if api_format in {"codex", "cursor"} and not model:
        return {"title": ""}

    try:
        if api_format == "cursor":
            recent = req.messages[:8]
            history_text = "\n".join(
                f"{m['role'].upper()}: {str(m.get('content', ''))[:300]}"
                for m in recent
            )
            prompt = (
                "Generate a very short title (3-5 words) summarizing the conversation below. "
                "Return ONLY the title text, no quotes, no trailing punctuation.\n\n"
                f"{history_text}"
            )
            title = (await run_cursor_prompt(prompt, model=model)).strip().strip('"')
            return {"title": title}
        if api_format == "codex":
            recent = req.messages[:8]
            history_text = "\n".join(
                f"{m['role'].upper()}: {str(m.get('content', ''))[:300]}"
                for m in recent
            )
            prompt = (
                "Generate a very short title (3-5 words) summarizing the conversation below. "
                "Return ONLY the title text, no quotes, no trailing punctuation.\n\n"
                f"{history_text}"
            )
            title = (await run_codex(prompt, model=model or "gpt-5.5")).strip().strip('"')
            return {"title": title}
        if api_format == "anthropic":
            llm = ChatAnthropic(
                model=model,
                temperature=1,  # required when thinking disabled
                max_tokens=100,
                api_key=api_key,
                base_url=base_url.split("/v1")[0] if base_url else None,
                thinking={"type": "disabled"},
            )
        else:
            llm = ChatOpenAI(
                model=model,
                temperature=0,
                max_tokens=20,
                api_key=api_key,
                base_url=base_url if base_url else None,
            )

        recent = req.messages[:8]
        history_text = "\n".join(
            f"{m['role'].upper()}: {str(m.get('content', ''))[:300]}"
            for m in recent
        )
        system = SystemMessage(content=(
            "Generate a very short title (3-5 words) summarizing the conversation below. "
            "Ignore greetings and pleasantries; focus on the actual topic or task. "
            "Return ONLY the title text, no quotes, no trailing punctuation."
        ))
        response = await llm.ainvoke([system, HumanMessage(content=history_text)])
        content = response.content
        if isinstance(content, list):
            text_blocks = [b["text"] for b in content if isinstance(b, dict) and b.get("type") == "text"]
            content = " ".join(text_blocks)
        title = str(content).strip().strip('"')
        logger.info(f"Generated title: {title!r} from {len(recent)} messages")
        return {"title": title}
    except Exception as e:
        logger.warning(f"Title generation failed: {e}")
        return {"title": ""}


# === Chat continuation suggestions ===
class SuggestionsRequest(BaseModel):
    messages: list[dict]  # [{"role": "user"|"assistant", "content": str}]


@router.post("/chat/suggestions")
async def generate_suggestions(req: SuggestionsRequest) -> dict:
    """Generate 3 suggested follow-up messages the user might send next."""
    user_config = UserConfig.load()
    api_format = user_config.get("api_format", "openai")
    base_url = user_config.get("base_url") or settings.effective_base_url
    api_key = user_config.get("api_key") or settings.effective_api_key
    model = user_config.get("selected_model") or (
        "" if api_format in {"codex", "cursor"} else settings.effective_model
    )

    if not req.messages:
        return {"suggestions": []}
    if api_format not in {"codex", "cursor"} and (not api_key or not model):
        return {"suggestions": []}
    if api_format in {"codex", "cursor"} and not model:
        return {"suggestions": []}

    # Use recent turns as context (avoid excessive tokens)
    recent = req.messages[-6:]
    history_text = "\n".join(
        f"{m['role'].upper()}: {str(m.get('content', ''))[:300]}"
        for m in recent
    )

    try:
        if api_format == "cursor":
            prompt = (
                "Based on the conversation below, generate exactly 3 short follow-up messages "
                "the user might send next. Return ONLY the 3 suggestions, one per line.\n\n"
                f"{history_text}"
            )
            content = await run_cursor_prompt(prompt, model=model)
            lines = [line.strip().lstrip("0123456789.-) ") for line in content.strip().splitlines() if line.strip()]
            return {"suggestions": lines[:3]}
        if api_format == "codex":
            prompt = (
                "Based on the conversation below, generate exactly 3 short follow-up messages "
                "the user might send next. Return ONLY the 3 suggestions, one per line.\n\n"
                f"{history_text}"
            )
            content = await run_codex(prompt, model=model or "gpt-5.5")
            lines = [line.strip().lstrip("0123456789.-) ") for line in content.strip().splitlines() if line.strip()]
            return {"suggestions": lines[:3]}
        if api_format == "anthropic":
            llm = ChatAnthropic(
                model=model,
                temperature=1,
                max_tokens=200,
                api_key=api_key,
                base_url=base_url.split("/v1")[0] if base_url else None,
                thinking={"type": "disabled"},
            )
        else:
            llm = ChatOpenAI(
                model=model,
                temperature=0.7,
                max_tokens=200,
                api_key=api_key,
                base_url=base_url if base_url else None,
            )

        system = SystemMessage(content=(
            "You are a helpful assistant. Based on the conversation below, generate exactly 3 short follow-up questions or messages "
            "the user might want to send next. Each suggestion should be concise (under 15 words). "
            "Return ONLY the 3 suggestions, one per line, no numbering, no bullets, no extra text."
        ))
        response = await llm.ainvoke([system, HumanMessage(content=history_text)])
        content = response.content
        if isinstance(content, list):
            text_blocks = [b["text"] for b in content if isinstance(b, dict) and b.get("type") == "text"]
            content = " ".join(text_blocks)
        lines = [line.strip().lstrip("0123456789.-) ") for line in str(content).strip().splitlines() if line.strip()]
        suggestions = lines[:3]
        logger.info(f"Generated {len(suggestions)} suggestions")
        return {"suggestions": suggestions}
    except Exception as e:
        logger.warning(f"Suggestions generation failed: {e}")
        return {"suggestions": []}


# === History ===
@router.get("/history")
async def get_history() -> dict[str, Any]:
    """Return analysis history records."""
    return {"history": list(reversed(_analysis_history)), "total": len(_analysis_history)}


# === Open URL ===
class OpenUrlRequest(BaseModel):
    url: str


@router.post("/open-url")
async def open_url(req: OpenUrlRequest) -> dict:
    """Open a URL in the system default browser."""
    try:
        webbrowser.open(req.url)
        return {"success": True}
    except Exception as e:
        return {"success": False, "error": str(e)}
