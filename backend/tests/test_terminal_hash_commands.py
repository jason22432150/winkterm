from __future__ import annotations

from backend.terminal.ws_handler import TerminalWSHandler


def test_terminal_handler_has_no_hash_chat_entry_points() -> None:
    assert not hasattr(TerminalWSHandler, "hookinput")
    assert not hasattr(TerminalWSHandler, "agent_invoke")
    assert not hasattr(TerminalWSHandler, "_parse_last_command_from_screen")
