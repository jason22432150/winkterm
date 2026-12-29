import json

import pytest

from backend.api.routes import ModelsRequest, fetch_models, SettingsModel, save_settings
from backend.config import UserConfig


@pytest.mark.asyncio
async def test_fetch_uses_catalog_instead_of_two_presets(monkeypatch, tmp_path):
    # Exercise the route with only a local cache and no CLI or network.
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    (tmp_path / "models_cache.json").write_text(json.dumps({"fetched_at": "2026-12-29T03:00:00Z", "models": [
        {"slug": "gpt-6.2-astra", "display_name": "GPT-6.2 Astra", "visibility": "list"},
        {"slug": "gpt-6.2-sol", "display_name": "GPT-6.2 Sol", "visibility": "list"},
        {"slug": "gpt-reserve", "visibility": "hide"},
        {"slug": "codex-auto-review", "visibility": "hide"},
        {"slug": "gpt-6.2-astra", "visibility": "list"},
    ]}))
    import shutil
    monkeypatch.setattr(shutil, "which", lambda *args, **kwargs: None)
    result = await fetch_models(ModelsRequest(base_url="", api_key="", api_format="codex"))
    assert result["source"] == "cache"
    assert [m["id"] for m in result["models"]] == ["gpt-6.2-astra", "gpt-6.2-sol"]
    assert result["fetched_at"] == "2026-12-29T03:00:00Z"


@pytest.mark.asyncio
async def test_catalog_failure_is_not_reported_as_success(monkeypatch, tmp_path):
    import shutil
    monkeypatch.setattr(shutil, "which", lambda *args, **kwargs: None)
    monkeypatch.setenv("CODEX_HOME", str(tmp_path))
    result = await fetch_models(ModelsRequest(base_url="", api_key="", api_format="codex"))
    assert result["source"] == "unavailable"
    assert not result["models"]


@pytest.mark.asyncio
async def test_save_and_reload_keeps_discovered_model(monkeypatch):
    config = {"api_format": "codex", "selected_model": "gpt-5.5", "models": []}
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: dict(config)))
    monkeypatch.setattr(UserConfig, "save", staticmethod(lambda value: config.update(value)))
    await save_settings(SettingsModel(selected_model="gpt-6.2-astra", models=[{"id":"gpt-6.2-astra", "name":"GPT-6.2 Astra", "provider":"codex"}]))
    assert config["selected_model"] == "gpt-6.2-astra"
    assert not UserConfig.repair_codex_models_if_needed()
    assert config["models"][0]["id"] == "gpt-6.2-astra"


def test_repair_does_not_inject_default_codex_models(monkeypatch):
    config = {"api_format": "codex", "selected_model": "", "models": []}
    monkeypatch.setattr(UserConfig, "load", staticmethod(lambda: dict(config)))
    monkeypatch.setattr(UserConfig, "save", staticmethod(lambda value: config.update(value)))
    UserConfig.repair_codex_models_if_needed()
    assert config["selected_model"] == ""
    assert config["models"] == []


@pytest.mark.asyncio
async def test_app_server_protocol_pagination_and_hidden_models(monkeypatch, tmp_path):
    import os
    import sys
    import shutil
    import textwrap
    if os.name == "nt":
        pytest.skip("POSIX executable fixture")
    fake = tmp_path / "codex"
    fake.write_text("#!" + sys.executable + "\n" + textwrap.dedent("""
        import json, sys
        assert sys.argv[1:] == ['app-server', '--stdio']
        initialized = False
        for line in sys.stdin:
            msg = json.loads(line)
            method = msg['method']
            if method == 'initialize':
                result = {}
            elif method == 'initialized':
                initialized = True
                continue
            elif method == 'model/list':
                assert initialized and msg['params']['includeHidden'] is False
                assert msg['params']['modelProvider'] == 'openai'
                if not msg['params'].get('cursor'):
                    result = {'data': [
                        {'model':'gpt-6.2-astra', 'displayName':'GPT-6.2 Astra', 'hidden':False},
                        {'model':'gpt-6.9-internal', 'hidden':True}], 'nextCursor':'next'}
                else:
                    assert msg['params']['cursor'] == 'next'
                    result = {'data':[{'model':'gpt-6.2-sol','displayName':'GPT-6.2 Sol','hidden':False}], 'nextCursor':None}
            else:
                raise AssertionError('No inference methods allowed')
            print(json.dumps({'id': msg['id'], 'result': result}), flush=True)
    """))
    fake.chmod(0o700)
    monkeypatch.setattr(shutil, "which", lambda *args, **kwargs: str(fake))
    result = await fetch_models(ModelsRequest(base_url="", api_key="", api_format="codex"))
    assert result["source"] == "cli"
    assert [m["id"] for m in result["models"]] == ["gpt-6.2-astra", "gpt-6.2-sol"]


@pytest.mark.asyncio
async def test_missing_api_key_only_allowed_for_loopback(monkeypatch):
    import httpx
    from backend.api import routes
    original = httpx.AsyncClient
    def handler(request):
        assert str(request.url) == "http://127.0.0.1:8080/v1/models"
        assert "Authorization" not in request.headers
        return httpx.Response(200, json={"data": [{"id": "local-model"}]})
    monkeypatch.setattr(routes.httpx, "AsyncClient", lambda **kwargs: original(transport=httpx.MockTransport(handler), **kwargs))
    result = await fetch_models(ModelsRequest(base_url="http://127.0.0.1:8080/v1", api_key="", api_format="openai"))
    assert result["models"][0]["id"] == "local-model"
    remote = await fetch_models(ModelsRequest(base_url="https://remote.example/v1", api_key="", api_format="openai"))
    assert not remote["models"] and remote["error"]


@pytest.mark.asyncio
async def test_catalog_timeout_terminates_child(monkeypatch, tmp_path):
    import os
    import sys
    import asyncio
    from backend.agent import codex_catalog
    if os.name == "nt":
        pytest.skip("POSIX process fixture")
    fake = tmp_path / "codex"
    pidfile = tmp_path / "pid"
    fake.write_text("#!" + sys.executable + "\nimport os,time,pathlib\npathlib.Path(" + repr(str(pidfile)) + ").write_text(str(os.getpid()))\ntime.sleep(60)\n")
    fake.chmod(0o700)
    monkeypatch.setattr(codex_catalog, "CATALOG_TIMEOUT", 0.5)
    with pytest.raises(asyncio.TimeoutError):
        await codex_catalog._cli_models(str(fake))
    assert pidfile.exists()
    with pytest.raises(ProcessLookupError):
        os.kill(int(pidfile.read_text()), 0)
