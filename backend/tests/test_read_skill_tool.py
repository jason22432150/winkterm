from __future__ import annotations

import asyncio
from pathlib import Path

import pytest
from langchain_core.messages import AIMessage, HumanMessage

from backend.agent import skills as skills_module
from backend.agent.core import builder as builder_module
from backend.agent.factory import AgentFactory
from backend.agent.registry.loader import AgentRegistry
from backend.agent.skills import SkillStore
from backend.agent.tools import ALL_TOOLS_BY_NAME, get_tools
from backend.agent.tools import skills as skills_tool


VALID = """---
name: nginx-502
description: Diagnose nginx 502.
---

Check nginx -t first.
"""


@pytest.fixture
def store(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> SkillStore:
    # The store ensures the real config dir on write; keep tests out of ~/.winkterm.
    monkeypatch.setattr(skills_module, "_ensure_config_dir", lambda: None)
    skill_store = SkillStore(root=tmp_path / "skills", state_file=tmp_path / "skills.json")
    skill_store.create_skill("nginx-502", VALID)
    monkeypatch.setattr(skills_tool, "get_skill_store", lambda: skill_store)
    return skill_store


def _capture_system_prompt(monkeypatch: pytest.MonkeyPatch, store: SkillStore) -> str:
    """Run one `_llm_call` against a fake LLM and return the system prompt it received."""
    captured: list = []

    class FakeLLM:
        async def ainvoke(self, messages: list) -> AIMessage:
            captured.extend(messages)
            return AIMessage(content="ok")

    monkeypatch.setattr(builder_module, "get_skill_store", lambda: store)
    monkeypatch.setattr(builder_module, "_render_user_docs", lambda: "[DOCS]")
    monkeypatch.setattr(builder_module, "_render_terminal_block", lambda: "[TERMINALS]")
    monkeypatch.setattr(builder_module.UserConfig, "load", lambda: {"api_format": "openai"})
    agent = builder_module.AgentBuilder(name="test", prompt="[PROMPT]", tools=[])
    monkeypatch.setattr(agent, "_build_llm", lambda: FakeLLM())
    asyncio.run(agent._llm_call({"messages": [HumanMessage(content="hi")]}))
    return captured[0].content


def test_read_skill_returns_full_markdown(store: SkillStore) -> None:
    result = skills_tool.read_skill.func("nginx-502")
    assert "Check nginx -t first." in result


def test_read_skill_rejects_path(store: SkillStore) -> None:
    result = skills_tool.read_skill.func("../nginx-502")
    assert "invalid skill name" in result


def test_read_skill_disabled(store: SkillStore) -> None:
    store.set_enabled("nginx-502", False)
    result = skills_tool.read_skill.func("nginx-502")
    assert "disabled" in result


def test_read_skill_missing(store: SkillStore) -> None:
    assert skills_tool.read_skill.func("ghost") == "skill not found: ghost"


def test_read_skill_invalid_content(store: SkillStore) -> None:
    folder = store.root / "broken"
    folder.mkdir()
    (folder / "SKILL.md").write_text("# no frontmatter\n", encoding="utf-8")
    assert "frontmatter" in skills_tool.read_skill.func("broken")


def _long_content(length: int) -> str:
    """Build a valid skill of exactly `length` characters whose pages all differ."""
    filler = "".join(f"line {i}\n" for i in range(length))
    return (VALID + filler)[:length]


def test_read_skill_first_page_points_to_next_offset(store: SkillStore) -> None:
    content = _long_content(9000)
    store.update_skill("nginx-502", content)
    result = skills_tool.read_skill.invoke({"name": "nginx-502"})
    assert result.startswith(content[:4000])
    marker = result[4000:]
    assert 'read_skill(name="nginx-502", offset=4000)' in marker
    assert "9000" in marker


def test_read_skill_later_pages_reach_the_end(store: SkillStore) -> None:
    content = _long_content(9000)
    store.update_skill("nginx-502", content)
    middle = skills_tool.read_skill.invoke({"name": "nginx-502", "offset": 4000})
    assert middle.startswith(content[4000:8000])
    assert "offset=8000" in middle[4000:]
    last = skills_tool.read_skill.invoke({"name": "nginx-502", "offset": 8000})
    assert last == content[8000:]


def test_read_skill_exact_page_has_no_marker(store: SkillStore) -> None:
    content = _long_content(4000)
    store.update_skill("nginx-502", content)
    assert skills_tool.read_skill.func("nginx-502") == content


@pytest.mark.parametrize("offset", [-1, len(VALID), len(VALID) + 1])
def test_read_skill_rejects_invalid_offset(store: SkillStore, offset: int) -> None:
    result = skills_tool.read_skill.func("nginx-502", offset)
    assert result.startswith(f"invalid offset: {offset}")
    assert str(len(VALID)) in result


def test_read_skill_is_registered_by_name_and_module() -> None:
    assert ALL_TOOLS_BY_NAME["read_skill"] is skills_tool.read_skill
    assert get_tools(["skills"]) == [skills_tool.read_skill]


def test_catalog_injected_between_docs_and_terminals(
    store: SkillStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    prompt = _capture_system_prompt(monkeypatch, store)
    assert "- nginx-502: Diagnose nginx 502." in prompt
    assert prompt == "[PROMPT][DOCS]" + store.render_catalog() + "[TERMINALS]"


def test_no_catalog_when_no_skill_enabled(
    store: SkillStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    store.set_enabled("nginx-502", False)
    assert _capture_system_prompt(monkeypatch, store) == "[PROMPT][DOCS][TERMINALS]"


def test_all_agents_include_read_skill() -> None:
    AgentRegistry().reload()
    for name in ("terminal", "chat", "craft"):
        config = AgentRegistry().get(name)
        assert config is not None
        assert "read_skill" in config.tool_modules
    AgentFactory().reload()
