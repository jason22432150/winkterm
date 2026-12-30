# Cursor CLI Login Design

Date: 2026-12-29

This spec supersedes the authentication and conversation-backend decisions in `docs/superpowers/specs/2026-12-29-cursor-agent-cli-design.md`. Runtime goals stay the same: Chat / Craft / Ask keep WinkTerm tools and the shared PTY.

## Goal

Cursor 供應商改為沿用本機 `agent login`。設定頁拿掉 Cursor API Key，改為偵測 CLI 登入狀態，並提供登入 / 登出。對話改走 `agent acp`，不再用 `cursor-sdk` 跑側邊欄回合。

## Confirmed decisions

- Runtime：維持 WinkTerm 工具與共用 PTY。Cursor 不當完整外部 agent。
- 對話後端：本機 `agent acp`。`authenticate` 使用 `cursor_login`。
- 登入：沿用本機 CLI login。不保存、不讀取 Cursor API Key。不私下讀 CLI token 交給 SDK。
- 設定 UX：顯示 CLI 安裝與登入狀態；提供登入、登出、檢查狀態。拿掉 API Key 欄位。
- 登出：呼叫 `agent logout`，會清除本機 CLI login。設定頁要寫清楚。
- SDK：這次停用 Cursor 對話與抓模型的 SDK 路徑，不順便刪除全部 SDK 程式。
- 不做：Cloud Agents、Cursor 內建 shell 直接操作使用者終端、同步 `~/.cursor/mcp.json`、API Key 備援。

## Why ACP

`cursor-sdk` 1.7.0 只接受 User / Service account API Key。`Agent.create` 沒有 Key 會失敗，也不會讀 CLI login。`agent acp` 的 initialize 已回傳 `cursor_login`，authenticate 可成功。因此要沿用本機 login，對話後端改走 ACP。

## Architecture

```text
Settings UI
  -> /api/cursor/status
  -> /api/cursor/login
  -> /api/cursor/logout
  -> /api/models/fetch
  -> /api/models/stream-test

Chat turn
  -> cursor_provider
       -> cursor_acp (agent acp + cursor_login)
       -> WinkTerm MCP adapter
  -> WinkTerm tools execute in-process
  -> shared PTY / Skills / MCP
```

`api_format` 仍是 `"cursor"`。`ws_chat.py` 與 `AgentBuilder` 繼續呼叫 `stream_cursor_turn`，事件形狀維持 `token` / `thinking` / `tool_start` / `tool_end`。

## Components

| Unit | Responsibility |
|------|----------------|
| `backend/agent/cursor_cli.py` | 尋找 CLI、版本、`--list-models`、`status --format json`、啟動 `login` / `logout` |
| `backend/agent/cursor_acp.py` | 啟動 `agent acp`、JSON-RPC、initialize、authenticate、session、prompt、cancel、關閉行程 |
| `backend/agent/cursor_provider.py` | 維持既有入口；改呼叫 ACP；不再讀 `cursor_api_key` |
| WinkTerm MCP adapter | 把現有 LangChain 工具（含 Skills、MCP tools）掛成 ACP `session/new` 的 MCP server |
| Settings / models API | status、login、logout、fetch、stream-test、title、suggestions |
| `ws_chat.py` / `AgentBuilder` | Cursor 回合仍走 provider |
| SettingsPanel | Cursor 卡片改為登入狀態與登入 / 登出 |

邊界：

- CLI 層不碰對話協定。
- ACP 層不碰設定頁與 PTY。
- Provider 層不直接組 JSON-RPC。
- MCP adapter 只負責工具執行與核准，不負責模型串流。

## Settings and auth

選 Cursor 時顯示：

- CLI 是否安裝與版本
- 是否已 `agent login`
- 登入
- 登出
- 檢查狀態

不再顯示 Cursor API Key，也不再提供清除已保存 Key。

`GET /api/cursor/status` 回傳 CLI 是否安裝、版本、是否已登入。`logged_in` 以 `agent status --format json` 的 `isAuthenticated` 為準。

登入：

- 後端以不自動開瀏覽器的方式啟動 `agent login`（`NO_OPEN_BROWSER=1`）。同一時間只允許一個 login 行程。
- CLI 印出的授權網址回給前端顯示，由使用者在瀏覽器完成授權。
- 完成、失敗、逾時或取消後結束 login 行程，並讓前端重查 status。

登出：呼叫 `agent logout`。這會清掉本機 CLI login，不是只清 WinkTerm 設定。

舊設定檔若仍有 `cursor_api_key`，Cursor 路徑忽略它。這次不強制刪欄位。

## Models

- 已安裝 CLI：執行 `agent --list-models`，解析 `id - name`。
- CLI 不可用：回傳錯誤，保留既有已存模型。不再退回 SDK `models.list()`。
- 未登入：抓模型前提示先登入。
- 未選模型不得送出對話或連線測試。
- 切換到 Cursor 時，只保留出現在本次 Cursor 目錄中的模型。若 `selected_model` 不在該目錄，就清空。
- 連線測試：用所選模型送 `Reply with exactly: OK`。

模型 id 以目錄為準。ACP session 回傳的模型清單可當備援，但不取代 CLI 目錄作為第一來源。

## Runtime

每一輪對話：

1. 確認 CLI 已安裝、已登入、已選模型。
2. 組好系統提示、Skills catalog、終端列表、作用中終端輸出，以及既有對話訊息。
3. 啟動 `agent acp`：
   - `initialize`
   - `authenticate` with `cursor_login`
   - `session/new`，帶上模型、模式，以及 WinkTerm 本機 MCP
   - `cwd` = `~/.winkterm/cursor-workspace/`
4. WinkTerm 啟動 ACP 時處理 workspace trust。不可要求使用者先手動在該空目錄跑一次 `agent`。
5. Ask 對應 ACP `ask`。Chat / Craft 使用能呼叫工具的 ACP 模式，但只透過 WinkTerm MCP 執行工具。
6. 若 ACP `agent` 仍提供內建 shell / edit / read，實作必須關掉或拒絕這些內建工具，只留 WinkTerm MCP。不把 Cursor 內建終端能力交給 ACP client。Cursor 內建 shell 不得直接操作使用者 PTY。ACP 啟動前寫入 workspace `.cursor/cli.json` deny 規則；非 `winkterm:` 的 permission 一律拒絕。使用者 `~/.cursor/mcp.json` 仍會被 ACP 載入，因此只在這個 WinkTerm workspace 的 project-scoped `mcp-disabled.json` 停用目前的 user MCP 名稱，不改 `~/.cursor/mcp.json`。
7. MCP 使用 ACP `session/new` 實際接受的設定。initialize 已宣告 HTTP / SSE；WinkTerm 以本機 loopback MCP 提供工具，執行仍在 WinkTerm 行程內。
8. MCP 工具在 WinkTerm 行程內執行。Ask mode，以及 `require_approval` 的 MCP 工具，執行前走既有 approval。
9. Craft 的 `write_command` 仍只寫入輸入列，等使用者按 Enter。
10. `session/update` 的助理文字送到側邊欄。工具開始時送現有 `tool_start`。
11. 使用者停止時取消目前 ACP run，並結束該輪與 ACP 行程。
12. 每輪結束後關閉 ACP 行程，避免洩漏。

連線測試、標題、建議回覆走同一套 ACP。

## Data flow

設定：

1. 使用者選 Cursor。
2. 前端讀 `/api/cursor/status`。
3. 未登入時按登入；完成後重查 status。
4. 已登入後抓模型、選模型、測試連線、儲存。儲存只寫 `api_format=cursor` 與模型。
5. 登出後重查 status。

對話：

1. 側邊欄送出訊息。
2. Backend 確認 Cursor 格式、CLI 已登入、已選模型。
3. Provider 啟動 ACP 並掛上 WinkTerm MCP。
4. 工具在行程內執行，結果回到 ACP。
5. 最終助理文字寫入對話紀錄。

## Error handling

- CLI 未安裝：設定頁提示安裝。抓模型、連線測試、對話都失敗。
- CLI 已安裝但未登入：提示先登入。
- 登入進行中：顯示等待授權。逾時或取消就結束 login 行程。
- 登入失敗：回 CLI 錯誤，不重試無限次。
- 未選模型：HTTP 400。
- ACP 啟動、workspace trust、authenticate、session 失敗：回可讀錯誤，並關閉 ACP 行程。
- MCP 工具例外：把錯誤字串回給 ACP。
- Approval 拒絕：回 skip 訊息。
- 核准等待期間使用者停止：視為拒絕，並取消 run。
- Log 只記登入狀態與錯誤類型，不寫 token、CLI 憑證，或授權網址上的機密參數。

## Testing

Backend：

- 解析 CLI `--list-models`
- `status --format json` 對應已登入 / 未登入
- CLI 缺失、未登入、未選模型
- login 進行中不重複開第二個行程
- logout 後 status 變未登入
- ACP initialize / authenticate / session / prompt 成功與失敗
- WinkTerm MCP 工具名稱對上現有工具
- Ask mode 與 MCP approval
- cancel / stop 會關掉 ACP 行程
- stream-test 成功與失敗
- 舊的 `cursor_api_key` 即使存在也不再被讀取

Frontend：

- 選 Cursor → 看到登入狀態 → 登入 → 抓模型 → 測試連線 → 儲存
- 未登入時不能顯示已就緒
- 登出後回到未登入
- 切回 Codex / OpenAI / Anthropic 後，原供應商設定仍在
- 四語系字串存在
- 不再出現 API Key 欄位

手動：

- Chat 問一句
- Craft 產生指令並寫入輸入列但不自動執行
- Ask 呼叫工具前出現核准

## Out of scope

- Cloud Agents、worktree、Cursor 內建 read / edit / shell 直接操作使用者環境
- 用 `agent -p` 當對話後端
- 私下讀取 CLI token 或 keychain 交給 SDK
- 保留 Cursor API Key 當備援
- 同步 `~/.cursor/skills` 或 `~/.cursor/mcp.json`
- 一次刪光既有 `cursor-sdk` 依賴與打包設定

## Implementation notes

- ACP initialize 的 `authMethods` 含 `cursor_login`。
- `~/.winkterm/cursor-workspace/` 目前會因 Workspace Trust Required 讓 `session/new` 失敗；實作時要在啟動參數或等價機制處理信任，且只信任這個 WinkTerm 工作目錄。
- `agent acp --help` 目前不列出 `--trust`；錯誤訊息提到可用 `--trust` / `--yolo` / `-f`。實作時以本機 CLI 實際接受的參數為準。
- Desktop / GUI 啟動可能沒有互動 shell 的 `PATH`，CLI 搜尋路徑維持 Homebrew、`~/.local/bin` 等既有候選。
- Context7 沒有完整可用的 Cursor ACP 條目。協定細節以本機 `agent acp` 實測為準。
- 實作前先驗證：ACP 是否能在保留 MCP 工具的同時停用內建 shell / edit。若做不到，停下來與使用者討論，不改讓 Cursor 直接操作 PTY。
- 2026-12-29 閘門結果：workspace deny 加上拒絕非 winkterm permission 後，檔案 / shell / WebFetch / WebSearch 可擋住，winkterm MCP 仍可用。使用者 MCP 無法在不 disable 的情況下從 ACP 卸下；只對 WinkTerm workspace 寫入 `mcp-disabled.json` 後，foreign MCP 不可呼叫，其他 cwd 仍保留使用者 MCP。
