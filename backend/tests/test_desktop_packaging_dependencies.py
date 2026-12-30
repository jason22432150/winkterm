"""Packaging policy: retired dependencies stay out, even in a stale build venv."""
import ast
from pathlib import Path

from packaging.requirements import Requirement
from packaging.utils import canonicalize_name

ROOT = Path(__file__).resolve().parents[2]


def _requirements() -> set[str]:
    lines = (ROOT / "backend/requirements.txt").read_text(encoding="utf-8").splitlines()
    return {canonicalize_name(Requirement(text).name) for line in lines if (text := line.split("#", 1)[0].strip())}


def _analysis() -> ast.Call:
    spec = ast.parse((ROOT / "build/winkterm.spec").read_text(encoding="utf-8"))
    return next(node for node in ast.walk(spec) if isinstance(node, ast.Call)
                and isinstance(node.func, ast.Name) and node.func.id == "Analysis")


def _keyword(call: ast.Call, key: str) -> ast.AST:
    return next(kw.value for kw in call.keywords if kw.arg == key)


def test_cursor_sdk_not_a_required_dependency():
    assert "cursor-sdk" not in _requirements()


def test_desktop_analysis_excludes_retired_cursor_sdk():
    analysis = _analysis()
    assert "cursor_sdk" in ast.literal_eval(_keyword(analysis, "excludes"))
    for key in ("binaries", "datas", "hiddenimports"):
        assert "cursor_sdk" not in ast.unparse(_keyword(analysis, key))
    spec = ast.parse((ROOT / "build/winkterm.spec").read_text(encoding="utf-8"))
    for call in (node for node in ast.walk(spec) if isinstance(node, ast.Call)):
        if isinstance(call.func, ast.Name) and call.func.id == "collect_all":
            assert ast.unparse(call) != "collect_all('cursor_sdk')"
    hidden = ast.literal_eval(_keyword(analysis, "hiddenimports"))
    assert {"backend.agent.cursor_cli", "backend.agent.cursor_acp", "backend.agent.cursor_mcp", "backend.agent.cursor_provider"}.issubset(hidden)


def test_unused_community_integration_not_a_required_dependency():
    assert "langchain-community" not in _requirements()


def test_desktop_analysis_keeps_supported_ai_adapters_without_unused_integrations():
    analysis = _analysis()
    hidden = set(ast.literal_eval(_keyword(analysis, "hiddenimports")))
    retired = {"langchain_community", "langchain_classic", "langchain_text_splitters"}
    assert hidden.isdisjoint(retired)
    assert "langchain_openai.embeddings" not in hidden
    excluded = set(ast.literal_eval(_keyword(analysis, "excludes")))
    # Optional imports can otherwise pull these large former transitive
    # dependencies back in when packaging from an old developer venv.
    assert (retired | {"numpy", "sqlalchemy"}).issubset(excluded)
    required = {"langchain_core", "langchain_openai", "langchain_anthropic", "langgraph", "paramiko", "mcp", "webview", "cryptography", "sqlite3", "tiktoken_ext"}
    assert required.issubset(hidden)
    assert required.isdisjoint(excluded)
