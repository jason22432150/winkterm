from __future__ import annotations

import pytest

from backend.agent.tools.truncate import truncate_tool_result


def test_long_string_is_cut_and_marked() -> None:
    assert truncate_tool_result("x" * 4001) == "x" * 4000 + "...(已截断,原长 4001)"


@pytest.mark.parametrize("value", ["", "short", "x" * 4000])
def test_string_within_limit_is_unchanged(value: str) -> None:
    assert truncate_tool_result(value) == value


@pytest.mark.parametrize("key", ["output", "stdout"])
def test_dict_output_fields_are_truncated_without_mutating_input(key: str) -> None:
    original = {key: "x" * 5000, "other": "y" * 5000, "exit_code": 0}
    result = truncate_tool_result(original)
    assert result == {
        key: "x" * 4000 + "...(已截断,原长 5000)",
        "other": "y" * 5000,
        "exit_code": 0,
    }
    assert original[key] == "x" * 5000


def test_dict_short_or_non_string_fields_are_unchanged() -> None:
    value = {"output": "short", "stdout": None}
    assert truncate_tool_result(value) == value


@pytest.mark.parametrize("value", [None, 42, ["x" * 5000]])
def test_other_types_are_returned_unchanged(value: object) -> None:
    assert truncate_tool_result(value) is value


def test_traditional_locale_preserves_terminal_text_and_only_translates_marker():
    from backend.utils.diagnostic_locale import diagnostic_locale
    raw = "实际输出文件" * 900
    token = diagnostic_locale.set("zh-TW")
    try:
        assert truncate_tool_result(raw) == raw[:4000] + f"...(已截斷，原長 {len(raw)})"
    finally:
        diagnostic_locale.reset(token)
    assert truncate_tool_result(raw).endswith(f"...(已截断,原长 {len(raw)})")
