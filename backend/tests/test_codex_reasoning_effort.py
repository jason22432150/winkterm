from __future__ import annotations

import json

import pytest
from fastapi import HTTPException

from backend.agent import codex_provider as cp
from backend.agent.codex_reasoning import (
    resolve_codex_reasoning_effort,
    ui_reasoning_efforts,
)
from backend.api.routes import ModelsRequest, SettingsModel, fetch_models, get_settings, save_settings
from backend.config import UserConfig


ASTRA = {
    "id": "gpt-6.3-astra",
    "name": "GPT-6.3 Astra",
    "provider": "codex",
    "default_reasoning_level": "low",
    "supported_reasoning_levels": ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"],
    "supports_reasoning_effort_updates": True,
}

LUNA = {
    "id": "gpt-5.6-luna",
    "name": "GPT-5.6 Luna",
    "provider": "codex",
    "default_reasoning_level": "medium",
    "supported_reasoning_levels": ["low", "medium", "high", "xhigh", "max"],
    "supports_reasoning_effort_updates": False,
}


def test_ui_efforts_follow_catalog_order_for_each_model():
    assert ui_reasoning_efforts(ASTRA["supported_reasoning_levels"]) == [
        "low", "medium", "high", "xhigh", "max", "ultra", "persistent",
    ]
    assert ui_reasoning_efforts(LUNA["supported_reasoning_levels"]) == [
        "low", "medium", "high", "xhigh", "max",
    ]
    assert ui_reasoning_efforts(["medium", "xhigh"]) == ["medium", "xhigh"]
    assert ui_reasoning_efforts([]) == ["low", "medium", "high"]


def test_empty_effort_follows_local_codex_config_when_supported(monkeypatch, tmp_path):
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    (tmp_path / "config.toml").write_text('model_reasoning_effort = "low"\n', encoding="utf-8")
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: {
        "api_format": "codex",
        "selected_model": "gpt-6.3-astra",
        "reasoning_effort": "",
        "models": [ASTRA],
    }))
    assert resolve_codex_reasoning_effort("gpt-6.3-astra") == "low"


def test_empty_effort_falls_back_to_model_default_when_local_unsupported(monkeypatch, tmp_path):
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    (tmp_path / "config.toml").write_text('model_reasoning_effort = "ultra"\n', encoding="utf-8")
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: {
        "api_format": "codex",
        "selected_model": "gpt-6-sol",
        "reasoning_effort": "",
        "models": [{
            "id": "gpt-6-sol",
            "default_reasoning_level": "medium",
            "supported_reasoning_levels": ["low", "medium", "high"],
        }],
    }))
    assert resolve_codex_reasoning_effort("gpt-6-sol") == "medium"


def test_saved_catalog_effort_is_kept_when_the_model_supports_it(monkeypatch, tmp_path):
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: {
        "api_format": "codex",
        "selected_model": "gpt-6.3-astra",
        "reasoning_effort": "ultra",
        "models": [ASTRA],
    }))
    assert resolve_codex_reasoning_effort("gpt-6.3-astra") == "ultra"


def test_unsupported_saved_effort_falls_back_to_model_default(monkeypatch, tmp_path):
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: {
        "api_format": "codex",
        "selected_model": "gpt-5.6-luna",
        "reasoning_effort": "ultra",
        "models": [LUNA],
    }))
    assert resolve_codex_reasoning_effort("gpt-5.6-luna") == "medium"


def test_codex_request_includes_resolved_reasoning_effort(monkeypatch):
    monkeypatch.setattr(cp, "resolve_codex_reasoning_effort", lambda model: "high")
    monkeypatch.setattr(cp, "wire_codex_reasoning_effort", lambda model: "high")
    body = cp._codex_request("hi", "gpt-6.3-astra")
    assert body["reasoning"] == {"effort": "high"}


def test_wire_effort_maps_ultra_and_persistent_like_codex(monkeypatch, tmp_path):
    from backend.agent.codex_reasoning import wire_codex_reasoning_effort
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: {
        "api_format": "codex",
        "selected_model": "gpt-6.3-astra",
        "reasoning_effort": "ultra",
        "models": [{**ASTRA, "multi_agent_reasoning_effort": "xhigh"}],
    }))
    assert wire_codex_reasoning_effort("gpt-6.3-astra") == "xhigh"
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: {
        "api_format": "codex",
        "selected_model": "gpt-6.3-astra",
        "reasoning_effort": "persistent",
        "models": [ASTRA],
    }))
    assert wire_codex_reasoning_effort("gpt-6.3-astra") == "disabled"


@pytest.mark.asyncio
async def test_cache_catalog_keeps_reasoning_metadata(monkeypatch, tmp_path):
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    (tmp_path / "models_cache.json").write_text(json.dumps({"models": [{
        "slug": "gpt-6.3-astra",
        "display_name": "GPT-6.3 Astra",
        "visibility": "list",
        "default_reasoning_level": "low",
        "supported_reasoning_levels": [
            {"effort": "low", "description": "Fast"},
            {"effort": "medium", "description": "Balanced"},
            {"effort": "high", "description": "Deep"},
            {"effort": "xhigh", "description": "Extra"},
        ],
        "supports_reasoning_effort_updates": True,
    }]}), encoding="utf-8")
    import shutil
    monkeypatch.setattr(shutil, "which", lambda *args, **kwargs: None)
    result = await fetch_models(ModelsRequest(base_url="", api_key="", api_format="codex"))
    model = result["models"][0]
    assert model["default_reasoning_level"] == "low"
    assert model["supported_reasoning_levels"] == ["low", "medium", "high", "xhigh"]
    assert model["supports_reasoning_effort_updates"] is True


@pytest.mark.asyncio
async def test_cli_catalog_keeps_camel_case_reasoning_metadata(monkeypatch, tmp_path):
    import os
    import sys
    import shutil
    import textwrap
    if os.name == "nt":
        pytest.skip("POSIX executable fixture")
    fake = tmp_path / "codex"
    fake.write_text("#!" + sys.executable + "\n" + textwrap.dedent("""
        import json, sys
        for line in sys.stdin:
            msg = json.loads(line)
            method = msg['method']
            if method == 'initialized':
                continue
            if method == 'initialize':
                result = {}
            elif method == 'model/list':
                result = {'data': [{
                    'model': 'gpt-6.3-astra',
                    'displayName': 'GPT-6.3 Astra',
                    'hidden': False,
                    'defaultReasoningEffort': 'low',
                    'supportedReasoningEfforts': [
                        {'reasoningEffort': 'low'},
                        {'reasoningEffort': 'medium'},
                        {'reasoningEffort': 'high'},
                    ],
                }], 'nextCursor': None}
            else:
                raise AssertionError(method)
            print(json.dumps({'id': msg['id'], 'result': result}), flush=True)
    """))
    fake.chmod(0o700)
    monkeypatch.setattr(shutil, "which", lambda *args, **kwargs: str(fake))
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    (tmp_path / "models_cache.json").write_text(json.dumps({"models": [{
        "slug": "gpt-6.3-astra",
        "visibility": "list",
        "supports_reasoning_effort_updates": False,
    }]}), encoding="utf-8")
    result = await fetch_models(ModelsRequest(base_url="", api_key="", api_format="codex"))
    model = result["models"][0]
    assert result["source"] == "cli"
    assert model["default_reasoning_level"] == "low"
    assert model["supported_reasoning_levels"] == ["low", "medium", "high"]
    assert model["supports_reasoning_effort_updates"] is False


@pytest.mark.asyncio
async def test_save_settings_persists_reasoning_effort(monkeypatch):
    config = {"api_format": "codex", "selected_model": "gpt-6.3-astra", "models": [ASTRA], "reasoning_effort": ""}
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: dict(config)))
    monkeypatch.setattr(UserConfig, "save", staticmethod(lambda value: config.update(value)))
    await save_settings(SettingsModel(reasoning_effort="ultra"))
    assert config["reasoning_effort"] == "ultra"


@pytest.mark.asyncio
async def test_save_settings_rejects_unknown_reasoning_effort(monkeypatch):
    config = {"api_format": "codex", "selected_model": "gpt-6.3-astra", "models": [ASTRA]}
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: dict(config)))
    monkeypatch.setattr(UserConfig, "save", staticmethod(lambda value: config.update(value)))
    with pytest.raises(HTTPException) as exc:
        await save_settings(SettingsModel(reasoning_effort="turbo"))
    assert exc.value.status_code == 422


@pytest.mark.asyncio
async def test_get_settings_exposes_effective_reasoning_effort(monkeypatch, tmp_path):
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    (tmp_path / "config.toml").write_text('model_reasoning_effort = "low"\n', encoding="utf-8")
    monkeypatch.setattr(UserConfig, "repair_codex_models_if_needed", staticmethod(lambda: False))
    monkeypatch.setattr(UserConfig, "get_masked", staticmethod(lambda: {
        "api_format": "codex",
        "selected_model": "gpt-6.3-astra",
        "reasoning_effort": "",
        "models": [ASTRA],
        "api_key": "",
    }))
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: {
        "api_format": "codex",
        "selected_model": "gpt-6.3-astra",
        "reasoning_effort": "",
        "models": [ASTRA],
    }))
    data = await get_settings()
    assert data["reasoning_effort"] == ""
    assert data["effective_reasoning_effort"] == "low"


@pytest.mark.asyncio
async def test_get_settings_fills_missing_reasoning_metadata_from_cache(monkeypatch, tmp_path):
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    (tmp_path / "models_cache.json").write_text(json.dumps({"models": [{
        "slug": "gpt-5.6-luna",
        "visibility": "list",
        "default_reasoning_level": "medium",
        "supported_reasoning_levels": [{"effort": "low"}, {"effort": "medium"}, {"effort": "high"}],
        "supports_reasoning_effort_updates": False,
    }]}), encoding="utf-8")
    saved = {
        "api_format": "codex",
        "selected_model": "gpt-5.6-luna",
        "reasoning_effort": "",
        "models": [{"id": "gpt-5.6-luna", "name": "GPT-5.6 Luna", "provider": "codex"}],
        "api_key": "",
    }
    monkeypatch.setattr(UserConfig, "repair_codex_models_if_needed", staticmethod(lambda: False))
    monkeypatch.setattr(UserConfig, "get_masked", staticmethod(lambda: dict(saved, models=[dict(saved["models"][0])])))
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: dict(saved, models=[dict(saved["models"][0])])))
    data = await get_settings()
    model = data["models"][0]
    assert model["default_reasoning_level"] == "medium"
    assert model["supported_reasoning_levels"] == ["low", "medium", "high"]
    assert model["supports_reasoning_effort_updates"] is False
    assert data["effective_reasoning_effort"] == "medium"
