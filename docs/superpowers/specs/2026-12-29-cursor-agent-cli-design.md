# Cursor Agent Provider Design

Date: 2026-12-29

> Auth and conversation backend are superseded by `docs/superpowers/specs/2026-12-29-cursor-cli-login-design.md`. Cursor now reuses local `agent login` and talks through `agent acp`.

## Goal

在 AI 連線設定新增 **Cursor** 供應商。使用者用 Cursor 帳號與模型跑側邊欄 Chat / Craft / Ask。終端仍走共用 PTY 與 WinkTerm 既有工具。

## Confirmed decisions

- Runtime：維持 WinkTerm 工具與共用 PTY。Cursor 不當完整外部 agent。
- 對話後端：Python `cursor-sdk` local agent。關掉 Cursor 內建工具，把 WinkTerm 工具掛成 custom tools。
- CLI：本機 `agent` / `cursor-agent` 負責安裝偵測與模型目錄。
- 登入：設定頁保存 Cursor API Key。已安裝的 Python `cursor-sdk` 1.7.0 沒有 `Cursor.auth.login()`，也沒有自訂 credential store。
- 憑證：存在 `~/.winkterm/config.json` 的 `cursor_api_key`，與 OpenAI / Anthropic 的 `api_key` 分開。不寫入 `~/.cursor/sdk/auth.json`。
- 登出：清空已保存的 `cursor_api_key`，不呼叫 `agent logout`。
- 設定 UX：AI 連線設定新增 Cursor 卡片。選取後隱藏 Base URL，改顯示 Cursor API Key。
- 不做：Cloud Agent、Cursor CLI 自己跑 shell / 改檔、同步 `~/.cursor/mcp.json`、SDK browser login、重用 `agent login`。

## Architecture

`api_format` 新增 `"cursor"`。OpenAI / Anthropic 維持 LangChain。Codex 維持既有 WebSocket 路徑。Cursor 走獨立 provider，行為對齊 Codex：`ws_chat.py` 與 `AgentBuilder` 共用同一套呼叫。

```text
Settings UI
  -> /api/cursor/status
  -> /api/models/fetch (api_format=cursor)
  -> /api/models/stream-test

Chat turn
  -> Cursor provider (cursor-sdk local agent)
       tools=[] + WinkTerm custom tools
  -> WinkTerm tools execute in-process
  -> shared PTY / Skills / MCP
```

新增依賴 `cursor-sdk`。套件授權為 Proprietary；Python 需求 `>=3.10`，本專案使用 3.12。`requirements.txt` 必須同步鎖版本。

## Components

| Unit | Responsibility |
|------|----------------|
| `backend/agent/cursor_cli.py` | 尋找 `agent` / `cursor-agent`，解析 `--list-models` |
| `backend/agent/cursor_provider.py` | SDK auth、模型、local agent、stream、cancel |
| Settings / models API | 狀態、抓模型、連線測試、保存 / 清除 API Key |
| `ws_chat.py` / `AgentBuilder` | `api_format=cursor` 時改走 Cursor provider |
| SettingsPanel | Cursor 卡片、API Key、CLI 狀態、模型與測試 |

CLI 搜尋路徑對齊 Codex：`PATH`、Homebrew、`~/.local/bin`、Windows npm 目錄。GUI 啟動可能沒有互動 shell 的 `PATH`。

## Settings and auth

選 Cursor 時顯示：

- CLI 是否安裝與版本
- Cursor API Key 欄位（密碼框，保存後遮罩）
- 檢查狀態
- 清除已保存的 Key

保存規則與其他 secret 相同：欄位含 `****` 或留空時保留原值。前端只拿遮罩後的 key。

`GET /api/cursor/status` 回傳 CLI 是否安裝、版本、是否已保存 key。

呼叫 SDK 時必須明確傳入已保存的 `cursor_api_key`。未保存則拒絕執行。不可讓 SDK 自行讀取行程環境裡的 `CURSOR_API_KEY` / `GROK_BUILD_API_KEY`。

## Models

- 已選 Cursor 且 CLI 可用：執行 `agent --list-models`（或 `agent models`），解析 `id - name` 列。
- CLI 不可用但已保存 API Key：改用 SDK `models.list()`。
- 兩者都不可用：保留既有已存模型，回傳錯誤。
- 未選模型不得送出對話或連線測試。
- 切換到 Cursor 時，只保留出現在本次 Cursor 目錄中的模型。若 `selected_model` 不在該目錄，就清空，直到使用者重新選擇。
- 連線測試：用所選模型送 `Reply with exactly: OK`，把文字流回設定頁。

模型 id 以目錄為準，例如 `composer-2.5`、`auto`。不在前端寫死完整清單。

## Runtime

每一輪對話：

1. 組好系統提示、Skills catalog、終端列表、作用中終端輸出，以及既有對話訊息。
2. 建立 local SDK agent：
   - `model` = 已選模型
   - `tools=[]`；若 custom tools 必須透過 `"mcp"` 能力組才能出現，則只開 `"mcp"`
   - `setting_sources` 維持 inline-only，不載入 user / project / team Cursor 設定
   - `cwd` = `~/.winkterm/cursor-workspace/` 空目錄
   - custom tools = 目前 agent 的 WinkTerm 工具（含 MCP tools）
3. SDK 負責 tool loop。WinkTerm 不再用 LangGraph 對 Cursor 做第二層 tool loop。
4. Custom tool 在 WinkTerm process 內執行，因此 PTY、Skills、`write_command` 行為不變。
5. Ask mode，以及 `require_approval` 的 MCP 工具，在 custom tool 執行前走既有 approval。拒絕時把 skip 訊息回給 SDK。
6. Craft 的 `write_command` 仍只寫入輸入列，等使用者按 Enter。
7. SDK assistant 文字送到側邊欄。tool 開始時送出現有 `tool_start`。
8. 使用者停止時 cancel 目前 SDK run，並結束該輪。
9. 每輪結束後關閉該次 agent / bridge handle，避免洩漏行程。

側邊欄只使用 `chat` / `craft`（Ask 沿用 `craft`）。若其他入口仍呼叫 `AgentBuilder`，Cursor 路徑同樣注入 WinkTerm 工具，不得改讓 Cursor 內建 shell 直接跑指令。

## Data flow

1. 使用者在設定頁選 Cursor，保存 API Key，抓模型並儲存。
2. 側邊欄送出訊息。
3. Backend 確認 `api_format=cursor`、已保存 Key、已選模型。
4. Provider 啟動 local agent，串流文字與 tool 事件。
5. Custom tool 執行 WinkTerm 工具，結果回到 SDK。
6. 最終助理文字寫入對話紀錄。

## Error handling

- CLI 未安裝：允許用已保存的 API Key 對話；模型目錄改走 SDK；設定頁提示可安裝 CLI。
- 未保存 API Key 或金鑰無效：對話、SDK 抓模型、連線測試失敗，要求填寫有效 Key。
- 未選模型：HTTP 400。
- Workspace / SDK 啟動失敗：把可讀錯誤回前端，不重試無限次。
- Custom tool 例外：回傳錯誤字串給 SDK，不讓整輪未捕捉崩潰。
- Approval 等待期間若使用者停止：視為拒絕，並 cancel run。
- Log 只記狀態與錯誤類型，不寫 API key。

## Testing

Backend：

- 解析 CLI `--list-models` 輸出
- CLI 缺失時改走 SDK catalog
- status / 保存與清除 `cursor_api_key` / 遮罩與留空保留
- 未保存 Key、未選模型
- `tools=[]`（或僅 `"mcp"`）且 custom tools 名稱對上 WinkTerm 工具
- Ask mode 與 MCP approval
- cancel / stop
- stream-test 成功與失敗

Frontend：

- 選 Cursor → 填 API Key → 抓模型 → 測試連線 → 儲存
- 切回 Codex / OpenAI / Anthropic 後，原供應商設定仍在
- 密碼 / API Key 保留邏輯不變
- 四語系字串存在

手動：Chat 問一句；Craft 產生指令並寫入輸入列但不自動執行；Ask 呼叫工具前出現核准。

## Out of scope

- Cloud Agents、worktree、Cursor 內建 read / edit / shell
- 用 `agent -p` 或 `agent acp` 當對話後端
- SDK browser login
- 重用 `agent login` session
- 匯入 `~/.cursor/skills` 或 `~/.cursor/mcp.json`
- Cursor reasoning effort UI（第一版用模型目錄預設）

## Implementation notes

- 已核對 `cursor-sdk` 1.7.0：有 `tools`、`custom_tools`、`AsyncClient.launch_bridge`；沒有 `Cursor.auth`。對話與 SDK 目錄都明確傳入 `cursor_api_key`。
- FastAPI 使用 async client（`AsyncClient.launch_bridge` / `AsyncAgent`），不要在 event loop 裡跑同步 SDK client。
- Desktop 打包必須帶上 `cursor-sdk` 與其 bridge binary。
- Context7 沒有完整官方 Cursor CLI 條目。CLI 旗標以本機 `agent --help` 與後續官方文件為準：`-p`、`--list-models`、`login`、`status`、`acp`。
