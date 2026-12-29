"""Resolve Codex reasoning effort from settings, local CLI config, and catalog metadata."""
from __future__ import annotations

import json
import os
import tomllib
from pathlib import Path

from backend.config import UserConfig

FALLBACK_REASONING_EFFORTS = ("low", "medium", "high")
KNOWN_REASONING_EFFORTS = (
    "none",
    "minimal",
    "low",
    "medium",
    "high",
    "xhigh",
    "max",
    "ultra",
    "persistent",
)


def ui_reasoning_efforts(supported: list[str] | None) -> list[str]:
    """Return the catalog efforts advertised for the current model, in catalog order."""
    if not supported:
        return list(FALLBACK_REASONING_EFFORTS)
    efforts: list[str] = []
    for effort in supported:
        if isinstance(effort, str) and effort and effort not in efforts:
            efforts.append(effort)
    return efforts or list(FALLBACK_REASONING_EFFORTS)


def effort_ids(raw: object) -> list[str]:
    """Normalize cache or CLI reasoning-level payloads into effort IDs."""
    if not isinstance(raw, list):
        return []
    efforts: list[str] = []
    for item in raw:
        value = item
        if isinstance(item, dict):
            value = item.get("effort") or item.get("reasoningEffort")
        if isinstance(value, str) and value and value not in efforts:
            efforts.append(value)
    return efforts


def _codex_home() -> Path:
    return Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex")


def local_codex_reasoning_effort() -> str:
    """Read model_reasoning_effort from the local Codex CLI config when present."""
    path = _codex_home() / "config.toml"
    try:
        data = tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError):
        return ""
    value = data.get("model_reasoning_effort")
    return value.strip() if isinstance(value, str) else ""


def _cache_model_meta(model_id: str) -> dict:
    path = _codex_home() / "models_cache.json"
    try:
        raw = path.read_bytes()
        data = json.loads(raw)
    except (OSError, ValueError):
        return {}
    models = data.get("models") if isinstance(data, dict) else None
    if not isinstance(models, list):
        return {}
    for item in models:
        if not isinstance(item, dict) or item.get("slug") != model_id:
            continue
        default = item.get("default_reasoning_level")
        multi = item.get("multi_agent_reasoning_effort")
        return {
            "default_reasoning_level": default if isinstance(default, str) else "",
            "supported_reasoning_levels": effort_ids(item.get("supported_reasoning_levels")),
            "supports_reasoning_effort_updates": item.get("supports_reasoning_effort_updates"),
            "multi_agent_reasoning_effort": multi if isinstance(multi, str) else "",
        }
    return {}


def model_reasoning_meta(model_id: str, config: dict | None = None) -> dict:
    """Prefer saved model metadata, then the local Codex catalog cache."""
    config = config if config is not None else UserConfig.load()
    for item in config.get("models") or []:
        if isinstance(item, dict) and item.get("id") == model_id:
            supported = item.get("supported_reasoning_levels")
            if isinstance(supported, list) and supported:
                default = item.get("default_reasoning_level")
                multi = item.get("multi_agent_reasoning_effort")
                cached = _cache_model_meta(model_id)
                return {
                    "default_reasoning_level": default if isinstance(default, str) else "",
                    "supported_reasoning_levels": [value for value in supported if isinstance(value, str)],
                    "supports_reasoning_effort_updates": item.get("supports_reasoning_effort_updates"),
                    "multi_agent_reasoning_effort": (
                        multi if isinstance(multi, str) and multi
                        else cached.get("multi_agent_reasoning_effort") or ""
                    ),
                }
            break
    cached = _cache_model_meta(model_id)
    return cached


def _fallback_effort(meta: dict, ui_efforts: list[str]) -> str:
    default = meta.get("default_reasoning_level") or ""
    if default in ui_efforts:
        return default
    if "medium" in ui_efforts:
        return "medium"
    return ui_efforts[0] if ui_efforts else "medium"


def enrich_models_with_reasoning(models: list | None) -> list:
    """Fill missing catalog reasoning fields so the UI can lock or filter efforts."""
    enriched = []
    for item in models or []:
        if not isinstance(item, dict):
            continue
        model = dict(item)
        model_id = model.get("id")
        if isinstance(model_id, str) and model_id:
            meta = model_reasoning_meta(model_id, {"models": [model]})
            if meta.get("default_reasoning_level") and not model.get("default_reasoning_level"):
                model["default_reasoning_level"] = meta["default_reasoning_level"]
            if meta.get("supported_reasoning_levels") and not model.get("supported_reasoning_levels"):
                model["supported_reasoning_levels"] = meta["supported_reasoning_levels"]
            if (
                "supports_reasoning_effort_updates" not in model
                and isinstance(meta.get("supports_reasoning_effort_updates"), bool)
            ):
                model["supports_reasoning_effort_updates"] = meta["supports_reasoning_effort_updates"]
            if meta.get("multi_agent_reasoning_effort") and not model.get("multi_agent_reasoning_effort"):
                model["multi_agent_reasoning_effort"] = meta["multi_agent_reasoning_effort"]
        enriched.append(model)
    return enriched


def resolve_codex_reasoning_effort(model: str | None = None, requested: str | None = None) -> str:
    """Pick a request effort that the current Codex model can accept.

    Empty saved values follow the local CLI config when that effort is supported
    by the current model; otherwise they use the model default.
    """
    config = UserConfig.load()
    model_id = (model or config.get("selected_model") or "").strip()
    saved = requested if requested is not None else (config.get("reasoning_effort") or "")
    saved = saved.strip() if isinstance(saved, str) else ""
    meta = model_reasoning_meta(model_id, config) if model_id else {}
    ui_efforts = ui_reasoning_efforts(meta.get("supported_reasoning_levels"))
    if saved in ui_efforts:
        return saved
    if saved:
        return _fallback_effort(meta, ui_efforts)
    local = local_codex_reasoning_effort()
    if local in ui_efforts:
        return local
    return _fallback_effort(meta, ui_efforts)


def wire_codex_reasoning_effort(model: str | None = None) -> str:
    """Map catalog efforts onto the Responses API value Codex actually sends."""
    effort = resolve_codex_reasoning_effort(model)
    if effort == "persistent":
        return "disabled"
    if effort != "ultra":
        return effort
    config = UserConfig.load()
    model_id = (model or config.get("selected_model") or "").strip()
    meta = model_reasoning_meta(model_id, config) if model_id else {}
    supported = ui_reasoning_efforts(meta.get("supported_reasoning_levels"))
    multi = meta.get("multi_agent_reasoning_effort") or ""
    if multi and multi != "ultra" and multi in supported:
        return multi
    if "max" in supported:
        return "max"
    for candidate in reversed(supported):
        if candidate != "ultra":
            return candidate
    return "medium"
