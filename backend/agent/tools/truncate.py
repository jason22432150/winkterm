"""Shared truncation policy for agent tool results."""

from __future__ import annotations

from backend.utils.diagnostic_locale import diagnostic

# Maximum characters of content one tool call returns. The chat handler caps results
# at 5000, which leaves room for a truncation or pagination marker after the content.
TOOL_RESULT_LIMIT = 4000


def truncate_tool_result(value: object, limit: int = TOOL_RESULT_LIMIT) -> object:
    """Truncate tool results to avoid flooding the LLM context in one return.

    Strings are cut directly; for dicts only the `output` and `stdout` fields
    are cut, on a shallow copy. Any other value is returned unchanged.
    """
    if isinstance(value, str):
        return _truncate_text(value, limit)
    if isinstance(value, dict):
        out = dict(value)
        for k in ("output", "stdout"):
            if isinstance(out.get(k), str):
                out[k] = _truncate_text(out[k], limit)
        return out
    return value


def _truncate_text(text: str, limit: int) -> str:
    if len(text) <= limit:
        return text
    return text[:limit] + diagnostic(f"...(已截断,原长 {len(text)})", f"...(已截斷，原長 {len(text)})")
