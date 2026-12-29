# Remove Terminal `#` Chat Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 移除終端 `# message` 觸發 AI 對話的功能，讓終端輸入原樣進入 PTY，並保留側邊欄 Chat / Craft / Ask。

**Architecture:** 只從 `backend/terminal/ws_handler.py` 拿掉 `#` 攔截、畫面 fallback、`agent_invoke`。`terminal` agent、legacy tools、側邊欄與 Craft 寫入輸入行維持不變。現行產品文件改成不再把 `#` 寫成對話入口。

**Tech Stack:** Python 3、FastAPI WebSocket、既有 pytest。

## Global Constraints

- 範圍：只關掉終端 `#` 攔截。
- 入口：AI 對話只走側邊欄。終端裡的 `# ...` 原樣交給 shell。bash / zsh / PowerShell 通常會把它當成註解；其他 REPL 依該程式自己的語法處理。
- 保留：側邊欄 Chat / Craft / Ask、Craft 寫入終端輸入行、MCP、skills、外部 Agent HTTP API。
- 不做：設定開關、拆掉 `terminal` agent registry / prompt / legacy tools。
- 做法：從 `ws_handler` 拿掉攔截路徑，並清掉對應死碼。
- Code comments and docstrings in English.
- Spec: `docs/superpowers/specs/2026-12-29-remove-hash-chat-design.md`.
- Do not commit unless the user explicitly asks.
- Historical specs and plans stay unchanged, including `docs/superpowers/specs/2026-12-29-agent-skills-design.md` and `docs/superpowers/specs/2026-12-29-skill-mention-picker-design.md`.

---

## File map

| File | Responsibility |
|------|----------------|
| `backend/tests/test_terminal_hash_commands.py` | 改成驗證 handler 不再暴露 `#` 攔截入口 |
| `backend/terminal/ws_handler.py` | 刪除 `#` 解析、`hookinput`、`agent_invoke` |
| `backend/agent/tools/terminal_legacy.py` | 更新 module docstring，不再描述 `#` 觸發 |
| `README.md` | 英文產品說明拿掉 In-Terminal Chat |
| `README.zh-CN.md` | 中文產品說明拿掉終端內 `#` 對話 |
| `SHOWHN.md` | Show HN 文案拿掉 in-terminal `#` chat |
| `docs/architecture.md` | 架構圖與 `ws_handler` 職責拿掉 `#` 偵測 |
| `CLAUDE.md` | Agent 指引改成側邊欄入口 |
| `AGENTS.md` | Agent 指引改成側邊欄入口 |

---

### Task 1: Replace hash-intercept tests

**Files:**
- Modify: `backend/tests/test_terminal_hash_commands.py`
- Test: `backend/tests/test_terminal_hash_commands.py`

**Interfaces:**
- Consumes: `backend.terminal.ws_handler.TerminalWSHandler`
- Produces: failing tests that later tasks must satisfy: `TerminalWSHandler` has no `hookinput` and no `agent_invoke`

- [ ] **Step 1: Replace the test file with the new failing tests**

Overwrite `backend/tests/test_terminal_hash_commands.py` with:

```python
from __future__ import annotations

from backend.terminal.ws_handler import TerminalWSHandler


def test_terminal_handler_has_no_hash_chat_entry_points() -> None:
    assert not hasattr(TerminalWSHandler, "hookinput")
    assert not hasattr(TerminalWSHandler, "agent_invoke")
    assert not hasattr(TerminalWSHandler, "_parse_last_command_from_screen")
```

- [ ] **Step 2: Run the test to verify it fails**

Run from the repository root, using the same interpreter that already has backend test deps:

```bash
python -m pytest backend/tests/test_terminal_hash_commands.py -q
```

Expected: FAIL because `TerminalWSHandler` still defines `hookinput`, `agent_invoke`, and `_parse_last_command_from_screen`.

- [ ] **Step 3: Do not implement yet**

Leave `backend/terminal/ws_handler.py` unchanged in this task.

- [ ] **Step 4: Commit only if the user asked**

If the user explicitly asked to commit, stage only this test file and wait for confirmation of the message. Otherwise skip the commit.

---

### Task 2: Remove `#` interception from the terminal WebSocket handler

**Files:**
- Modify: `backend/terminal/ws_handler.py`
- Test: `backend/tests/test_terminal_hash_commands.py`

**Interfaces:**
- Consumes: Task 1 tests
- Produces: `TerminalWSHandler.handle()` writes keyboard input to the PTY and never calls an in-terminal agent

- [ ] **Step 1: Replace unused agent imports**

In `backend/terminal/ws_handler.py`, replace the import block:

```python
from backend.terminal.pty_manager import PtyManager
from backend.terminal.session_manager import get_session_manager, TerminalSession
from backend.agent.graph import get_graph
from backend.agent.tools import set_has_ai_output
from backend.agent.state import AgentState
from backend.config import settings
from langchain_core.messages import AIMessage, HumanMessage
```

with:

```python
from backend.terminal.pty_manager import PtyManager
from backend.terminal.session_manager import get_session_manager, TerminalSession
```

- [ ] **Step 2: Delete hash-parsing helpers**

Delete `_ANSI_ESCAPE`, `_clean_terminal_line`, `_line_to_hash_command`, and `_extract_hash_command_from_screen` in full. Keep `_truncate`, `_sanitize_pty_output`, `_SCREEN_CONTENT_PATTERN`, and `_ACTIVATE_PATTERN`.

- [ ] **Step 3: Delete intercept state and methods**

In `TerminalWSHandler.__init__`, delete:

```python
        self._last_hash_command: str | None = None
        self._typed_input = ""
```

Delete these methods in full:

- `hookinput`
- `_parse_last_command_from_screen`
- `agent_invoke`

- [ ] **Step 4: Stop calling `hookinput` after PTY writes**

In `handle()`, replace:

```python
                    self.pty.write(data.encode("utf-8"))
                await self.hookinput(data) # custom operation
```

with:

```python
                    self.pty.write(data.encode("utf-8"))
```

Keep the existing early `continue` paths for pending spawn and xterm query input. Those paths currently skip `hookinput` because `hookinput` is after the `if/else`; after this change they still skip the PTY write, which is the existing behavior.

- [ ] **Step 5: Run the new tests and confirm they pass**

```bash
python -m pytest backend/tests/test_terminal_hash_commands.py -q
```

Expected: PASS.

- [ ] **Step 6: Confirm leftover intercept symbols are gone**

```bash
python - <<'PY'
from pathlib import Path
text = Path("backend/terminal/ws_handler.py").read_text()
for needle in (
    "hookinput",
    "agent_invoke",
    "_line_to_hash_command",
    "_extract_hash_command_from_screen",
    "_last_hash_command",
    "_typed_input",
    "get_graph",
    "set_has_ai_output",
    "# winkterm:",
):
    assert needle not in text, needle
print("ws_handler intercept symbols removed")
PY
```

Expected: `ws_handler intercept symbols removed`

- [ ] **Step 7: Run related backend tests**

```bash
python -m pytest backend/tests/test_terminal_hash_commands.py backend/tests/test_terminal_session_ready.py backend/tests/test_mcp_agent_tools.py backend/tests/test_read_skill_tool.py -q
```

Expected: PASS. `get_graph()` remains available for the MCP cache test.

- [ ] **Step 8: Commit only if the user asked**

If the user explicitly asked to commit, stage the handler and test file and wait for confirmation of the message. Otherwise skip the commit.

---

### Task 3: Update leftover `#` trigger wording in legacy tools

**Files:**
- Modify: `backend/agent/tools/terminal_legacy.py:1-17`

**Interfaces:**
- Consumes: none
- Produces: `get_terminal_context_raw`, `write_command`, `get_terminal_context`, `set_has_ai_output` stay exported; only comments change

- [ ] **Step 1: Replace the module docstring and flag comment**

Replace the top of `backend/agent/tools/terminal_legacy.py` through the `_has_ai_output` comment with:

```python
"""Lightweight terminal tools for the unused in-terminal agent.

These tools operate only on the currently active terminal. The terminal
WebSocket handler no longer starts this agent from `# ...` input.

`get_terminal_context_raw` is still used by the sidebar chat WebSocket
and HTTP routes. Cross-terminal orchestration uses the full toolset of
craft agent + tools/terminal.py.
"""

from __future__ import annotations

from langchain_core.tools import tool

from backend.terminal.session_manager import get_session_manager

# Flag for whether the AI has produced output. Kept because write_command
# still reads it; the terminal WebSocket handler no longer sets it.
_has_ai_output: bool = False
```

Leave the rest of the file unchanged.

- [ ] **Step 2: Confirm sidebar still imports the raw context helper**

```bash
python - <<'PY'
from backend.agent.tools.terminal_legacy import get_terminal_context_raw
from backend.api.ws_chat import get_terminal_context_raw as chat_helper
assert get_terminal_context_raw is chat_helper or callable(chat_helper)
print("sidebar context helper still importable")
PY
```

Expected: `sidebar context helper still importable`

If importing `backend.api.ws_chat` is heavy, this command is enough:

```bash
python -c "from backend.agent.tools.terminal_legacy import get_terminal_context_raw; print(callable(get_terminal_context_raw))"
```

Expected: `True`

- [ ] **Step 3: Commit only if the user asked**

If the user explicitly asked to commit, stage this file and wait for confirmation of the message. Otherwise skip the commit.

---

### Task 4: Update current product and agent docs

**Files:**
- Modify: `README.md`
- Modify: `README.zh-CN.md`
- Modify: `SHOWHN.md`
- Modify: `docs/architecture.md`
- Modify: `CLAUDE.md`
- Modify: `AGENTS.md`

**Interfaces:**
- Consumes: none
- Produces: current docs no longer describe `#` as a chat trigger

Do not edit historical files under `docs/superpowers/specs/` or `docs/superpowers/plans/` except this plan and the matching design spec if a factual correction is required.

- [ ] **Step 1: Update `README.md` demo, features, Codex table, and architecture**

Replace the demo caption and sample:

```markdown
*GIF — real SSH session: a mistaken command (`ipconfig`), then `# what's wrong`; the AI answers in the same PTY and can pre-fill the fix.*
```

with:

```markdown
*GIF — real SSH session in the shared PTY. Ask in the sidebar; Craft can pre-fill the fix on the input line.*
```

Replace:

```text
$ ipconfig
Command 'ipconfig' not found, did you mean: ...
$ # what's wrong
[WinkTerm] `ipconfig` is a Windows command — on Linux use `ip addr` (or `ifconfig`).
$ ip addr█   ← AI wrote this. Press Enter to run. Backspace to edit. Ctrl+C to cancel.
```

with:

```text
$ ipconfig
Command 'ipconfig' not found, did you mean: ...
$ ip addr█   ← AI wrote this. Press Enter to run. Backspace to edit. Ctrl+C to cancel.
```

Delete this feature bullet:

```markdown
- **In-Terminal Chat** — Type `#` followed by your question, right where your shell prompt is. No need to alt-tab.
```

Replace the Codex row:

```markdown
| **Native WebSocket transport** | Sidebar chat and the in-terminal `#` agent stream over Codex Responses — full tool calls (`list_terminals`, `ssh_run`, …), multi-turn history, no fallback to shelling out to the CLI. |
```

with:

```markdown
| **Native WebSocket transport** | Sidebar Chat / Craft / Ask stream over Codex Responses — full tool calls (`list_terminals`, `ssh_run`, …), multi-turn history, no fallback to shelling out to the CLI. |
```

Replace the architecture diagram with:

```text
User Keyboard Input
    │
    ▼
Frontend Terminal (xterm.js)
    │  WebSocket
    ▼
ws_handler.py
    │
    └── keyboard input ──► pty_manager.write() ──► shell process
```

Replace:

```markdown
**Key insight**: AI messages are written directly into the PTY output stream, so they appear seamlessly in your terminal. No separate UI chrome, no context switching.
```

with:

```markdown
**Key insight**: Craft can write a suggested command into the same PTY input line. You stay in control — press Enter to execute, edit freely, or cancel.
```

- [ ] **Step 2: Update `README.zh-CN.md` the same way**

Replace:

```markdown
*GIF — 真实 SSH：先敲错命令（`ipconfig`），再 `# what's wrong`，AI 在同一 PTY 里回复并可预填修复命令。*
```

with:

```markdown
*GIF — 真实 SSH 共用 PTY。在侧边栏提问；Craft 可以把修复命令预填到输入行。*
```

Replace:

```text
$ ipconfig
Command 'ipconfig' not found, did you mean: ...
$ # what's wrong
[WinkTerm] `ipconfig` 是 Windows 命令 —— Linux 上请用 `ip addr`（或 `ifconfig`）。
$ ip addr█   ← AI 写入的。按回车执行。退格修改。Ctrl+C 取消。
```

with:

```text
$ ipconfig
Command 'ipconfig' not found, did you mean: ...
$ ip addr█   ← AI 写入的。按回车执行。退格修改。Ctrl+C 取消。
```

Delete:

```markdown
- **终端内对话** — 在 shell 提示符处直接输入 `#` 加你的问题，无需切换窗口。
```

Replace:

```markdown
| **原生 WebSocket 传输** | 侧边栏对话与终端内 `#` Agent 走 Codex Responses 协议流式通信；完整 tool calls（`list_terminals`、`ssh_run` 等）、多轮上下文，不回落到 CLI 子进程。 |
```

with:

```markdown
| **原生 WebSocket 传输** | 侧边栏 Chat / Craft / Ask 走 Codex Responses 协议流式通信；完整 tool calls（`list_terminals`、`ssh_run` 等）、多轮上下文，不回落到 CLI 子进程。 |
```

Replace the architecture diagram with:

```text
用户键盘输入
    │
    ▼
前端终端 (xterm.js)
    │  WebSocket
    ▼
ws_handler.py
    │
    └── 键盘输入 ──► pty_manager.write() ──► shell 进程
```

Replace:

```markdown
**关键洞察**：AI 消息直接写入 PTY 输出流，因此会无缝显示在你的终端中。无需独立的 UI 界面，无需上下文切换。
```

with:

```markdown
**关键洞察**：Craft 可以把建议命令写入同一个 PTY 输入行。你始终掌控 — 按回车执行、自由编辑、或取消。
```

- [ ] **Step 3: Update `SHOWHN.md`**

Replace:

```markdown
- In-terminal chat — type `#` followed by your question at your prompt
```

with:

```markdown
- Sidebar Chat / Craft / Ask — talk to the AI beside the same PTY session
```

- [ ] **Step 4: Update `docs/architecture.md`**

Replace:

```markdown
WinkTerm is an AI + terminal human-machine integrated operations tool. The AI and user share the same PTY session, supporting both in-terminal interaction and sidebar conversation modes.
```

with:

```markdown
WinkTerm is an AI + terminal human-machine integrated operations tool. The AI and user share the same PTY session. Users talk to the AI in the sidebar; Craft can write a suggested command into the terminal input line.
```

Replace the core data-flow diagram with:

```text
User Keyboard Input
    │
    ▼
Frontend Terminal (xterm.js)
    │  WebSocket
    ▼
ws_handler.py
    │
    └── keyboard input ──► pty_manager.write() ──► shell process
```

Replace:

```text
│   │   └── ws_handler.py   # WebSocket handler with # detection logic
```

with:

```text
│   │   └── ws_handler.py   # Terminal WebSocket handler
```

Replace:

```markdown
**Note**: AI messages are written directly to the PTY output stream, appearing in the terminal as if they came from the shell itself — this ensures the human-machine unified experience.
```

with:

```markdown
**Note**: Craft can write a suggested command into the PTY input line. Sidebar replies stay in the chat panel.
```

- [ ] **Step 5: Update `CLAUDE.md` and `AGENTS.md` overview and data flow**

In both files, replace:

```markdown
WinkTerm is an AI + terminal "human-machine fusion" ops tool. The AI and the user share the same pty session, and all interaction happens inside the terminal. The user talks to the AI by typing a `# message`; the AI can suggest commands and write them into the input line, where the user presses Enter to run or Backspace to edit.
```

with:

```markdown
WinkTerm is an AI + terminal "human-machine fusion" ops tool. The AI and the user share the same pty session. The user talks to the AI in the sidebar Chat / Craft / Ask panel. Craft can suggest commands and write them into the input line, where the user presses Enter to run or Backspace to edit.
```

In both files, replace:

```text
    ├── Normal input ──► pty_manager.write() ──► shell process
    │
    └── Lines starting with # ──► intercept ──► Agent (LangGraph)
```

with:

```text
    └── Keyboard input ──► pty_manager.write() ──► shell process
```

In both files, replace:

```markdown
| WebSocket handling | `backend/terminal/ws_handler.py` | Message dispatch, `#` detection, Agent invocation |
```

with:

```markdown
| WebSocket handling | `backend/terminal/ws_handler.py` | Message dispatch and PTY forwarding |
```

In both files, replace:

```markdown
AI messages are returned via pty output, preserving the human-machine fusion experience.
```

with:

```markdown
Sidebar replies stay in the chat panel. Craft can write a suggested command into the PTY input line.
```

- [ ] **Step 6: Confirm current docs no longer advertise `#` chat**

```bash
python - <<'PY'
from pathlib import Path
files = [
    Path("README.md"),
    Path("README.zh-CN.md"),
    Path("SHOWHN.md"),
    Path("docs/architecture.md"),
    Path("CLAUDE.md"),
    Path("AGENTS.md"),
]
needles = (
    "In-Terminal Chat",
    "终端内对话",
    "in-terminal `#`",
    "终端内 `#`",
    "type `#`",
    "输入 `#`",
    "# what's wrong",
    "Lines starting with #",
    "以 # 开头的行",
    "`#` detection",
    "`# message`",
)
for path in files:
    text = path.read_text()
    for needle in needles:
        assert needle not in text, f"{path}: {needle}"
print("current docs no longer advertise hash chat")
PY
```

Expected: `current docs no longer advertise hash chat`

- [ ] **Step 7: Commit only if the user asked**

If the user explicitly asked to commit, stage the doc files and wait for confirmation of the message. Otherwise skip the commit.

---

### Task 5: Verify runtime behavior

**Files:**
- Test: `backend/tests/test_terminal_hash_commands.py`
- Runtime: local frontend `http://localhost:3000` and backend `http://localhost:8000` if already running

**Interfaces:**
- Consumes: Tasks 1-4
- Produces: evidence that `#` no longer starts an agent, and sidebar chat still works

- [ ] **Step 1: Re-run the focused backend tests**

```bash
python -m pytest backend/tests/test_terminal_hash_commands.py backend/tests/test_terminal_session_ready.py backend/tests/test_mcp_agent_tools.py backend/tests/test_read_skill_tool.py -q
```

Expected: PASS.

- [ ] **Step 2: Browser check if the local servers are already running**

If `http://localhost:3000` and `http://localhost:8000` are up:

1. Open the app in the Cursor browser.
2. Click the visible terminal and type `# hello`, then Enter.
3. Confirm the line is sent to the shell. On bash / zsh / PowerShell it should remain a comment or otherwise stay a normal shell line. Confirm no `# winkterm:` reply appears.
4. Open the sidebar Chat panel, send a short message, and confirm a reply still arrives.

If the servers are not running, record that the browser check was skipped and do not start extra long-running servers unless needed to finish verification.

- [ ] **Step 3: Commit only if the user asked**

No extra files belong in this task. Skip commit unless the user asked.

---

## Self-review notes

- Spec behavior, architecture deletions, docs list, leftover docstring, tests, and out-of-scope items each map to a task above.
- `get_graph()`, `terminal` agent config, prompts, MCP, skills, sidebar chat, and Craft input-line writes are intentionally untouched.
