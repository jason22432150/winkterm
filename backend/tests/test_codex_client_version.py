from __future__ import annotations

import backend.agent.codex_provider as cp


def test_parse_codex_cli_version_output():
    assert cp._parse_codex_cli_version_output("codex-cli 0.121.0") == "0.121.0"
    assert cp._parse_codex_cli_version_output("0.143.0-alpha.35") == "0.143.0-alpha.35"


def test_is_codex_version_gate_error():
    assert cp._is_codex_version_gate_error(
        "The 'gpt-5.5' model requires a newer version of Codex."
    )
    assert not cp._is_codex_version_gate_error("rate limited")


def test_codex_version_prefers_config(monkeypatch):
    monkeypatch.delenv("WINKTERM_CODEX_CLIENT_VERSION", raising=False)
    monkeypatch.setattr(cp, "_installed_codex_cli_version", lambda: "0.121.0")
    monkeypatch.setattr(
        cp,
        "_codex_version_from_user_config",
        lambda: "0.999.0",
    )
    assert cp._codex_version() == "0.999.0"


def test_empty_config_follows_local_cli(monkeypatch):
    monkeypatch.delenv("WINKTERM_CODEX_CLIENT_VERSION", raising=False)
    monkeypatch.setattr(cp, "_codex_version_from_user_config", lambda: "")
    monkeypatch.setattr(cp, "_installed_codex_cli_version", lambda: "0.180.0")
    assert cp._codex_version() == "0.180.0"
    info = cp.codex_client_version_info()
    assert info["effective"] == "0.180.0"
    assert info["source"] == "codex_cli"


def test_empty_config_falls_back_to_default_without_cli(monkeypatch):
    monkeypatch.delenv("WINKTERM_CODEX_CLIENT_VERSION", raising=False)
    monkeypatch.setattr(cp, "_codex_version_from_user_config", lambda: "")
    monkeypatch.setattr(cp, "_installed_codex_cli_version", lambda: "")
    assert cp._codex_version() == cp.WINKTERM_CODEX_CLIENT_VERSION
    info = cp.codex_client_version_info()
    assert info["source"] == "default"


def test_env_overrides_local_cli(monkeypatch):
    monkeypatch.setenv("WINKTERM_CODEX_CLIENT_VERSION", "0.200.0")
    monkeypatch.setattr(cp, "_codex_version_from_user_config", lambda: "")
    monkeypatch.setattr(cp, "_installed_codex_cli_version", lambda: "0.180.0")
    assert cp._codex_version() == "0.200.0"
    assert cp.codex_client_version_info()["source"] == "env"