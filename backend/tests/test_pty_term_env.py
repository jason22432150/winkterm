from __future__ import annotations

import os
import re
import select
import sys
import time

import pytest

from backend.terminal.pty_manager import PtyManager

# Printed line only; the echoed command still contains the unexpanded $TERM.
_TERM_LINE = re.compile(rb"(?:^|[\r\n])(?:[$#] )?WINKTERM_TERM=([A-Za-z0-9._+-]+)(?=[\r\n])")


def _read_until_term_value(proc: object, timeout: float = 3.0) -> bytes:
    fd = proc.fd  # type: ignore[attr-defined]
    deadline = time.time() + timeout
    buf = b""
    while time.time() < deadline:
        remaining = max(0.0, deadline - time.time())
        ready, _, _ = select.select([fd], [], [], remaining)
        if not ready:
            break
        try:
            chunk = os.read(fd, 4096)
        except OSError:
            break
        if not chunk:
            break
        buf += chunk
        if _TERM_LINE.search(buf):
            break
    return buf


@pytest.mark.skipif(sys.platform == "win32", reason="Unix PTY TERM handling")
def test_unix_pty_overrides_parent_dumb_term(monkeypatch: pytest.MonkeyPatch) -> None:
    """GUI/IDE launches often inherit TERM=dumb; the PTY must still advertise xterm."""
    monkeypatch.setenv("TERM", "dumb")
    pty = PtyManager()
    pty.spawn(shell="/bin/sh", cols=80, rows=24)
    try:
        pty.write(b"echo WINKTERM_TERM=$TERM\n")
        output = _read_until_term_value(pty._proc)
        match = _TERM_LINE.search(output)
        assert match, f"did not observe printed TERM, output={output!r}"
        assert match.group(1).decode("utf-8", errors="replace") == "xterm-256color"
    finally:
        pty.terminate()


def test_term_parser_accepts_prompt_and_excludes_echo_or_partial_output() -> None:
    sample = b"echo WINKTERM_TERM=$TERM\r\n$ WINKTERM_TERM=xterm-256color\r\n$ "
    match = _TERM_LINE.search(sample)
    assert match and match.group(1) == b"xterm-256color"
    assert _TERM_LINE.search(b"$ echo WINKTERM_TERM=$TERM\r\n") is None
    assert _TERM_LINE.search(b"$ WINKTERM_TERM=xterm-") is None
