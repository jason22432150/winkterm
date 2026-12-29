from __future__ import annotations

import pytest

from backend.agent.codex_provider import (
    CodexProviderError,
    validate_codex_model,
    is_codex_model_allowed,
)


def test_validate_codex_model_allows_gpt():
    assert validate_codex_model("gpt-5.5") == "gpt-5.5"
    assert validate_codex_model("gpt-5.4-mini") == "gpt-5.4-mini"


def test_validate_codex_model_requires_explicit_selection():
    with pytest.raises(CodexProviderError, match="No Codex model selected"):
        validate_codex_model("")
    with pytest.raises(CodexProviderError, match="No Codex model selected"):
        validate_codex_model(None)


def test_validate_codex_model_rejects_glm():
    with pytest.raises(CodexProviderError) as exc:
        validate_codex_model("glm-5.1")
    assert "glm-5.1" in str(exc.value)
    assert "ChatGPT account" in str(exc.value)


def test_is_codex_model_allowed():
    assert is_codex_model_allowed("gpt-5.5")
    assert not is_codex_model_allowed("glm-5.1")

def test_discovered_model_is_preserved():
    from backend.agent.codex_provider import normalize_codex_model
    assert validate_codex_model("gpt-6.2-astra") == "gpt-6.2-astra"
    assert normalize_codex_model("gpt-6.2-astra") == "gpt-6.2-astra"
    assert not is_codex_model_allowed("gpt-reserve")
    assert not is_codex_model_allowed("codex-auto-review")
    assert not is_codex_model_allowed("gpt-6.2-astra\nmalicious")


@pytest.mark.asyncio
async def test_version_error_never_uses_different_model(monkeypatch):
    from backend.agent import codex_provider as cp
    seen = []
    async def unavailable(**kwargs):
        seen.append(kwargs["model"])
        if kwargs["model"] == "gpt-5.5":
            raise cp.CodexProviderError("A newer version of Codex is required")
        yield {"type": "response.output_text.delta", "delta": "wrong model"}
    monkeypatch.setattr(cp, "_stream_codex_response_once", unavailable)
    with pytest.raises(cp.CodexProviderError, match="newer version"):
        await cp.run_codex("test", "gpt-5.5")
    assert seen == ["gpt-5.5"]


def test_explicit_invalid_model_is_not_silently_replaced():
    from backend.agent.codex_provider import normalize_codex_model
    with pytest.raises(CodexProviderError):
        normalize_codex_model("unsupported-model")
