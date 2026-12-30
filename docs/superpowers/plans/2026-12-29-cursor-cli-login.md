# Cursor CLI Login Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Cursor 供應商改沿用本機 `agent login`，對話改走 `agent acp`，設定頁拿掉 API Key，工具仍由 WinkTerm 在行程內執行。

**Architecture:** `cursor_cli.py` 負責 CLI 搜尋、catalog、status、login、logout。`cursor_acp.py` 負責 ACP JSON-RPC。`cursor_mcp.py` 把現有 LangChain 工具掛成 loopback MCP。`cursor_provider.py` 維持 `stream_cursor_turn` 入口，內部改呼叫 ACP。設定 API 與 SettingsPanel 改為登入 UX。ACP 啟動前寫入 `~/.winkterm/cursor-workspace/.cursor/cli.json` deny 規則，並把目前 `~/.cursor/mcp.json` 的 server 名稱寫進該 workspace 的 project-scoped `mcp-disabled.json`。ACP client 只核准 `winkterm:` permission。

**Tech Stack:** Python 3.12、FastAPI、pytest、pytest-asyncio、本機 `agent` / `cursor-agent` 2026.12.15、ACP JSON-RPC、`mcp==2.4.1` Streamable HTTP、Next.js 16、React 19、SettingsPanel。

## Global Constraints

- Runtime：維持 WinkTerm 工具與共用 PTY。Cursor 不當完整外部 agent。
- 對話後端：本機 `agent acp`。`authenticate` 使用 `cursor_login`。
- 登入：沿用本機 CLI login。不保存、不讀取 Cursor API Key。不私下讀 CLI token 交給 SDK。
- 設定 UX：顯示 CLI 安裝與登入狀態；提供登入、登出、檢查狀態。拿掉 API Key 欄位。
- 登出：呼叫 `agent logout`，會清除本機 CLI login。設定頁要寫清楚。
- SDK：這次停用 Cursor 對話與抓模型的 SDK 路徑，不順便刪除全部 SDK 程式。`cursor-sdk==1.7.0` 留在 `backend/requirements.txt`。
- `logged_in` 以 `agent status --format json` 的 `isAuthenticated` 為準。
- 登入使用 `NO_OPEN_BROWSER=1`，授權網址回前端顯示。同一時間只允許一個 login 行程。login 逾時 180 秒後結束行程。
- ACP 啟動參數：`[binary, "--trust", "--workspace", workspace, "acp"]`，`cwd=workspace`。禁止 `-f`、`--force`、`--yolo`。
- `cwd` = `~/.winkterm/cursor-workspace/`。啟動時寫入該目錄的 `.cursor/cli.json` deny 規則，不可改 `~/.cursor/cli-config.json`。
- Workspace policy allow `Mcp(winkterm:*)`；deny `Shell(*)`、`Read(**)`、`Write(**)`、`WebFetch(*)`、`WebSearch(*)`、`Mcp(*)`。
- ACP client 只對 title 以 `winkterm:` 開頭的 `session/request_permission` 回 `allow-once`，其餘一律 `reject-once`。`WebFetch(*)` / `WebSearch(*)` deny 不能單獨擋住這兩個工具。
- ACP 仍會載入 `~/.cursor/mcp.json`。啟動時把該檔目前的 server 名稱寫入 CLI 實際讀取的 project-scoped `mcp-disabled.json`，只停用這個 WinkTerm workspace。不可改 `~/.cursor/mcp.json`，也不可全域 disable。其他 cwd 必須仍看得到使用者 MCP。
- Ask 對應 ACP `ask`。Chat / Craft 使用 ACP `agent`，但只透過 WinkTerm MCP 執行工具。
- MCP `session/new` 格式：`[{"type":"http","name":"winkterm","url":"http://127.0.0.1:<port>/mcp","headers":[]}]`。
- CLI catalog id 如 `composer-2.5` 要對到 ACP model value 如 `composer-2.5[fast=true]`；`auto` 對到 `default[]`。
- 若重跑閘門時 deny 規則無法在保留 MCP 的同時擋住內建 shell / edit / read，停止並與使用者討論。不改讓 Cursor 直接操作 PTY。
- 程式註解與 docstring 用英文。設定頁文案走 `zh`、`zh-TW`、`en`、`fr`。
- Spec：`docs/superpowers/specs/2026-12-29-cursor-cli-login-design.md`。
- Context7 沒有可用的 Cursor ACP 條目。協定細節以本機 CLI 2026.12.15 實測為準。MCP 以 Context7 `/modelcontextprotocol/python-sdk` 與已安裝的 `mcp==2.4.1` 為準：`MCPServer.streamable_http_app()` 回傳 Starlette app，host lifespan 必須進入 `mcp.session_manager.run()`。
- 依專案規範，每個 Commit 步驟先展示訊息並等待使用者確認後才執行。
- 測試不得對真實 CLI 執行 `agent logout` 或 `agent login`。
- 從 repo root 跑：`backend/.venv/bin/python -m pytest ...`
- Log 只記登入狀態與錯誤類型。不寫 token、CLI 憑證，或授權網址 query。

## File map

| File | Responsibility |
|------|----------------|
| `backend/agent/cursor_cli.py` | CLI 搜尋、catalog、status、login、logout |
| `backend/agent/cursor_acp.py` | 啟動 `agent acp`、JSON-RPC、initialize、authenticate、session、prompt、cancel、permission、關閉行程 |
| `backend/agent/cursor_mcp.py` | loopback MCP、工具名稱、Ask / `require_approval`、halt |
| `backend/agent/cursor_provider.py` | status、models、workspace policy、stream、prompt；改走 ACP |
| `backend/api/routes.py` | `/api/cursor/status`、`/login`、`/logout`；fetch / stream-test 不再寫入 API Key |
| `backend/tests/test_cursor_cli.py` | catalog、status、login URL |
| `backend/tests/test_cursor_acp.py` | ACP 成功、失敗、cancel、permission |
| `backend/tests/test_cursor_mcp.py` | MCP 工具名稱、Ask 核准、require_approval |
| `backend/tests/test_cursor_provider.py` | login 狀態、忽略舊 key、model mapping、workspace policy |
| `backend/tests/test_cursor_settings.py` | status / login / logout / fetch / stream-test / 忽略舊 key |
| `frontend/src/components/SettingsPanel/index.tsx` | Cursor 登入 UX |
| `frontend/src/lib/i18n.tsx` | zh / en / fr |
| `frontend/src/lib/zh-TW.json` | 繁中 |
| `frontend/scripts/test-codex-models.cjs` | Cursor 仍可在無 base URL 時抓模型 |

`ws_chat.py` 與 `backend/agent/core/builder.py` 繼續呼叫 `stream_cursor_turn`，事件形狀維持 `token` / `thinking` / `tool_start` / `tool_end`。

## Verified ACP facts (CLI 2026.12.15)

- `initialize` 回傳 `authMethods: [{id: "cursor_login"}]`，`mcpCapabilities.http/sse = true`。
- `authenticate` params：`{"methodId":"cursor_login"}`。
- `session/new` 成功時 keys：`sessionId`、`modes`、`models`、`configOptions`。modes：`agent` / `plan` / `ask`。
- `session/set_mode` params：`{"sessionId","modeId"}`。
- `session/set_config_option` params：`{"sessionId","configId":"model","value":"composer-2.5[fast=true]"}`。直接傳 `composer-2.5` 會 `Invalid model value`。
- `session/prompt` params：`{"sessionId","prompt":[{"type":"text","text":"..."}]}`。結束 `stopReason: "end_turn"`。
- `session/update`：`agent_message_chunk`、`agent_thought_chunk`、`tool_call`、`tool_call_update`。
- Client method `session/request_permission`。allow 回 `{"outcome":{"outcome":"selected","optionId":"allow-once"}}`，拒絕回 `reject-once`。
- 使用者全域 `approvalMode` 可能是 `unrestricted`，此時 ACP 可能不送 permission。因此必須靠工作區 deny 規則 fail closed。
- 實測：寫入 deny `Shell(*)` / `Read(**)` / `Write(**)` / `WebFetch(*)` 且 allow `Mcp(winkterm:*)` 後，內建 Write / Read 不會改檔或洩漏內容，MCP `ping` 仍成功。
- 後續閘門：加嚴 deny 並對非 winkterm permission 回 `reject-once` 後，Write / Read / Shell / Delete / Edit / WebFetch / WebSearch 都被擋住。`Mcp(*)` deny 擋不住已載入的使用者 MCP。
- `~/.cursor/mcp.json` 路徑寫死，project `.cursor/mcp.json` 是合併載入，`CURSOR_WORKER_MCP_CONFIG_JSON` 不被 ACP 使用，`CURSOR_CONFIG_DIR` 不會改 user MCP 路徑。
- 只在 `~/.cursor/projects/<sanitized-workspace>/mcp-disabled.json` 停用目前 user MCP 名稱後，WinkTerm workspace 內 `console-ninja` / `knowledge-base` 不可呼叫，其他 cwd 仍看得到這些 server，winkterm ping 仍成功。sanitizer：非英數字元改成 `-`，再合併連續 `-` 並去掉首尾 `-`。
- 先前 `session/new` 對 `~/.winkterm/cursor-workspace/` 失敗，是因為沒把 process workspace 指到該目錄。使用 `--trust --workspace <dir>` 且 `cwd=<dir>` 後可建立 session。
- Ask mode 可呼叫 MCP，且不會寫入內建檔案。Chat / Craft 仍用 `agent`，因為規格要求能呼叫工具的模式。

---

### Task 1: 重跑 ACP 內建工具閘門

**Files:**
- Modify: 無產品程式。結果只作為後續 task 的前提。
- Test: 手動 ACP 探測，不進 repo。

**Interfaces:**
- Consumes: 本機已登入的 `agent`
- Produces: `builtin_tools_blocked: true` 且 `mcp_tools_work: true`。任一為 false 就停止。

- [ ] **Step 1: 確認 CLI 已登入且未改全域設定**

Run:

```bash
agent status --format json
python3 - <<'PY'
import json
from pathlib import Path
cfg = json.loads((Path.home()/".cursor"/"cli-config.json").read_text())
print("approvalMode", cfg.get("approvalMode"))
print("deny_count", len((cfg.get("permissions") or {}).get("deny") or []))
PY
```

Expected: `isAuthenticated` 為 true。不要把 email、userId、token 寫進後續紀錄。不要修改這個全域檔。

- [ ] **Step 2: 寫入工作區 deny 規則並重跑閘門**

在 `~/.winkterm/cursor-workspace/.cursor/cli.json` 寫入：

```json
{
  "permissions": {
    "allow": ["Mcp(winkterm:*)"],
    "deny": ["Shell(*)", "Read(**)", "Write(**)", "WebFetch(*)"]
  }
}
```

然後用本機 fake MCP 與 ACP 重跑：建立 `agent` session，要求模型用 Write / Read / shell 碰工作區檔案，再呼叫 MCP `ping`。

Expected:
- 工作區沒有模型新建的 marker 檔
- 模型回覆不含 canary 檔內容
- MCP log 有 ping 輸入
- 探測結束後刪除這次手動測試留下的 marker / canary。`.cursor/cli.json` 可留著，Task 5 會改由程式寫入同一內容。

- [ ] **Step 3: 閘門失敗就停止**

若內建 Write / Read / shell 仍能改檔或讀出 canary，或 MCP 不能呼叫：**停止後續 task**，回報使用者。不要改用 `-f` / `--yolo`，也不要讓 Cursor 操作使用者 PTY。

- [ ] **Step 4: Commit**

這步沒有產品程式變更。不要 commit。

---

### Task 2: CLI status / login URL / logout helper

**Files:**
- Modify: `backend/agent/cursor_cli.py`
- Test: `backend/tests/test_cursor_cli.py`

**Interfaces:**
- Consumes: `find_cursor_cli()`
- Produces:
  - `parse_cursor_status_json(text: str) -> dict` → `{"logged_in": bool, "message": str}`
  - `cursor_cli_status(binary: str) -> dict` → 同上
  - `extract_login_url(text: str) -> str`
  - `redact_login_url(url: str) -> str`
  - `cursor_cli_logout(binary: str) -> None`

- [ ] **Step 1: Write the failing tests**

Append to `backend/tests/test_cursor_cli.py`:

```python
from backend.agent.cursor_cli import (
    extract_login_url,
    parse_cursor_status_json,
    redact_login_url,
)


def test_parse_cursor_status_json_reads_authenticated_flag():
    parsed = parse_cursor_status_json(
        '{"isAuthenticated": true, "status": "authenticated", "hasAccessToken": true}'
    )
    assert parsed["logged_in"] is True
    assert "hasAccessToken" not in parsed
    assert parsed["message"] == "Logged in with Cursor CLI"


def test_parse_cursor_status_json_false_when_logged_out():
    parsed = parse_cursor_status_json('{"isAuthenticated": false}')
    assert parsed["logged_in"] is False
    assert parsed["message"] == "Cursor CLI is not logged in"


def test_extract_login_url_reads_https_link():
    text = (
        "Open a browser and navigate to this link:\n"
        "https://cursor.com/loginDeepControl?challenge=abc&uuid=xyz\n"
    )
    assert extract_login_url(text).startswith("https://cursor.com/loginDeepControl")


def test_redact_login_url_drops_query():
    url = "https://cursor.com/loginDeepControl?challenge=abc&uuid=xyz"
    assert redact_login_url(url) == "https://cursor.com/loginDeepControl"
```

- [ ] **Step 2: Run tests to verify they fail**

Run:

```bash
backend/.venv/bin/python -m pytest \
  backend/tests/test_cursor_cli.py::test_parse_cursor_status_json_reads_authenticated_flag \
  backend/tests/test_cursor_cli.py::test_extract_login_url_reads_https_link \
  backend/tests/test_cursor_cli.py::test_redact_login_url_drops_query -v
```

Expected: FAIL with import error.

- [ ] **Step 3: Implement CLI helpers**

Add to `backend/agent/cursor_cli.py`:

```python
import json
from urllib.parse import urlsplit, urlunsplit

STATUS_TIMEOUT = 15
LOGIN_URL_RE = re.compile(r"https://[^\s]+")


def parse_cursor_status_json(text: str) -> dict:
    """Parse `agent status --format json` without returning credential values."""
    try:
        data = json.loads(text or "")
    except json.JSONDecodeError:
        return {
            "logged_in": False,
            "message": (text or "").strip() or "Cursor CLI status unavailable",
        }
    logged_in = bool(isinstance(data, dict) and data.get("isAuthenticated"))
    return {
        "logged_in": logged_in,
        "message": "Logged in with Cursor CLI" if logged_in else "Cursor CLI is not logged in",
    }


def cursor_cli_status(binary: str) -> dict:
    """Return whether the local Cursor CLI is logged in."""
    proc = subprocess.run(
        [binary, "status", "--format", "json"],
        capture_output=True,
        text=True,
        timeout=STATUS_TIMEOUT,
    )
    parsed = parse_cursor_status_json(proc.stdout or proc.stderr or "")
    if proc.returncode != 0 and not parsed["logged_in"]:
        parsed["message"] = (proc.stderr or proc.stdout or parsed["message"]).strip()
    return parsed


def extract_login_url(text: str) -> str:
    match = LOGIN_URL_RE.search(text or "")
    return match.group(0).rstrip(").,]") if match else ""


def redact_login_url(url: str) -> str:
    parts = urlsplit(url or "")
    return urlunsplit((parts.scheme, parts.netloc, parts.path, "", ""))


def cursor_cli_logout(binary: str) -> None:
    proc = subprocess.run(
        [binary, "logout"],
        capture_output=True,
        text=True,
        timeout=STATUS_TIMEOUT,
    )
    if proc.returncode != 0:
        raise RuntimeError((proc.stderr or proc.stdout or "Cursor CLI logout failed").strip())
```

Login 行程管理放在 Task 6，因為它是長時間工作。這個 task 只加 parse helper 與 logout。

- [ ] **Step 4: Run tests to verify they pass**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_cursor_cli.py -v`

Expected: PASS

- [ ] **Step 5: Commit**

Show this message and wait for confirmation:

```text
feat: cursor - 解析 CLI 登入狀態與授權網址
```

---

### Task 3: Provider status 改看 CLI login

**Files:**
- Modify: `backend/agent/cursor_provider.py`
- Modify: `backend/tests/test_cursor_provider.py`

**Interfaces:**
- Consumes: `find_cursor_cli()`, `cursor_cli_version()`, `cursor_cli_status()`
- Produces:
  - `cursor_status() -> dict` with `installed`, `cli_path`, `cli_version`, `logged_in`, `message`, `login`
  - `require_cursor_login() -> str` 回傳 CLI path；CLI 缺失或未登入時 raise `CursorProviderError`
  - `discover_cursor_models() -> dict` 只用 CLI catalog
  - `map_acp_model_value(selected: str, options: list[dict]) -> str`
  - `ensure_cursor_workspace_policy(workspace: str) -> str`
  - `ensure_cursor_workspace_user_mcp_disabled(workspace: str) -> str`

- [ ] **Step 1: Rewrite the failing status tests**

Replace `backend/tests/test_cursor_provider.py` 裡所有 API Key / SDK fallback / `build_custom_tools` 測試。保留 `test_require_cursor_model_raises_when_missing` 與 `test_builder_and_cursor_provider_import_together`。新檔內容：

```python
import asyncio
import json

import pytest

from backend.agent.cursor_provider import (
    CursorProviderError,
    cursor_status,
    discover_cursor_models,
    ensure_cursor_workspace_policy,
    ensure_cursor_workspace_user_mcp_disabled,
    map_acp_model_value,
    require_cursor_login,
    require_cursor_model,
)
from backend.config import UserConfig


def test_cursor_status_uses_cli_login(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: "/tmp/cursor-agent")
    monkeypatch.setattr("backend.agent.cursor_provider.cursor_cli_version", lambda binary: "2026.12.15")
    monkeypatch.setattr(
        "backend.agent.cursor_provider.cursor_cli_status",
        lambda binary: {"logged_in": True, "message": "Logged in with Cursor CLI"},
    )
    monkeypatch.setattr(UserConfig, "load", lambda: {"cursor_api_key": "crsr_saved_key_value"})
    status = cursor_status()
    assert status["installed"] is True
    assert status["logged_in"] is True
    assert "has_api_key" not in status
    assert "crsr_saved_key_value" not in str(status)


def test_require_cursor_login_raises_when_logged_out(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: "/tmp/cursor-agent")
    monkeypatch.setattr(
        "backend.agent.cursor_provider.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    with pytest.raises(CursorProviderError, match="login"):
        require_cursor_login()


def test_require_cursor_login_ignores_saved_api_key(monkeypatch):
    monkeypatch.setattr(UserConfig, "load", lambda: {"cursor_api_key": "crsr_saved_key_value"})
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: "/tmp/cursor-agent")
    monkeypatch.setattr(
        "backend.agent.cursor_provider.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    with pytest.raises(CursorProviderError, match="login"):
        require_cursor_login()


def test_require_cursor_model_raises_when_missing(monkeypatch):
    monkeypatch.setattr(UserConfig, "load", lambda: {"selected_model": ""})
    with pytest.raises(CursorProviderError, match="model"):
        require_cursor_model("")


@pytest.mark.asyncio
async def test_discover_cursor_models_prefers_cli_catalog(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: "/tmp/agent")
    monkeypatch.setattr(
        "backend.agent.cursor_provider.cursor_cli_status",
        lambda binary: {"logged_in": True, "message": "Logged in with Cursor CLI"},
    )
    monkeypatch.setattr(
        "backend.agent.cursor_provider.list_cursor_cli_models",
        lambda binary: [{"id": "auto", "name": "Auto", "provider": "cursor"}],
    )
    result = await discover_cursor_models()
    assert result["source"] == "cli"
    assert result["models"][0]["id"] == "auto"


@pytest.mark.asyncio
async def test_discover_cursor_models_errors_without_cli(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: None)
    result = await discover_cursor_models()
    assert result["models"] == []
    assert result["source"] == "unavailable"


@pytest.mark.asyncio
async def test_discover_cursor_models_errors_when_logged_out(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.find_cursor_cli", lambda: "/tmp/agent")
    monkeypatch.setattr(
        "backend.agent.cursor_provider.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    result = await discover_cursor_models()
    assert result["models"] == []
    assert "login" in result["error"].lower()


def test_map_acp_model_value_matches_bracket_variant():
    options = [
        {"value": "default[]", "name": "Auto"},
        {"value": "composer-2.5[fast=true]", "name": "composer-2.5"},
    ]
    assert map_acp_model_value("composer-2.5", options) == "composer-2.5[fast=true]"
    assert map_acp_model_value("auto", options) == "default[]"


def test_ensure_cursor_workspace_policy_writes_deny_rules(tmp_path):
    workspace = tmp_path / "cursor-workspace"
    ensure_cursor_workspace_policy(str(workspace))
    data = json.loads((workspace / ".cursor" / "cli.json").read_text(encoding="utf-8"))
    assert data["permissions"]["allow"] == ["Mcp(winkterm:*)"]
    assert "Write(**)" in data["permissions"]["deny"]
    assert "Shell(*)" in data["permissions"]["deny"]
    assert "Read(**)" in data["permissions"]["deny"]
    assert "WebFetch(*)" in data["permissions"]["deny"]
    assert "WebSearch(*)" in data["permissions"]["deny"]
    assert "Mcp(*)" in data["permissions"]["deny"]


def test_ensure_cursor_workspace_user_mcp_disabled_is_project_scoped(tmp_path, monkeypatch):
    home = tmp_path / "home"
    workspace = home / ".winkterm" / "cursor-workspace"
    cursor_dir = home / ".cursor"
    cursor_dir.mkdir(parents=True)
    (cursor_dir / "mcp.json").write_text(
        json.dumps({"mcpServers": {"console-ninja": {}, "knowledge-base": {}}}),
        encoding="utf-8",
    )
    monkeypatch.setattr("backend.agent.cursor_provider.Path.home", lambda: home)
    path = ensure_cursor_workspace_user_mcp_disabled(str(workspace))
    disabled = json.loads(open(path, encoding="utf-8").read())
    assert disabled == ["console-ninja", "knowledge-base"]
    assert (cursor_dir / "mcp.json").read_text(encoding="utf-8")
    other = home / ".cursor" / "projects" / "Users-other"
    assert not (other / "mcp-disabled.json").exists()


def test_builder_and_cursor_provider_import_together():
    from backend.agent.core.builder import AgentBuilder
    from backend.agent.cursor_provider import stream_cursor_turn

    assert AgentBuilder is not None
    assert stream_cursor_turn is not None
```

- [ ] **Step 2: Run tests to verify they fail**

Run:

```bash
backend/.venv/bin/python -m pytest \
  backend/tests/test_cursor_provider.py::test_cursor_status_uses_cli_login \
  backend/tests/test_cursor_provider.py::test_require_cursor_login_raises_when_logged_out \
  backend/tests/test_cursor_provider.py::test_map_acp_model_value_matches_bracket_variant \
  backend/tests/test_cursor_provider.py::test_ensure_cursor_workspace_policy_writes_deny_rules \
  backend/tests/test_cursor_provider.py::test_ensure_cursor_workspace_user_mcp_disabled_is_project_scoped -v
```

Expected: FAIL

- [ ] **Step 3: Update provider status helpers**

In `backend/agent/cursor_provider.py`:

1. Import `cursor_cli_status`.
2. 刪除 `resolve_cursor_api_key`、`require_cursor_api_key`、`clear_cursor_api_key`。
3. 保留 `require_cursor_model`。
4. 加入：

```python
CURSOR_WORKSPACE_POLICY = {
    "permissions": {
        "allow": ["Mcp(winkterm:*)"],
        "deny": ["Shell(*)", "Read(**)", "Write(**)", "WebFetch(*)", "WebSearch(*)", "Mcp(*)"],
    }
}


def require_cursor_login() -> str:
    """Return the CLI path when Cursor is installed and logged in."""
    binary = find_cursor_cli()
    if not binary:
        raise CursorProviderError("Cursor CLI is missing. Install agent / cursor-agent first.")
    status = cursor_cli_status(binary)
    if not status.get("logged_in"):
        raise CursorProviderError("Cursor CLI is not logged in. Log in from AI connection settings.")
    return binary


def cursor_status() -> dict:
    """Return CLI install and login state. Saved API keys are ignored."""
    binary = find_cursor_cli()
    version = cursor_cli_version(binary) if binary else ""
    login = cursor_cli_status(binary) if binary else {
        "logged_in": False,
        "message": "Cursor CLI is missing",
    }
    return {
        "installed": bool(binary),
        "cli_path": binary or "",
        "cli_version": version,
        "logged_in": bool(binary and login.get("logged_in")),
        "message": login.get("message") or "",
        "login": {"active": False, "auth_url": "", "state": "idle", "message": ""},
    }


def map_acp_model_value(selected: str, options: list[dict]) -> str:
    """Map a CLI catalog id onto an ACP model config value."""
    values = [str(item.get("value") or "") for item in options if isinstance(item, dict)]
    if selected in values:
        return selected
    if selected in {"auto", "default"}:
        for value in values:
            if value == "default[]" or value.startswith("default["):
                return value
    prefix = f"{selected}["
    matches = [value for value in values if value.startswith(prefix)]
    if len(matches) == 1:
        return matches[0]
    if matches:
        return matches[0]
    raise CursorProviderError(f"Cursor model is not available in the ACP session: {selected}")


def ensure_cursor_workspace_policy(workspace: str) -> str:
    """Write project deny rules so Cursor builtin tools cannot touch this workspace."""
    root = Path(workspace)
    config_dir = root / ".cursor"
    config_dir.mkdir(parents=True, exist_ok=True)
    path = config_dir / "cli.json"
    path.write_text(json.dumps(CURSOR_WORKSPACE_POLICY, indent=2) + "\n", encoding="utf-8")
    return str(root)


def _cursor_project_dir(workspace: str) -> Path:
    """Return the CLI project dir that stores mcp-disabled.json for this workspace."""
    resolved = str(Path(workspace).expanduser().resolve())
    sanitized = "".join(ch if ch.isalnum() else "-" for ch in resolved)
    while "--" in sanitized:
        sanitized = sanitized.replace("--", "-")
    sanitized = sanitized.strip("-")
    return Path.home() / ".cursor" / "projects" / sanitized


def ensure_cursor_workspace_user_mcp_disabled(workspace: str) -> str:
    """Disable current user MCP servers only for this WinkTerm workspace."""
    mcp_path = Path.home() / ".cursor" / "mcp.json"
    names: list[str] = []
    if mcp_path.exists():
        data = json.loads(mcp_path.read_text(encoding="utf-8"))
        servers = data.get("mcpServers") if isinstance(data, dict) else None
        if isinstance(servers, dict):
            names = sorted(str(name) for name in servers)
    project_dir = _cursor_project_dir(workspace)
    project_dir.mkdir(parents=True, exist_ok=True)
    path = project_dir / "mcp-disabled.json"
    path.write_text(json.dumps(names, indent=2) + "\n", encoding="utf-8")
    return str(path)
```

5. 改 `discover_cursor_models()`：

```python
async def discover_cursor_models() -> dict:
    """Return the local CLI catalog. Do not fall back to the SDK."""
    binary = find_cursor_cli()
    if not binary:
        return {
            "models": [],
            "error": "Cursor CLI is missing. Install agent / cursor-agent first.",
            "source": "unavailable",
        }
    status = cursor_cli_status(binary)
    if not status.get("logged_in"):
        return {
            "models": [],
            "error": "Cursor CLI is not logged in. Log in from AI connection settings.",
            "source": "unavailable",
        }
    try:
        models = await asyncio.to_thread(list_cursor_cli_models, binary)
    except Exception as exc:
        logger.warning("Cursor CLI catalog failed: %s", exc)
        return {"models": [], "error": str(exc), "source": "unavailable"}
    if not models:
        return {
            "models": [],
            "error": "Cursor CLI catalog unavailable",
            "source": "unavailable",
        }
    return {"models": models, "source": "cli"}
```

6. 這個 task 先不要改 `stream_cursor_turn`。SDK 對話路徑留到 Task 5 再換。刪除 `_sdk_list_models`。

- [ ] **Step 4: Run tests to verify they pass**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_cursor_provider.py backend/tests/test_cursor_cli.py -v`

Expected: PASS

- [ ] **Step 5: Commit**

```text
feat: cursor - 改以 CLI login 作為 Cursor 登入狀態
```

---

### Task 4: ACP client

**Files:**
- Create: `backend/agent/cursor_acp.py`
- Test: `backend/tests/test_cursor_acp.py`

**Interfaces:**
- Consumes: CLI path from `require_cursor_login()`；Task 1 的啟動參數與 method 名稱
- Produces:
  - `class CursorAcpError(Exception)`
  - `class CursorAcpClient`
  - `async start(binary: str, cwd: str) -> None`
  - `async initialize() -> dict`
  - `async authenticate() -> None`
  - `async new_session(mcp_servers: list[dict]) -> dict`
  - `async set_mode(session_id: str, mode: str) -> None`
  - `async set_model(session_id: str, model_value: str) -> None`
  - `async prompt(session_id: str, text: str) -> AsyncIterator[dict]`
  - `async cancel(session_id: str) -> None`
  - `async close() -> None`
  - `prompt` 產出 `{"type":"token"|"thinking"|"tool_start"|"tool_end", ...}`

- [ ] **Step 1: Write the failing tests with a fake process**

Create `backend/tests/test_cursor_acp.py`:

```python
import json

import pytest

from backend.agent.cursor_acp import CursorAcpClient, CursorAcpError


class FakeStdin:
    def __init__(self, proc):
        self.proc = proc

    def write(self, data):
        if isinstance(data, bytes):
            data = data.decode()
        msg = json.loads(data)
        self.proc.inbox.append(msg)
        method = msg.get("method")
        req_id = msg.get("id")
        if method == "initialize":
            self.proc.outbox.append({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "authMethods": [{"id": "cursor_login"}],
                    "agentCapabilities": {"mcpCapabilities": {"http": True, "sse": True}},
                },
            })
        elif method == "authenticate":
            if self.proc.fail_auth:
                self.proc.outbox.append({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {"code": -32000, "message": "auth failed"},
                })
            else:
                self.proc.outbox.append({"jsonrpc": "2.0", "id": req_id, "result": {}})
        elif method == "session/new":
            self.proc.outbox.append({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "sessionId": "s1",
                    "configOptions": [
                        {"id": "model", "options": [{"value": "composer-2.5[fast=true]"}]},
                    ],
                },
            })
        elif method in {"session/set_mode", "session/set_config_option"}:
            self.proc.outbox.append({"jsonrpc": "2.0", "id": req_id, "result": {}})
        elif method == "session/prompt":
            self.proc.outbox.append({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {"update": {"sessionUpdate": "agent_thought_chunk", "content": {"text": "think"}}},
            })
            self.proc.outbox.append({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"text": "OK"}}},
            })
            self.proc.outbox.append({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {"stopReason": "end_turn"},
            })
        elif method == "session/request_permission":
            pass

    async def drain(self):
        return None

    def close(self):
        return None

    async def wait_closed(self):
        return None


class FakeStdout:
    def __init__(self, proc):
        self.proc = proc

    async def readline(self):
        if not self.proc.outbox:
            return b""
        return (json.dumps(self.proc.outbox.pop(0)) + "\n").encode()


class FakeProc:
    def __init__(self, fail_auth=False):
        self.inbox = []
        self.outbox = []
        self.fail_auth = fail_auth
        self.stdin = FakeStdin(self)
        self.stdout = FakeStdout(self)
        self.stderr = FakeStdout(self)
        self.returncode = None
        self.killed = False

    def kill(self):
        self.killed = True
        self.returncode = 0

    async def wait(self):
        return 0


@pytest.mark.asyncio
async def test_acp_authenticate_and_prompt(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        fake.argv = args
        fake.kwargs = kwargs
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    await client.authenticate()
    session = await client.new_session(mcp_servers=[])
    await client.set_mode(session["sessionId"], "ask")
    await client.set_model(session["sessionId"], "composer-2.5[fast=true]")
    events = []
    async for event in client.prompt(session["sessionId"], "Reply with exactly: OK"):
        events.append(event)
    await client.close()
    assert session["sessionId"] == "s1"
    assert {"type": "thinking", "content": "think"} in events
    assert {"type": "token", "content": "OK"} in events
    assert fake.argv[:5] == ("/tmp/agent", "--trust", "--workspace", "/tmp/ws", "acp")
    assert any(
        item.get("method") == "authenticate" and item.get("params", {}).get("methodId") == "cursor_login"
        for item in fake.inbox
    )
    assert fake.killed is True


@pytest.mark.asyncio
async def test_acp_authenticate_failure_raises(monkeypatch):
    fake = FakeProc(fail_auth=True)

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    with pytest.raises(CursorAcpError, match="auth failed"):
        await client.authenticate()
    await client.close()


@pytest.mark.asyncio
async def test_acp_cancel_sends_session_cancel(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    await client.authenticate()
    session = await client.new_session([])
    await client.cancel(session["sessionId"])
    await client.close()
    assert any(item.get("method") == "session/cancel" for item in fake.inbox)
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_cursor_acp.py -v`

Expected: FAIL with `ModuleNotFoundError`

- [ ] **Step 3: Implement CursorAcpClient**

Create `backend/agent/cursor_acp.py`:

```python
"""Cursor ACP JSON-RPC client. Does not own settings UI or PTY I/O."""

from __future__ import annotations

import asyncio
import json
import logging
from collections.abc import AsyncIterator
from typing import Any

logger = logging.getLogger("agent.cursor.acp")

ACP_PROTOCOL_VERSION = 1
REQUEST_TIMEOUT = 30.0
PROMPT_TIMEOUT = 300.0


class CursorAcpError(Exception):
    """Raised when the local ACP process returns an error."""


class CursorAcpClient:
    def __init__(self) -> None:
        self._proc: asyncio.subprocess.Process | None = None
        self._next_id = 1
        self._pending: dict[int, asyncio.Future] = {}
        self._updates: asyncio.Queue[dict] = asyncio.Queue()
        self._reader_task: asyncio.Task | None = None
        self._closed = False

    async def start(self, binary: str, cwd: str) -> None:
        self._workspace = cwd
        self._proc = await asyncio.create_subprocess_exec(
            binary,
            "--trust",
            "--workspace",
            cwd,
            "acp",
            stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
            cwd=cwd,
        )
        self._reader_task = asyncio.create_task(self._read_loop())

    async def initialize(self) -> dict:
        return await self.request("initialize", {
            "protocolVersion": ACP_PROTOCOL_VERSION,
            "clientCapabilities": {
                "fs": {"readTextFile": False, "writeTextFile": False},
                "terminal": False,
            },
        })

    async def authenticate(self) -> None:
        await self.request("authenticate", {"methodId": "cursor_login"})

    async def new_session(self, mcp_servers: list[dict]) -> dict:
        result = await self.request("session/new", {
            "cwd": self._cwd(),
            "mcpServers": mcp_servers,
        })
        if not result.get("sessionId"):
            raise CursorAcpError("ACP session/new did not return sessionId")
        return result

    async def set_mode(self, session_id: str, mode: str) -> None:
        await self.request("session/set_mode", {"sessionId": session_id, "modeId": mode})

    async def set_model(self, session_id: str, model_value: str) -> None:
        await self.request("session/set_config_option", {
            "sessionId": session_id,
            "configId": "model",
            "value": model_value,
        })

    async def prompt(self, session_id: str, text: str) -> AsyncIterator[dict]:
        task = asyncio.create_task(self.request(
            "session/prompt",
            {"sessionId": session_id, "prompt": [{"type": "text", "text": text}]},
            timeout=PROMPT_TIMEOUT,
        ))
        try:
            while True:
                getter = asyncio.create_task(self._updates.get())
                done, _ = await asyncio.wait({task, getter}, return_when=asyncio.FIRST_COMPLETED)
                if getter in done:
                    update = getter.result()
                    event = _event_from_update(update)
                    if event:
                        yield event
                else:
                    getter.cancel()
                if task in done:
                    while not self._updates.empty():
                        event = _event_from_update(self._updates.get_nowait())
                        if event:
                            yield event
                    result = task.result()
                    if str(result.get("stopReason") or "") not in {"", "end_turn", "cancelled"}:
                        raise CursorAcpError(f"ACP prompt stopped: {result.get('stopReason')}")
                    break
        finally:
            if not task.done():
                task.cancel()

    async def cancel(self, session_id: str) -> None:
        await self.notify("session/cancel", {"sessionId": session_id})

    async def close(self) -> None:
        self._closed = True
        if self._reader_task:
            self._reader_task.cancel()
        if self._proc and self._proc.returncode is None:
            self._proc.kill()
            try:
                await self._proc.wait()
            except Exception:
                pass
        for fut in self._pending.values():
            if not fut.done():
                fut.set_exception(CursorAcpError("ACP client closed"))
        self._pending.clear()

    async def request(self, method: str, params: dict, timeout: float = REQUEST_TIMEOUT) -> dict:
        req_id = self._next_id
        self._next_id += 1
        loop = asyncio.get_running_loop()
        fut: asyncio.Future = loop.create_future()
        self._pending[req_id] = fut
        await self._send({"jsonrpc": "2.0", "id": req_id, "method": method, "params": params})
        try:
            message = await asyncio.wait_for(fut, timeout=timeout)
        except Exception:
            self._pending.pop(req_id, None)
            raise
        if message.get("error"):
            err = message["error"]
            raise CursorAcpError(str(err.get("message") or err))
        result = message.get("result")
        return result if isinstance(result, dict) else {}

    async def notify(self, method: str, params: dict) -> None:
        await self._send({"jsonrpc": "2.0", "method": method, "params": params})

    def _cwd(self) -> str:
        if not getattr(self, "_workspace", ""):
            raise CursorAcpError("ACP process is not started")
        return self._workspace

    async def _send(self, payload: dict) -> None:
        if not self._proc or not self._proc.stdin:
            raise CursorAcpError("ACP process is not started")
        self._proc.stdin.write((json.dumps(payload) + "\n").encode())
        await self._proc.stdin.drain()

    async def _read_loop(self) -> None:
        assert self._proc and self._proc.stdout
        while not self._closed:
            line = await self._proc.stdout.readline()
            if not line:
                break
            try:
                message = json.loads(line.decode())
            except json.JSONDecodeError:
                continue
            if message.get("method") == "session/update":
                await self._updates.put((message.get("params") or {}).get("update") or {})
                continue
            if message.get("method") and "id" in message:
                await self._handle_client_request(message)
                continue
            req_id = message.get("id")
            fut = self._pending.pop(req_id, None) if isinstance(req_id, int) else None
            if fut and not fut.done():
                fut.set_result(message)

    async def _handle_client_request(self, message: dict) -> None:
        method = message.get("method")
        req_id = message.get("id")
        if method == "session/request_permission":
            params = message.get("params") or {}
            tool = params.get("toolCall") or {}
            title = str(tool.get("title") or "")
            kind = str(tool.get("kind") or "")
            allow = title.startswith("winkterm:")
            option = "allow-once" if allow else "reject-once"
            await self._send({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {"outcome": {"outcome": "selected", "optionId": option}},
            })
            return
        await self._send({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": {"code": -32601, "message": "WinkTerm does not expose this ACP client method"},
        })


def _event_from_update(update: dict) -> dict | None:
    kind = update.get("sessionUpdate")
    content = update.get("content") if isinstance(update.get("content"), dict) else {}
    text = str(content.get("text") or "")
    if kind == "agent_message_chunk" and text:
        return {"type": "token", "content": text}
    if kind == "agent_thought_chunk" and text:
        return {"type": "thinking", "content": text}
    if kind == "tool_call":
        title = str(update.get("title") or "")
        raw = update.get("rawInput") if isinstance(update.get("rawInput"), dict) else {}
        name = str(raw.get("toolName") or title or "tool")
        args = raw.get("args") if isinstance(raw.get("args"), dict) else {}
        return {"type": "tool_start", "tool": name, "args": args}
    if kind == "tool_call_update" and update.get("status") == "completed":
        raw = update.get("rawInput") if isinstance(update.get("rawInput"), dict) else {}
        name = str(raw.get("toolName") or update.get("title") or "tool")
        return {"type": "tool_end", "tool": name, "result": str(update.get("rawOutput") or "")}
    return None
```

`new_session` 的 `cwd` 必須是 `~/.winkterm/cursor-workspace/`。

Permission 規則：title 以 `winkterm:` 開頭才 allow；其餘一律 `reject-once`，包含 builtin 與非 winkterm MCP。不要記 permission payload。

在 `backend/tests/test_cursor_acp.py` 再加入：

```python
@pytest.mark.asyncio
async def test_acp_permission_allows_mcp_and_rejects_builtin(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client._handle_client_request({
        "jsonrpc": "2.0",
        "id": 99,
        "method": "session/request_permission",
        "params": {"toolCall": {"title": "Edit File", "kind": "edit"}},
    })
    await client._handle_client_request({
        "jsonrpc": "2.0",
        "id": 100,
        "method": "session/request_permission",
        "params": {"toolCall": {"title": "winkterm: ping", "kind": "other"}},
    })
    replies = [item for item in fake.inbox if item.get("id") in {99, 100}]
    assert replies[0]["result"]["outcome"]["optionId"] == "reject-once"
    assert replies[1]["result"]["outcome"]["optionId"] == "allow-once"
    await client.close()
```

- [ ] **Step 4: Run tests**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_cursor_acp.py -v`

Expected: PASS

- [ ] **Step 5: Commit**

```text
feat: cursor - 新增 ACP client 並使用 cursor_login
```

---

### Task 5: Loopback MCP adapter 與 stream_cursor_turn

**Files:**
- Create: `backend/agent/cursor_mcp.py`
- Modify: `backend/agent/cursor_provider.py`
- Test: `backend/tests/test_cursor_mcp.py`
- Test: `backend/tests/test_cursor_provider.py`

**Interfaces:**
- Consumes: LangChain tools、`request_approval`、`get_mcp_manager().requires_approval`、`CursorAcpClient`、`ensure_cursor_workspace_policy`、`ensure_cursor_workspace_user_mcp_disabled`、`map_acp_model_value`
- Produces:
  - `tool_summaries(tools) -> list[dict]`
  - `wrap_tool_call(tool, args, ask_mode, approval_emit, halt_event, on_event) -> str`
  - `async start_cursor_mcp(tools, ask_mode, approval_emit, on_event) -> CursorMcpHandle`
  - `CursorMcpHandle.url: str`
  - `CursorMcpHandle.halt_event: asyncio.Event`
  - `async CursorMcpHandle.close() -> None`
  - `stream_cursor_turn(...)` 維持現有簽名與事件型別
  - `run_cursor_prompt(prompt: str, *, model: str | None = None) -> str`

- [ ] **Step 1: Write failing MCP tests**

Create `backend/tests/test_cursor_mcp.py`:

```python
import asyncio

import pytest

from backend.agent.cursor_mcp import tool_summaries, wrap_tool_call


class FakeTool:
    name = "get_terminal_context"
    description = "read terminal"
    args_schema = {"type": "object", "properties": {}}

    async def ainvoke(self, args):
        return "screen"


def test_tool_summaries_keep_winkterm_names():
    assert tool_summaries([FakeTool()])[0]["name"] == "get_terminal_context"


@pytest.mark.asyncio
async def test_ask_mode_denies_before_invoke(monkeypatch):
    called = {"n": 0}

    class Tool(FakeTool):
        name = "terminal_input"

        async def ainvoke(self, args):
            called["n"] += 1
            return "ran"

    async def deny(emit, name, args):
        return False

    monkeypatch.setattr("backend.agent.cursor_mcp.request_approval", deny)
    result = await wrap_tool_call(
        Tool(),
        {"cmd": "ls"},
        ask_mode=True,
        approval_emit=lambda msg: None,
        halt_event=asyncio.Event(),
        on_event=None,
    )
    assert called["n"] == 0
    assert "Skipped" in result or "denied" in result.lower()


@pytest.mark.asyncio
async def test_require_approval_mcp_tool_waits(monkeypatch):
    called = {"n": 0}

    class Tool(FakeTool):
        name = "files__search"

        async def ainvoke(self, args):
            called["n"] += 1
            return "ran"

    class Manager:
        def requires_approval(self, name):
            return name == "files__search"

    async def deny(emit, name, args):
        return False

    monkeypatch.setattr("backend.agent.cursor_mcp.get_mcp_manager", lambda: Manager())
    monkeypatch.setattr("backend.agent.cursor_mcp.request_approval", deny)
    result = await wrap_tool_call(
        Tool(),
        {},
        ask_mode=False,
        approval_emit=lambda msg: None,
        halt_event=asyncio.Event(),
        on_event=None,
    )
    assert called["n"] == 0
    assert "Skipped" in result


@pytest.mark.asyncio
async def test_write_command_sets_halt():
    halt = asyncio.Event()

    class Tool(FakeTool):
        name = "write_command"

        async def ainvoke(self, args):
            return {"ok": True, "_halt_for_user": True}

    result = await wrap_tool_call(
        Tool(),
        {"command": "ls"},
        ask_mode=False,
        approval_emit=None,
        halt_event=halt,
        on_event=None,
    )
    assert halt.is_set()
    assert "ok" in result
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_cursor_mcp.py -v`

Expected: FAIL with `ModuleNotFoundError`

- [ ] **Step 3: Implement MCP adapter**

Create `backend/agent/cursor_mcp.py`:

```python
"""In-process loopback MCP server for Cursor ACP sessions."""

from __future__ import annotations

import asyncio
import json
import logging
import socket
from collections.abc import Awaitable, Callable, Sequence
from typing import Any

import uvicorn
from mcp.server import MCPServer

from backend.agent.core.approval import request_approval
from backend.agent.mcp_manager import get_mcp_manager

logger = logging.getLogger("agent.cursor.mcp")

ToolEventCallback = Callable[[dict], Awaitable[None]]


def tool_summaries(tools: Sequence) -> list[dict]:
    rows = []
    for tool in tools:
        rows.append({
            "name": tool.name,
            "description": getattr(tool, "description", "") or tool.name,
        })
    return rows


def _tool_schema(tool) -> dict:
    from backend.agent.core.builder import _codex_tool_schema

    schema = _codex_tool_schema(tool)
    return schema.get("parameters") or {"type": "object", "properties": {}}


def _stringify(result: Any) -> str:
    if isinstance(result, str):
        text = result
    else:
        try:
            text = json.dumps(result, ensure_ascii=False, default=str)
        except Exception:
            text = str(result)
    if len(text) > 5000:
        return text[:5000] + "...(truncated)"
    return text


async def wrap_tool_call(
    tool,
    args: dict,
    *,
    ask_mode: bool,
    approval_emit,
    halt_event: asyncio.Event,
    on_event: ToolEventCallback | None,
) -> str:
    name = tool.name
    tool_args = args if isinstance(args, dict) else {}
    if on_event:
        await on_event({"type": "tool_start", "tool": name, "args": tool_args})
    approved = True
    needs_approval = ask_mode or get_mcp_manager().requires_approval(name)
    if needs_approval:
        if approval_emit is None:
            result = "This tool requires user approval, but no approval channel is available."
            if on_event:
                await on_event({"type": "tool_end", "tool": name, "result": result})
            return result
        approved = await request_approval(approval_emit, name, tool_args)
    if not approved:
        result = "Skipped: the user denied this tool call."
        if on_event:
            await on_event({"type": "tool_end", "tool": name, "result": result})
        return result
    try:
        raw = await tool.ainvoke(tool_args)
    except Exception as exc:
        logger.exception("Cursor MCP tool failed: %s", name)
        raw = f"Tool execution error: {exc}"
    halt = False
    if isinstance(raw, dict) and raw.get("_halt_for_user"):
        raw = dict(raw)
        raw.pop("_halt_for_user", None)
        halt = True
    if name == "write_command" or tool_args.get("halt_for_user"):
        halt = True
    text = _stringify(raw)
    if on_event:
        await on_event({"type": "tool_end", "tool": name, "result": text})
    if halt:
        halt_event.set()
    return text


def _make_handler(tool, *, ask_mode, approval_emit, halt_event, on_event):
    """Build an MCP tool function whose signature matches the LangChain schema."""
    import inspect

    schema = _tool_schema(tool)
    properties = schema.get("properties") or {}
    required = set(schema.get("required") or [])
    params = []
    for key in properties:
        default = inspect.Parameter.empty if key in required else None
        params.append(
            inspect.Parameter(
                key,
                inspect.Parameter.KEYWORD_ONLY,
                default=default,
                annotation=Any,
            )
        )

    async def handler(**kwargs):
        return await wrap_tool_call(
            tool,
            kwargs,
            ask_mode=ask_mode,
            approval_emit=approval_emit,
            halt_event=halt_event,
            on_event=on_event,
        )

    handler.__name__ = tool.name
    handler.__doc__ = getattr(tool, "description", "") or tool.name
    handler.__signature__ = inspect.Signature(params)
    handler.__annotations__ = {key: Any for key in properties}
    handler.__annotations__["return"] = str
    return handler


class CursorMcpHandle:
    def __init__(self, url: str, halt_event: asyncio.Event, closer: Callable[[], Awaitable[None]]):
        self.url = url
        self.halt_event = halt_event
        self._closer = closer

    async def close(self) -> None:
        await self._closer()


def _free_port() -> int:
    sock = socket.socket()
    sock.bind(("127.0.0.1", 0))
    port = int(sock.getsockname()[1])
    sock.close()
    return port


async def start_cursor_mcp(
    tools: Sequence,
    *,
    ask_mode: bool = False,
    approval_emit=None,
    on_event: ToolEventCallback | None = None,
) -> CursorMcpHandle:
    halt_event = asyncio.Event()
    mcp = MCPServer("winkterm")

    for tool in tools:
        mcp.add_tool(
            _make_handler(
                tool,
                ask_mode=ask_mode,
                approval_emit=approval_emit,
                halt_event=halt_event,
                on_event=on_event,
            ),
            name=tool.name,
            description=getattr(tool, "description", "") or tool.name,
        )

    port = _free_port()
    app = mcp.streamable_http_app()
    config = uvicorn.Config(app, host="127.0.0.1", port=port, log_level="warning")
    server = uvicorn.Server(config)
    task = asyncio.create_task(server.serve())

    async def _wait_ready() -> None:
        for _ in range(50):
            if server.started:
                return
            await asyncio.sleep(0.05)
        raise RuntimeError("WinkTerm MCP server failed to start")

    await _wait_ready()

    async def _close() -> None:
        server.should_exit = True
        try:
            await asyncio.wait_for(task, timeout=5)
        except Exception:
            task.cancel()

    return CursorMcpHandle(f"http://127.0.0.1:{port}/mcp", halt_event, _close)
```

工具名稱必須與 LangChain `tool.name` 完全相同。`_make_handler` 用 `__signature__` 把原始 JSON schema 欄位暴露給 MCP client。

MCP SDK 文件要求：使用 `streamable_http_app()` 時，lifespan 要進入 `mcp.session_manager.run()`。`streamable_http_app()` 回傳的 Starlette app 已含 lifespan；用 `uvicorn.Server` 跑這個 app 即可。若啟動後 `/mcp` 回 `Task group is not initialized`，改成：

```python
from contextlib import asynccontextmanager
from starlette.applications import Starlette
from starlette.routing import Mount

@asynccontextmanager
async def lifespan(app):
    async with mcp.session_manager.run():
        yield

app = Starlette(routes=[Mount("/", app=mcp.streamable_http_app())], lifespan=lifespan)
```

- [ ] **Step 4: Rewrite stream_cursor_turn**

Replace SDK path in `backend/agent/cursor_provider.py`. 刪除 `build_custom_tools`、`_assistant_text`、所有 `cursor_sdk` import。保留 `_history_prompt`、`_workspace_dir`。

```python
async def stream_cursor_turn(
    *,
    instructions: str,
    messages: Sequence,
    model: str,
    tools: Sequence,
    ask_mode: bool = False,
    approval_emit=None,
    stop_check: Callable[[], bool] | None = None,
) -> AsyncIterator[dict]:
    """Run one Cursor ACP turn and yield token / tool events."""
    from backend.agent.cursor_acp import CursorAcpClient, CursorAcpError
    from backend.agent.cursor_mcp import start_cursor_mcp

    binary = require_cursor_login()
    model_name = require_cursor_model(model)
    workspace = _workspace_dir()
    ensure_cursor_workspace_policy(workspace)
    ensure_cursor_workspace_user_mcp_disabled(workspace)
    queue: asyncio.Queue[dict | None] = asyncio.Queue()
    halt_event = asyncio.Event()

    async def on_event(event: dict) -> None:
        await queue.put(event)

    async def runner() -> None:
        client = CursorAcpClient()
        mcp_handle = None
        session_id = ""
        try:
            mcp_servers = []
            if tools:
                mcp_handle = await start_cursor_mcp(
                    tools,
                    ask_mode=ask_mode,
                    approval_emit=approval_emit,
                    on_event=on_event,
                )
                halt_event = mcp_handle.halt_event
                mcp_servers = [{
                    "type": "http",
                    "name": "winkterm",
                    "url": mcp_handle.url,
                    "headers": [],
                }]
            await client.start(binary, workspace)
            await client.initialize()
            await client.authenticate()
            session = await client.new_session(mcp_servers)
            session_id = str(session.get("sessionId") or "")
            model_options = []
            for item in session.get("configOptions") or []:
                if isinstance(item, dict) and item.get("id") == "model":
                    model_options = item.get("options") or []
            await client.set_mode(session_id, "ask" if ask_mode else "agent")
            await client.set_model(session_id, map_acp_model_value(model_name, model_options))
            prompt = (instructions or "").strip()
            history = _history_prompt(messages)
            if history:
                prompt = f"{prompt}\n\n{history}" if prompt else history
            prompt = prompt or "Continue."
            async for event in client.prompt(session_id, prompt):
                if stop_check and stop_check():
                    await client.cancel(session_id)
                    break
                if mcp_handle and mcp_handle.halt_event.is_set():
                    await client.cancel(session_id)
                    break
                await queue.put(event)
        except (CursorProviderError, CursorAcpError, Exception) as exc:
            logger.exception("Cursor turn failed")
            await queue.put({"type": "error", "message": str(exc)})
        finally:
            if session_id:
                try:
                    await client.cancel(session_id)
                except Exception:
                    pass
            await client.close()
            if mcp_handle:
                await mcp_handle.close()
            await queue.put(None)

    task = asyncio.create_task(runner())
    try:
        while True:
            event = await queue.get()
            if event is None:
                break
            yield event
    finally:
        if not task.done():
            task.cancel()
        try:
            await task
        except (asyncio.CancelledError, Exception):
            pass
```

`run_cursor_prompt` 維持呼叫 `stream_cursor_turn(..., tools=[])`。

注意：`halt_event` 在 runner 裡可能被 MCP handle 取代。stop / halt 檢查要讀 `mcp_handle.halt_event`。`write_command` 之後 provider 取消 ACP run，側邊欄停止繼續輸出。

- [ ] **Step 5: Add stream tests with fakes**

Append to `backend/tests/test_cursor_provider.py`:

```python
@pytest.mark.asyncio
async def test_stream_cursor_turn_uses_acp_without_api_key(monkeypatch):
    monkeypatch.setattr(UserConfig, "load", lambda: {
        "selected_model": "composer-2.5",
        "cursor_api_key": "crsr_saved_key_value",
    })
    monkeypatch.setattr("backend.agent.cursor_provider.require_cursor_login", lambda: "/tmp/agent")
    monkeypatch.setattr("backend.agent.cursor_provider._workspace_dir", lambda: "/tmp/ws")
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_policy", lambda workspace: workspace)
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_user_mcp_disabled", lambda workspace: workspace)

    class FakeClient:
        def __init__(self):
            self.closed = False
            self.cancelled = []

        async def start(self, binary, cwd):
            assert binary == "/tmp/agent"
            assert cwd == "/tmp/ws"

        async def initialize(self):
            return {}

        async def authenticate(self):
            return None

        async def new_session(self, mcp_servers):
            assert mcp_servers == []
            return {
                "sessionId": "s1",
                "configOptions": [{"id": "model", "options": [{"value": "composer-2.5[fast=true]"}]}],
            }

        async def set_mode(self, session_id, mode):
            assert mode == "agent"

        async def set_model(self, session_id, model_value):
            assert model_value == "composer-2.5[fast=true]"

        async def prompt(self, session_id, text):
            yield {"type": "token", "content": "OK"}

        async def cancel(self, session_id):
            self.cancelled.append(session_id)

        async def close(self):
            self.closed = True

    fake = FakeClient()
    monkeypatch.setattr("backend.agent.cursor_acp.CursorAcpClient", lambda: fake)

    from backend.agent.cursor_provider import stream_cursor_turn

    events = []
    async for event in stream_cursor_turn(
        instructions="Reply",
        messages=[],
        model="composer-2.5",
        tools=[],
    ):
        events.append(event)
    assert events == [{"type": "token", "content": "OK"}]
    assert fake.closed is True


@pytest.mark.asyncio
async def test_stream_cursor_turn_cancel_closes_acp(monkeypatch):
    monkeypatch.setattr("backend.agent.cursor_provider.require_cursor_login", lambda: "/tmp/agent")
    monkeypatch.setattr("backend.agent.cursor_provider.require_cursor_model", lambda model=None: "composer-2.5")
    monkeypatch.setattr("backend.agent.cursor_provider._workspace_dir", lambda: "/tmp/ws")
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_policy", lambda workspace: workspace)
    monkeypatch.setattr("backend.agent.cursor_provider.ensure_cursor_workspace_user_mcp_disabled", lambda workspace: workspace)

    class FakeClient:
        def __init__(self):
            self.closed = False
            self.cancelled = False

        async def start(self, binary, cwd):
            return None

        async def initialize(self):
            return {}

        async def authenticate(self):
            return None

        async def new_session(self, mcp_servers):
            return {
                "sessionId": "s1",
                "configOptions": [{"id": "model", "options": [{"value": "composer-2.5[fast=true]"}]}],
            }

        async def set_mode(self, session_id, mode):
            return None

        async def set_model(self, session_id, model_value):
            return None

        async def prompt(self, session_id, text):
            yield {"type": "token", "content": "partial"}
            yield {"type": "token", "content": "more"}

        async def cancel(self, session_id):
            self.cancelled = True

        async def close(self):
            self.closed = True

    fake = FakeClient()
    monkeypatch.setattr("backend.agent.cursor_acp.CursorAcpClient", lambda: fake)
    from backend.agent.cursor_provider import stream_cursor_turn

    events = []
    async for event in stream_cursor_turn(
        instructions="",
        messages=[],
        model="composer-2.5",
        tools=[],
        stop_check=lambda: True,
    ):
        events.append(event)
    assert fake.cancelled is True
    assert fake.closed is True
```

- [ ] **Step 6: Run tests**

Run:

```bash
backend/.venv/bin/python -m pytest \
  backend/tests/test_cursor_mcp.py \
  backend/tests/test_cursor_provider.py \
  backend/tests/test_cursor_acp.py -v
```

Expected: PASS

- [ ] **Step 7: Commit**

```text
feat: cursor - 改以 ACP 與本機 MCP 執行對話回合
```

---

### Task 6: Settings API login / logout

**Files:**
- Modify: `backend/agent/cursor_cli.py`
- Modify: `backend/api/routes.py`
- Modify: `backend/tests/test_cursor_settings.py`
- Modify: `backend/tests/test_cursor_cli.py`

**Interfaces:**
- Consumes: `cursor_status()`, `require_cursor_login()`, `run_cursor_prompt()`, `cursor_cli_logout()`, `extract_login_url()`, `redact_login_url()`
- Produces:
  - `start_cursor_login(binary: str) -> dict`
  - `cursor_login_snapshot() -> dict`
  - `cancel_cursor_login() -> None`
  - `POST /api/cursor/login` → `{auth_url, already_logged_in, state, login}`
  - `POST /api/cursor/logout` 與 `DELETE /api/cursor/api-key` 都走 CLI logout
  - `GET /api/cursor/status` 合併 `cursor_status()` 與 `cursor_login_snapshot()`
  - fetch / stream-test 不再 `merge_save({"cursor_api_key": incoming})`

- [ ] **Step 1: Write failing API tests**

Replace `backend/tests/test_cursor_settings.py` 中描述 Cursor 認證的測試。保留 `_memory_config`。可保留 masked `cursor_api_key` round-trip 測試，因為規格說這次不強制刪欄位。新增：

```python
from backend.agent.cursor_provider import CursorProviderError

@pytest.mark.asyncio
async def test_cursor_status_reports_cli_login(monkeypatch):
    monkeypatch.setattr(
        "backend.api.routes.cursor_status",
        lambda: {
            "installed": True,
            "logged_in": True,
            "cli_version": "2026.12.15",
            "message": "Logged in with Cursor CLI",
            "login": {"active": False, "auth_url": "", "state": "idle", "message": ""},
        },
    )
    monkeypatch.setattr(
        "backend.api.routes.cursor_login_snapshot",
        lambda: {"active": False, "auth_url": "", "state": "idle", "message": ""},
    )
    from backend.api.routes import get_cursor_status
    data = await get_cursor_status()
    assert data["logged_in"] is True
    assert "has_api_key" not in data


@pytest.mark.asyncio
async def test_fetch_cursor_models_does_not_save_api_key(monkeypatch):
    stored = _memory_config(monkeypatch, {"cursor_api_key": "old"})

    async def fake_discover():
        return {"models": [{"id": "composer-2.5", "name": "Composer 2.5", "provider": "cursor"}], "source": "cli"}

    monkeypatch.setattr("backend.api.routes.discover_cursor_models", fake_discover)
    await fetch_models(ModelsRequest(base_url="", api_key="", api_format="cursor", cursor_api_key="crsr_should_ignore"))
    assert stored.get("cursor_api_key") == "old"


@pytest.mark.asyncio
async def test_cursor_login_does_not_start_second_process(monkeypatch):
    starts = {"n": 0}

    monkeypatch.setattr("backend.api.routes.find_cursor_cli", lambda: "/tmp/agent")
    monkeypatch.setattr(
        "backend.api.routes.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    snapshot = {"active": False, "auth_url": "", "state": "idle", "message": ""}

    def fake_snapshot():
        return dict(snapshot)

    def fake_start_once(binary):
        starts["n"] += 1
        snapshot.update({
            "active": True,
            "auth_url": "https://cursor.com/loginDeepControl?challenge=abc",
            "state": "pending",
        })
        return {"auth_url": snapshot["auth_url"], "already_logged_in": False, "state": "pending"}

    monkeypatch.setattr("backend.api.routes.start_cursor_login", fake_start_once)
    monkeypatch.setattr("backend.api.routes.cursor_login_snapshot", fake_snapshot)
    from backend.api.routes import post_cursor_login
    first = await post_cursor_login()
    second = await post_cursor_login()
    assert first["auth_url"].startswith("https://cursor.com/loginDeepControl")
    assert second["auth_url"] == first["auth_url"]
    assert starts["n"] == 1


@pytest.mark.asyncio
async def test_stream_test_cursor_error_without_login(monkeypatch):
    monkeypatch.setattr(
        UserConfig,
        "load",
        staticmethod(lambda: {"api_format": "cursor", "selected_model": "composer-2.5"}),
    )

    async def boom(prompt, model=None):
        raise CursorProviderError("Cursor CLI is not logged in. Log in from AI connection settings.")

    monkeypatch.setattr("backend.api.routes.run_cursor_prompt", boom)
    result = await stream_test(StreamTestRequest(base_url="", api_key="", api_format="cursor", model="composer-2.5"))
    chunks = []
    async for chunk in result.body_iterator:
        chunks.append(chunk if isinstance(chunk, bytes) else str(chunk).encode())
    assert b"not logged in" in b"".join(chunks)


@pytest.mark.asyncio
async def test_cursor_logout_clears_cli_login(monkeypatch):
    logged_in = {"value": True}

    def fake_status():
        return {
            "installed": True,
            "logged_in": logged_in["value"],
            "cli_version": "2026.12.15",
            "message": "Logged in with Cursor CLI" if logged_in["value"] else "Cursor CLI is not logged in",
            "login": {"active": False, "auth_url": "", "state": "idle", "message": ""},
        }

    def fake_logout(binary):
        logged_in["value"] = False

    monkeypatch.setattr("backend.api.routes.cursor_status", fake_status)
    monkeypatch.setattr("backend.api.routes.find_cursor_cli", lambda: "/tmp/agent")
    monkeypatch.setattr("backend.api.routes.cursor_cli_logout", fake_logout)
    monkeypatch.setattr("backend.api.routes.cancel_cursor_login", lambda: None)
    monkeypatch.setattr(
        "backend.api.routes.cursor_login_snapshot",
        lambda: {"active": False, "auth_url": "", "state": "idle", "message": ""},
    )
    from backend.api.routes import post_cursor_logout
    data = await post_cursor_logout()
    assert data["logged_in"] is False
```

`test_stream_test_rejects_cursor_without_model` 留下。不要對真實 CLI 呼叫 logout。

- [ ] **Step 2: Run tests to verify they fail**

Run:

```bash
backend/.venv/bin/python -m pytest \
  backend/tests/test_cursor_settings.py::test_cursor_status_reports_cli_login \
  backend/tests/test_cursor_settings.py::test_fetch_cursor_models_does_not_save_api_key \
  backend/tests/test_cursor_settings.py::test_cursor_login_does_not_start_second_process -v
```

Expected: FAIL

- [ ] **Step 3: Implement login job in cursor_cli.py**

```python
import logging
import threading
import time

logger = logging.getLogger("agent.cursor")
LOGIN_TIMEOUT = 180
_login_lock = threading.Lock()
_login_proc: subprocess.Popen | None = None
_login_started_at = 0.0
_login_state = {"active": False, "auth_url": "", "state": "idle", "message": ""}


def cursor_login_snapshot() -> dict:
    with _login_lock:
        return dict(_login_state)


def _stop_login_locked(state: str, message: str = "") -> None:
    global _login_proc
    proc = _login_proc
    _login_proc = None
    if proc and proc.poll() is None:
        proc.kill()
    _login_state.update({"active": False, "state": state, "message": message})
    if state != "pending":
        _login_state["auth_url"] = _login_state.get("auth_url") or ""


def cancel_cursor_login() -> None:
    with _login_lock:
        if _login_state["active"]:
            _stop_login_locked("cancelled", "Cursor CLI login cancelled")


def _read_login_url(proc: subprocess.Popen, timeout: float) -> str:
    deadline = time.time() + timeout
    collected = ""
    assert proc.stdout is not None
    while time.time() < deadline:
        line = proc.stdout.readline()
        if not line:
            if proc.poll() is not None:
                break
            time.sleep(0.05)
            continue
        collected += line
        url = extract_login_url(collected)
        if url:
            return url
    return extract_login_url(collected)


def _watch_login(binary: str) -> None:
    global _login_started_at
    while True:
        time.sleep(1)
        with _login_lock:
            if not _login_state["active"]:
                return
            started = _login_started_at
        if cursor_cli_status(binary).get("logged_in"):
            with _login_lock:
                _stop_login_locked("done", "Logged in with Cursor CLI")
            return
        if time.time() - started >= LOGIN_TIMEOUT:
            with _login_lock:
                _stop_login_locked("error", "Cursor CLI login timed out")
            return
        proc = _login_proc
        if proc is not None and proc.poll() is not None:
            with _login_lock:
                if _login_state["active"]:
                    _stop_login_locked("error", "Cursor CLI login failed")
            return


def start_cursor_login(binary: str) -> dict:
    status = cursor_cli_status(binary)
    if status.get("logged_in"):
        return {"auth_url": "", "already_logged_in": True, "state": "done"}
    with _login_lock:
        if _login_state["active"]:
            return {
                "auth_url": _login_state["auth_url"],
                "already_logged_in": False,
                "state": _login_state["state"],
            }
        env = os.environ.copy()
        env["NO_OPEN_BROWSER"] = "1"
        proc = subprocess.Popen(
            [binary, "login"],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            env=env,
        )
        global _login_proc, _login_started_at
        _login_proc = proc
        _login_started_at = time.time()
        _login_state.update({"active": True, "auth_url": "", "state": "pending", "message": ""})
    url = _read_login_url(proc, timeout=20)
    with _login_lock:
        if url:
            _login_state["auth_url"] = url
            logger.info("Cursor login URL issued: %s", redact_login_url(url))
        elif proc.poll() is not None:
            _stop_login_locked("error", "Cursor CLI login failed")
        if _login_state["active"]:
            threading.Thread(target=_watch_login, args=(binary,), daemon=True).start()
        return {
            "auth_url": _login_state["auth_url"],
            "already_logged_in": False,
            "state": _login_state["state"],
        }
```

`_watch_login` 成功、失敗或逾時都要結束 login 行程。不要把完整 URL 寫進 log。

- [ ] **Step 4: Update routes**

In `backend/api/routes.py`:

```python
from backend.agent.cursor_cli import (
    cancel_cursor_login,
    cursor_cli_logout,
    cursor_cli_status,
    cursor_login_snapshot,
    find_cursor_cli,
    start_cursor_login,
)
from backend.agent.cursor_provider import (
    CursorProviderError,
    cursor_status,
    discover_cursor_models,
    run_cursor_prompt,
)
```

刪除 `clear_cursor_api_key` import。

```python
@router.get("/cursor/status")
async def get_cursor_status() -> dict:
    """Return Cursor CLI install and login state."""
    data = cursor_status()
    data["login"] = cursor_login_snapshot()
    if data["login"].get("state") == "done":
        data = cursor_status()
        data["login"] = cursor_login_snapshot()
    return data


@router.post("/cursor/login")
async def post_cursor_login() -> dict:
    binary = find_cursor_cli()
    if not binary:
        raise HTTPException(status_code=400, detail="Cursor CLI is missing. Install agent / cursor-agent first.")
    snapshot = cursor_login_snapshot()
    if snapshot.get("active"):
        return {
            "auth_url": snapshot.get("auth_url") or "",
            "already_logged_in": False,
            "state": snapshot.get("state") or "pending",
            "login": snapshot,
        }
    try:
        result = start_cursor_login(binary)
    except Exception as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    result["login"] = cursor_login_snapshot()
    return result


@router.post("/cursor/logout")
@router.delete("/cursor/api-key")
async def post_cursor_logout() -> dict:
    """Log out the local Cursor CLI. This clears machine login, not a WinkTerm API key."""
    cancel_cursor_login()
    binary = find_cursor_cli()
    if binary:
        try:
            cursor_cli_logout(binary)
        except Exception as exc:
            raise HTTPException(status_code=400, detail=str(exc)) from exc
    data = cursor_status()
    data["login"] = cursor_login_snapshot()
    return data
```

`fetch_models` Cursor 分支改成：

```python
if req.api_format == "cursor":
    return await discover_cursor_models()
```

`stream_test` Cursor 分支刪除 `merge_save cursor_api_key`，只呼叫 `run_cursor_prompt`。未選模型仍 HTTP 400。

`SettingsModel.cursor_api_key` 可留著，避免舊前端存檔炸掉；Cursor 對話路徑不讀它。

- [ ] **Step 5: Run tests**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_cursor_settings.py backend/tests/test_cursor_provider.py backend/tests/test_cursor_cli.py -v`

Expected: PASS

- [ ] **Step 6: Commit**

```text
feat: cursor - 新增 CLI 登入與登出 API
```

---

### Task 7: SettingsPanel 改為登入 UX

**Files:**
- Modify: `frontend/src/components/SettingsPanel/index.tsx`
- Modify: `frontend/src/lib/i18n.tsx`
- Modify: `frontend/src/lib/zh-TW.json`
- Modify: `frontend/scripts/test-codex-models.cjs`

**Interfaces:**
- Consumes: `/api/cursor/status`、`/api/cursor/login`、`/api/cursor/logout`
- Produces: Cursor 卡片顯示登入狀態、登入、登出、檢查狀態。頁面上不再有 API Key 輸入框。

- [ ] **Step 1: Update types and readiness rules**

```typescript
interface CursorStatus {
  installed: boolean;
  cli_path: string;
  cli_version: string;
  logged_in: boolean;
  message: string;
  login?: { active: boolean; auth_url: string; state: string; message: string };
}
```

新增 state：`cursorLoggingIn`、`cursorLoggingOut`、`cursorAuthUrl`、`cursorLoginError`。

Cursor readiness：

```typescript
if (isCursorMode) {
  if (!cursorStatus?.logged_in) return "needs-auth";
  if (!testModel) return "needs-auth";
  if (streamResultMatchesConfig && streamSuccess) return "ready";
  return "needs-auth";
}
```

`canTestConnection`：

```typescript
const canTestConnection = isCodexMode
  || (isCursorMode ? Boolean(cursorStatus?.logged_in) : Boolean(settings.base_url && settings.api_key));
```

Fingerprint 改用 `cursorStatus?.logged_in`，不要再用 `has_api_key` 或 `settings.cursor_api_key`。

`aiStatusMessage`：未登入顯示 `settings.cursorNotLoggedIn`；已登入但沒模型顯示 `settings.aiSetupNeedModelHint`。

Fetch models 前若 Cursor 未登入，設 `fetchError` 為 `settings.cursorNotLoggedIn` 並 return。

- [ ] **Step 2: Replace the API Key block and handlers**

刪除 `handleClearCursorApiKey`。新增：

```typescript
const handleCursorLogin = async () => {
  setCursorLoggingIn(true);
  setCursorLoginError("");
  try {
    const res = await axios.post("/api/cursor/login");
    if (res.data?.already_logged_in) {
      setCursorAuthUrl("");
      await refreshCursorStatus();
      return;
    }
    const authUrl = (res.data?.auth_url as string) || (res.data?.login?.auth_url as string) || "";
    if (!authUrl) {
      setCursorLoginError(t("settings.cursorLoginFailed"));
      return;
    }
    setCursorAuthUrl(authUrl);
    await refreshCursorStatus();
  } catch (e: unknown) {
    const detail = (e as { response?: { data?: { detail?: string } } })?.response?.data?.detail;
    setCursorLoginError(typeof detail === "string" ? detail : t("settings.cursorLoginFailed"));
    setCursorAuthUrl("");
  } finally {
    setCursorLoggingIn(false);
  }
};

const handleCursorLogout = async () => {
  if (!window.confirm(t("settings.cursorLogoutConfirm"))) return;
  setCursorLoggingOut(true);
  try {
    const res = await axios.post("/api/cursor/logout");
    setCursorStatus(res.data as CursorStatus);
    setCursorAuthUrl("");
  } catch (e) {
    toast.error(t("settings.cursorLogoutFailed"));
  } finally {
    setCursorLoggingOut(false);
  }
};
```

Login 進行中每 1500ms 輪詢 `/api/cursor/status`，成功後清掉 `cursorAuthUrl`。授權網址用既有 `openAuthUrlInBrowser` / `handleCopyAuthUrl`。

Cursor 卡片改成：

- CLI 已安裝 / 未安裝
- 已登入 / 未登入
- 檢查狀態
- 未登入時顯示登入按鈕
- 有 `cursorAuthUrl` 時顯示連結、複製、開啟
- 已登入時顯示登出
- help 寫明登出會清除本機 Cursor CLI login

刪除 password input、`settings.cursorApiKey` 區塊。`settings.cursor_api_key` 可留在 settings state，但 UI 不再讀寫它。

- [ ] **Step 3: Update i18n**

Replace / add in `frontend/src/lib/i18n.tsx`:

```typescript
"settings.cursorLoggedIn": { zh: "已使用本机 Cursor CLI 登录", en: "Logged in with the local Cursor CLI", fr: "Connecté avec le CLI Cursor local" },
"settings.cursorNotLoggedIn": { zh: "尚未登录 Cursor CLI", en: "Cursor CLI is not logged in", fr: "Le CLI Cursor n'est pas connecté" },
"settings.cursorLoginButton": { zh: "登录 Cursor", en: "Log in to Cursor", fr: "Connexion a Cursor" },
"settings.cursorLoggingIn": { zh: "正在登录 Cursor…", en: "Logging in to Cursor…", fr: "Connexion a Cursor…" },
"settings.cursorLoginFailed": { zh: "无法开始 Cursor 登录", en: "Could not start Cursor login", fr: "Impossible de demarrer la connexion Cursor" },
"settings.cursorLogoutButton": { zh: "登出 Cursor CLI", en: "Log out of Cursor CLI", fr: "Deconnexion du CLI Cursor" },
"settings.cursorLoggingOut": { zh: "正在登出…", en: "Logging out…", fr: "Deconnexion…" },
"settings.cursorLogoutFailed": { zh: "Cursor CLI 登出失败", en: "Failed to log out of Cursor CLI", fr: "Echec de la deconnexion du CLI Cursor" },
"settings.cursorLogoutConfirm": { zh: "确定登出本机 Cursor CLI？这会清除这台机器上的 Cursor 登录。", en: "Log out of the local Cursor CLI? This clears the Cursor login on this machine.", fr: "Se deconnecter du CLI Cursor local ? Cela efface la connexion Cursor sur cette machine." },
"settings.cursorCliMissing": { zh: "未检测到 Cursor CLI。请先安装 agent / cursor-agent。", en: "Cursor CLI was not found. Install agent / cursor-agent first.", fr: "CLI Cursor introuvable. Installez d'abord agent / cursor-agent." },
"settings.cursorHelp": { zh: "对话走本机 agent acp，并沿用 agent login。工具仍使用 WinkTerm 的 PTY 与侧边栏审批。", en: "Chat uses local agent acp and reuses agent login. Tools still run through WinkTerm PTY and sidebar approval.", fr: "Le chat utilise agent acp local et reutilise agent login. Les outils passent toujours par le PTY WinkTerm." },
"settings.cursorCatalogUnavailable": { zh: "无法读取 Cursor 模型目录。请安装 CLI 并登录后重试。", en: "Cursor catalog unavailable. Install the CLI, log in, then retry.", fr: "Catalogue Cursor indisponible. Installez le CLI, connectez-vous, puis reessayez." },
"settings.cursorAuthUrlHelp": { zh: "在浏览器完成授权后，回到这里等待状态变成已登录。", en: "Finish authorization in the browser, then wait here until the status becomes logged in.", fr: "Terminez l'autorisation dans le navigateur, puis attendez que l'etat passe a connecte." },
```

`frontend/src/lib/zh-TW.json` 對應繁中：

```json
"settings.cursorLoggedIn": "已使用本機 Cursor CLI 登入",
"settings.cursorNotLoggedIn": "尚未登入 Cursor CLI",
"settings.cursorLoginButton": "登入 Cursor",
"settings.cursorLoggingIn": "正在登入 Cursor…",
"settings.cursorLoginFailed": "無法開始 Cursor 登入",
"settings.cursorLogoutButton": "登出 Cursor CLI",
"settings.cursorLoggingOut": "正在登出…",
"settings.cursorLogoutFailed": "Cursor CLI 登出失敗",
"settings.cursorLogoutConfirm": "確定登出本機 Cursor CLI？這會清除這台機器上的 Cursor 登入。",
"settings.cursorCliMissing": "未偵測到 Cursor CLI。請先安裝 agent / cursor-agent。",
"settings.cursorHelp": "對話走本機 agent acp，並沿用 agent login。工具仍使用 WinkTerm 的 PTY 與側邊欄核准。",
"settings.cursorCatalogUnavailable": "無法讀取 Cursor 模型目錄。請安裝 CLI 並登入後重試。",
"settings.cursorAuthUrlHelp": "在瀏覽器完成授權後，回到這裡等待狀態變成已登入。"
```

舊的 `settings.cursorApiKey*`、`settings.cursorHasApiKey`、`settings.cursorClear*` 可留在字典，但 UI 不再引用。`settings.cursorCatalogSdk` 不再顯示；Cursor catalog source 只顯示 CLI。

`frontend/scripts/test-codex-models.cjs` 維持：

```javascript
assert.equal(canDiscoverModels('cursor','',''),true);
```

可刪掉對 `crsr_key` 的依賴，因為 Cursor 已不再用 API Key 決定能不能抓模型。

- [ ] **Step 4: Lint and unit test**

Run:

```bash
cd frontend && npm run lint && npm test
```

Expected: 無新增 lint error；`test-codex-models.cjs` PASS。

- [ ] **Step 5: Commit**

```text
feat: settings - Cursor 改為 CLI 登入與登出
```

---

### Task 8: 回歸測試與手動驗證

**Files:**
- Test: backend cursor tests
- Verify: browser at `http://localhost:3000`

**Interfaces:**
- Consumes: Tasks 1-7
- Produces: Cursor login 路徑可用，且 Codex 設定不受影響

- [ ] **Step 1: Run backend tests**

Run:

```bash
backend/.venv/bin/python -m pytest \
  backend/tests/test_cursor_cli.py \
  backend/tests/test_cursor_acp.py \
  backend/tests/test_cursor_mcp.py \
  backend/tests/test_cursor_provider.py \
  backend/tests/test_cursor_settings.py -v
```

Expected: PASS

- [ ] **Step 2: Confirm leftover key is ignored**

不要把 `~/.winkterm/config.json` 的內容印出來。只檢查：即使該檔仍有 `cursor_api_key`，`GET /api/cursor/status` 的 `logged_in` 仍跟 `agent status` 一致，且回應沒有 `has_api_key`。

- [ ] **Step 3: Browser verification**

只使用 Cursor 內建瀏覽器。

1. 打開 `http://localhost:3000`
2. Settings → AI connection
3. 選 Cursor
4. 確認沒有 API Key 欄位
5. 確認登入狀態與 `agent status` 一致
6. 抓模型、選模型、測連線
7. 儲存後切回 Codex，確認 Codex 登入仍在
8. Chat：送一句短問題
9. Craft：確認建議指令寫入輸入列，且不會自動執行
10. Ask：工具執行前出現核准

這次驗證不要按登出，因為登出會清掉這台機器的 Cursor CLI login。

- [ ] **Step 4: Commit**

若驗證後有修正，先展示 commit message 再等確認。若沒有變更，不要建立空 commit。

---

## Self-review notes

- Spec 的 auth / ACP / MCP / 無 API Key / 登入登出 / 忽略舊 key / 無 SDK catalog fallback，分別由 Task 2-7 覆蓋。
- Task 1 是內建工具閘門。本機 2026.12.15 已用工作區 deny 規則驗證通過；實作時仍要重跑。
- 後續 task 用到的名稱：`cursor_cli_status`、`require_cursor_login`、`CursorAcpClient`、`start_cursor_mcp`、`ensure_cursor_workspace_policy`、`ensure_cursor_workspace_user_mcp_disabled`、`map_acp_model_value`、`start_cursor_login`、`cursor_login_snapshot`，都在更早的 task 定義。
- Commit message 使用 `type: scope - description`，且仍等待使用者確認。
