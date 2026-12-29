"""The Codex sidebar path bypasses the agent graph, so it must inject the skill catalog itself."""

from __future__ import annotations

import asyncio
from pathlib import Path
from typing import Any, AsyncIterator

import pytest

from backend.agent import skills as skills_module
from backend.agent.skills import SkillStore
from backend.api import chat_store, ws_chat


VALID = """---
name: nginx-502
description: Diagnose nginx 502.
---

Check nginx -t first.
"""
CATALOG_LINE = "- nginx-502: Diagnose nginx 502."
TERMINAL_OUTPUT = "terminal-marker"


class FakeWebSocket:
    async def send_text(self, data: str) -> None:
        pass


@pytest.fixture
def store(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> SkillStore:
    """Install a temporary skill store as the process-wide singleton."""
    # The store ensures the real config dir on write; keep tests out of ~/.winkterm.
    monkeypatch.setattr(skills_module, "_ensure_config_dir", lambda: None)
    skill_store = SkillStore(root=tmp_path / "skills", state_file=tmp_path / "skills.json")
    skill_store.create_skill("nginx-502", VALID)
    monkeypatch.setattr(skills_module, "_STORE", skill_store)
    return skill_store


@pytest.fixture
def captured(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> list[str]:
    """Isolate the chat handler and collect the instructions of each Codex request."""
    instructions_seen: list[str] = []

    async def fake_stream(*, instructions: str, **_: Any) -> AsyncIterator[dict]:
        instructions_seen.append(instructions)
        yield {"type": "response.output_text.delta", "delta": "ok"}

    async def skip_usage(self: ws_chat.ChatWSHandler, conv_id: str) -> None:
        # The real method looks up the model context length over the network.
        pass

    monkeypatch.setattr(chat_store, "_STORE_PATH", tmp_path / "chat_history.json")
    monkeypatch.setattr(chat_store, "_conversations", {})
    monkeypatch.setattr(chat_store, "_loaded", True)
    monkeypatch.setattr(chat_store, "_dirty", False)
    monkeypatch.setattr(ws_chat.UserConfig, "load", lambda: {"api_format": "codex"})
    # Model validation depends on the user's Codex catalog, which is irrelevant here.
    monkeypatch.setattr(ws_chat, "normalize_codex_model", lambda _model: "test-model")
    monkeypatch.setattr(ws_chat, "get_terminal_context_raw", lambda _lines: TERMINAL_OUTPUT)
    # Token counting may download an encoding on first use.
    monkeypatch.setattr(ws_chat, "count_tokens", lambda _text: 0)
    monkeypatch.setattr(ws_chat, "count_history_tokens", lambda _history: 0)
    monkeypatch.setattr(ws_chat.ChatWSHandler, "_send_usage", skip_usage)
    monkeypatch.setattr(ws_chat, "stream_codex_response", fake_stream)
    return instructions_seen


def _make_handler(mode: str) -> ws_chat.ChatWSHandler:
    handler = ws_chat.ChatWSHandler(FakeWebSocket())
    # The Codex path only checks that the graph is loaded; it never runs it.
    handler.agents = {"chat": object(), "craft": object()}
    handler.current_mode = mode
    return handler


@pytest.mark.parametrize("mode", ["chat", "craft", "ask"])
def test_codex_sidebar_includes_catalog(
    mode: str, store: SkillStore, captured: list[str]
) -> None:
    asyncio.run(_make_handler(mode)._handle_chat("hi", "conv"))

    assert len(captured) == 1
    assert captured[0].count(store.render_catalog()) == 1
    assert CATALOG_LINE in captured[0]
    assert (
        "If the user message contains @name matching a catalog entry, "
        "call read_skill(name) first."
    ) in captured[0]
    assert "Check nginx -t first." not in captured[0]
    assert TERMINAL_OUTPUT in captured[0]


@pytest.mark.parametrize("mode", ["chat", "craft", "ask"])
def test_codex_sidebar_omits_catalog_when_none_enabled(
    mode: str, store: SkillStore, captured: list[str]
) -> None:
    store.set_enabled("nginx-502", False)

    asyncio.run(_make_handler(mode)._handle_chat("hi", "conv"))

    assert len(captured) == 1
    # The base prompt mentions "<skills>" in prose; only the catalog has a closing tag.
    assert "</skills>" not in captured[0]
    assert "nginx-502" not in captured[0]


def test_codex_sidebar_keeps_read_skill_next_offset(
    store: SkillStore, captured: list[str], monkeypatch: pytest.MonkeyPatch
) -> None:
    """The sidebar's own result cap must not cut off the pagination marker."""
    content = VALID + "x" * 9000
    store.update_skill("nginx-502", content)
    outputs: list[str] = []

    async def fake_stream(*, input_items: list[dict], **_: Any) -> AsyncIterator[dict]:
        if input_items[-1].get("type") == "function_call_output":
            outputs.append(input_items[-1]["output"])
            yield {"type": "response.output_text.delta", "delta": "ok"}
            return
        yield {
            "type": "response.output_item.done",
            "item": {
                "type": "function_call",
                "call_id": "call-1",
                "name": "read_skill",
                "arguments": '{"name": "nginx-502", "offset": 4000}',
            },
        }

    monkeypatch.setattr(ws_chat, "stream_codex_response", fake_stream)
    asyncio.run(_make_handler("chat")._handle_chat("hi", "conv"))

    assert len(outputs) == 1
    assert outputs[0].startswith(content[4000:8000])
    assert "offset=8000" in outputs[0]
    assert "...(已截断)" not in outputs[0]


def test_codex_sidebar_rereads_catalog_each_turn(
    store: SkillStore, captured: list[str]
) -> None:
    handler = _make_handler("craft")

    asyncio.run(handler._handle_chat("first", "conv"))
    store.set_enabled("nginx-502", False)
    asyncio.run(handler._handle_chat("second", "conv"))
    store.set_enabled("nginx-502", True)
    asyncio.run(handler._handle_chat("third", "conv"))

    assert [CATALOG_LINE in text for text in captured] == [True, False, True]
