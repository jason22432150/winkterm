# Remove Terminal `#` Chat Design

Date: 2026-12-29

## Goal

移除終端裡用 `# message` 觸發 AI 對話的功能。終端輸入改為原樣進入 PTY。側邊欄 Chat / Craft / Ask，以及 Craft 把指令寫進終端輸入行，維持現況。

## Confirmed decisions

- 範圍：只關掉終端 `#` 攔截。
- 入口：AI 對話只走側邊欄。終端裡的 `# ...` 原樣交給 shell。bash / zsh / PowerShell 通常會把它當成註解；其他 REPL 依該程式自己的語法處理。
- 保留：側邊欄 Chat / Craft / Ask、Craft 寫入終端輸入行、MCP、skills、外部 Agent HTTP API。
- 不做：設定開關、拆掉 `terminal` agent registry / prompt / legacy tools。
- 做法：從 `ws_handler` 拿掉攔截路徑，並清掉對應死碼。

## Behavior

移除前：

1. 使用者在終端輸入 `# what's wrong` 並按 Enter。
2. 字元已先寫入 PTY。`ws_handler` 在 Enter 時解析出 `#` 指令並呼叫 agent。
3. `terminal` agent 讀取目前 PTY 上下文並回覆。
4. 回覆寫成 `# winkterm: ...`。若 `write_command` 正在等使用者，輸入行留下建議指令。

移除後：

1. 使用者輸入的每個字元（含 `#` 與 Enter）都寫入 PTY。
2. 後端不再解析 `#` 指令，也不再呼叫 `terminal` agent。
3. 後端不再把 `# winkterm: ...` 寫進 PTY。
4. 側邊欄送出訊息的路徑不變。Craft / Ask 仍可操作終端並把建議指令寫入輸入行。

## Architecture

`backend/terminal/ws_handler.py`：

- 刪除 `_line_to_hash_command`、`_extract_hash_command_from_screen`、`_clean_terminal_line`、`_ANSI_ESCAPE`。
- 刪除 `hookinput`、`_parse_last_command_from_screen`、`agent_invoke`。
- 刪除 `_last_hash_command`、`_typed_input`。
- `handle()` 在寫入 PTY 後不再呼叫 `hookinput`。
- 保留 screen content、activate、resize、PTY 輸出轉發、`_sanitize_pty_output`。
- 刪除僅供 `agent_invoke` 使用的 import：`get_graph`、`set_has_ai_output`、`AgentState`、`HumanMessage`、`AIMessage`，以及因此變成未使用的 `settings`。

保留但不從終端觸發：

- `backend/agent/graph.py` 的 `get_graph()`
- `backend/agent/registry/agents.yaml` 的 `terminal` agent
- `backend/agent/prompts/terminal.yaml` 與 `terminal.zh.yaml`
- `backend/agent/tools/terminal_legacy.py`

`get_graph()` 仍被 MCP cache 測試使用，所以留下。`get_terminal_context_raw` 仍由側邊欄 `ws_chat.py` 與 HTTP routes 使用。

資料流：

```text
User keyboard input
 │
 ▼
Frontend Terminal (xterm.js)
 │ WebSocket
 ▼
ws_handler.py
 │
 └── all input ──► pty_manager.write() ──► shell process
```

側邊欄對話仍走既有 chat WebSocket，不經 `#` 攔截。

## Docs

更新仍把 `#` 對話寫成產品入口的現行文件：

- `README.md`
- `README.zh-CN.md`
- `SHOWHN.md`
- `docs/architecture.md`
- `CLAUDE.md`
- `AGENTS.md`

Demo 區塊改寫成側邊欄或 Craft 與終端共用 PTY 的說明，不再示範 `$ # what's wrong`。Feature 列表拿掉 In-Terminal Chat。Architecture 拿掉 `Lines starting with #` 分支。

歷史 spec / plan 不改，包括 `docs/superpowers/specs/2026-12-29-agent-skills-design.md` 與 `docs/superpowers/specs/2026-12-29-skill-mention-picker-design.md`。

## Error handling

- `#` 行不再觸發 agent，因此也不再走 agent 失敗時寫入 PTY 的 `❌ AI 调用出错` 路徑。
- PTY 啟動失敗、SSH 連線不存在、WebSocket 斷線，仍沿用現有終端錯誤處理。
- 側邊欄 Chat / Craft / Ask 的錯誤處理不變。

## Testing

後端：

- 刪除 `backend/tests/test_terminal_hash_commands.py` 裡所有 `#` 攔截與 `agent_invoke` 測試。
- 新增測試：`TerminalWSHandler` 不再定義 `hookinput` 與 `agent_invoke`。
- 不新增需要真實 PTY 的整合測試；輸入轉發仍由現有 `handle()` 路徑負責。
- 既有 terminal session、MCP、`read_skill`、側邊欄 chat 測試維持通過。

執行：

- 執行與 `ws_handler`、terminal session 相關的 pytest。
- 若本機前後端已在跑：在終端輸入 `# hello`，應看到 shell 把該行當註解；側邊欄 Chat 仍可送出並收到回覆。

## Out of scope

- 刪除 `terminal` agent、prompt、legacy tools
- 改側邊欄 Chat / Craft / Ask
- 改 Craft 寫入終端輸入行
- 改 MCP、skills、外部 Agent HTTP API
- 新增設定開關
- 改寫歷史 spec / plan
- 重錄 demo GIF 或 promo video

## Implementation notes

- 新程式註解使用英文。
- 這次只刪攔截相關程式，不順便重構 PTY spawn / resize。
- `terminal_legacy.py` 的 module docstring 仍描述 `#` 觸發；因為這次保留該模組，docstring 改成說明這些是 lightweight terminal tools，且 `get_terminal_context_raw` 仍供側邊欄使用。
