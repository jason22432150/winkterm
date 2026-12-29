"""Skill loading tools for built-in agents."""

from __future__ import annotations

from langchain_core.tools import tool

from backend.agent.skills import get_skill_store
from backend.agent.tools.truncate import TOOL_RESULT_LIMIT


@tool
def read_skill(name: str, offset: int = 0) -> str:
    """Read one enabled skill's SKILL.md by name, one page at a time.

    Call this after the catalog description matches the current task.
    Pass the skill name only, never a filesystem path.
    A long skill ends with a marker giving the next offset; call again with
    that offset until no marker remains, so that no instructions are missed.
    """
    try:
        content = get_skill_store().read_enabled_skill(name)
    except FileNotFoundError:
        # The store's exception carries only the name, which would not read as an error.
        return f"skill not found: {name}"
    except ValueError as exc:
        return str(exc)
    if not 0 <= offset < len(content):
        return f"invalid offset: {offset} (skill has {len(content)} characters)"
    end = offset + TOOL_RESULT_LIMIT
    page = content[offset:end]
    if end >= len(content):
        return page
    # truncate_tool_result's marker has no offset, so the rest would be unreachable.
    return (
        f"{page}\n\n...(showing characters {offset}-{end} of {len(content)}; "
        f'to continue, call read_skill(name="{name}", offset={end}))'
    )


SKILL_TOOLS = [read_skill]
SKILL_TOOLS_BY_NAME = {t.name: t for t in SKILL_TOOLS}
