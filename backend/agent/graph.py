"""Agent graph entry point (kept for backward compatibility).

This file is now just a convenience entry point; the actual graph
construction is done by factory.py.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

from backend.agent.factory import get_agent

if TYPE_CHECKING:
    from langgraph.graph import CompiledGraph


def get_graph() -> CompiledGraph:
    """Get the compiled graph for the in-terminal Agent (backward compatible).

    This function keeps the original API unchanged, but internally uses
    the new factory pattern. The factory does the caching: a second cache
    here would keep the old tools after a reload.
    """
    return get_agent("terminal")
