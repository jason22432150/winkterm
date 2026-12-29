# Agent MCP Design

Date: 2026-12-29

## Goal

讓 WinkTerm 內建 Agent 使用使用者自訂的 MCP servers。使用者在設定頁管理這些 MCP。本切片只做 MCP。自訂 Agents 與 Hooks 不在範圍內。Skills 已完成，維持現況。

## Confirmed decisions

- Runtime：WinkTerm 內建 Agent，不是外部 Cursor / Codex / Claude Code 設定。
- Agents：`terminal`、`chat`、`craft`。Ask mode 沿用 `craft`。
- 傳輸：本機 stdio（`command` + `args` + `env`）與遠端 Streamable HTTP（`url` + 可選 headers）。
- 遠端登入：網址可匿名連線；可加 API Key / 自訂 headers；對方要求時走瀏覽器 OAuth。
- 工具暴露：每個 MCP tool 都變成 Agent 可直接呼叫的工具。工具清單變更後重新編譯 agent graphs。
- 核准：詢問模式維持每次工具都先確認。每個 MCP 另有 `require_approval`；勾選後，非詢問模式呼叫該 MCP 的工具也要先確認。
- 設定 UX：放在 Settings → Agent Behavior，接在 Skills 下面。表單與貼上設定都提供。
- 儲存：使用者目錄，`~/.winkterm/mcp.json`。OAuth 憑證由 SDK store 保存，不把完整 secret 回傳前端。
- 第一版只接 MCP tools，不接 resources 與 prompts。

## Storage

```text
~/.winkterm/mcp.json
~/.winkterm/mcp-oauth/          # SDK OAuth store; not plaintext tokens
~/.winkterm/mcp-oauth.key       # 0600 key for the SDK store
```

`mcp.json` 範例：

```json
{
  "servers": {
    "context7": {
      "enabled": true,
      "transport": "http",
      "url": "https://mcp.context7.com/mcp",
      "headers": {
        "Authorization": "Bearer ctx7sk-..."
      },
      "require_approval": false
    },
    "local-demo": {
      "enabled": true,
      "transport": "stdio",
      "command": "npx",
      "args": ["-y", "@upstash/context7-mcp"],
      "env": {
        "CONTEXT7_API_KEY": "ctx7sk-..."
      },
      "require_approval": true
    }
  }
}
```

規則：

- Server id 必須符合 `^[a-z0-9]+(?:-[a-z0-9]+)*$`。
- `transport` 只能是 `stdio` 或 `http`。
- `stdio` 必填非空 `command`；`args` 預設 `[]`；`env` 預設 `{}`。不可同時帶 `url`。
- `http` 必填 `url`，且必須是 `http://` 或 `https://`。不可同時帶 `command`。
- `headers` 與 `env` 的 key / value 都必須是字串。
- `enabled` 與 `require_approval` 必須是布林值。缺省時 `enabled=true`、`require_approval=false`。
- PUT 不可改名。要改名只能刪除後重建。
- `mcp.json` 不存在時，視為沒有任何 MCP。
- `mcp.json` 無法讀取或 JSON 無效時，不連任何 MCP，設定頁顯示讀取失敗；不可把損壞檔當成空設定後覆寫。
- OAuth client info、access token、refresh token、expiry 由 MCP SDK store 保存在 `~/.winkterm/mcp-oauth/`，加密金鑰在 `~/.winkterm/mcp-oauth.key`（`0600`）。不另寫一份明文 `mcp-auth.json`。
- 寫入 `mcp.json` 使用先寫暫存檔再 rename，避免寫到一半留下半份檔。

Secret 回傳規則與現有 API Key 相同：

- GET 清單不回傳 `headers` / `env`。
- GET 單筆回傳 `headers` / `env`，但值一律遮罩。
- 更新時若某個 secret 欄位是空字串或仍是遮罩值，保留磁碟上的舊值。若要刪除某個 header 或 env，必須在更新內容裡拿掉該 key。
- OAuth token 永不出現在 settings API 回應。

## Runtime

後端啟動時讀取已啟用的 MCP，並嘗試連線。單一 server 失敗不可阻止其他 server，也不可阻止 WinkTerm 啟動。

連線：

- `stdio`：在後端行程所在環境啟動 `command` + `args`。子行程只繼承 MCP SDK 預設環境，再疊加該 server 設定的 `env`；不把後端完整環境變數（含 API Key）傳給 MCP 行程。找不到指令、行程立刻退出、握手失敗，都記成該 server 的錯誤。
- `http`：連到 `url`，每次請求帶上已儲存的 `headers`。若已有未過期 OAuth access token，改用 `Authorization: Bearer <access_token>`，覆蓋同名 header。
- 遠端若回 401 且可發現 OAuth metadata，狀態改為 `needs_login`，先不把該 server 的工具交給 Agent。
- 連線成功後呼叫 `tools/list`，把每個 tool 轉成 LangChain tool。
- Agent 可見工具名：`{server_id}__{tool_name}`。允許字元為 `A-Z`、`a-z`、`0-9`、`_`、`-`。其他字元改成 `_`。名稱衝突時該 tool 略過，並在該 server 狀態寫入錯誤。
- 初次連線與 `tools/list` 上限 20 秒。逾時則該 server 狀態為 `error`。
- 工具說明沿用 MCP 提供的 description；若空白，用工具名。
- 工具參數 schema 沿用 MCP `inputSchema`。缺少 schema 時用空 object。

呼叫：

- Agent 呼叫 `{server_id}__{tool_name}` 時，後端對該 server 執行 `tools/call`。
- 回傳文字內容給模型。若有多段文字，以換行串接。沒有文字但有 structured content 時，改回 JSON 字串。
- MCP 回報 tool error 時，把錯誤字串回給模型，不讓整輪對話崩潰。
- 呼叫逾時：stdio 與 http 的單次 tool call 上限 60 秒。逾時回錯誤字串。
- 若呼叫時發現連線已斷，先重連一次；再失敗就回錯誤字串。

核准：

- Ask mode：每個工具（含 MCP）都先走現有 `request_approval`。
- 非 Ask mode：只有該 MCP 的 `require_approval=true` 時，才對該 MCP 工具要求確認。
- 使用者拒絕後，該工具不執行，並把拒絕結果回給模型。同一批後續工具的處理與現有 Ask mode 相同。

Graph 更新：

- 目前 tools 在編譯 graph 時綁定。MCP 新增、刪除、啟用、停用、連線成功、登入成功、登出、工具清單變更後，必須 `AgentFactory.reload()`，讓 `terminal` / `chat` / `craft` 重新綁定工具。
- 只改 `require_approval` 或 secret、且工具清單不變時，可以不重編 graph；執行時仍讀最新核准設定。

行程生命週期：

- 已啟用的 stdio server 在後端存活期間保持連線。
- 停用或刪除 stdio server 時，關閉該子行程。
- 後端關閉時，關閉所有 stdio 子行程。
- 停用或刪除 http server 時，關閉該 HTTP session。
- 登出只清該 server 的 OAuth 憑證，並重新連線；若仍需登入，狀態回到 `needs_login`。

Docker：

- 本機 stdio 能否成功，取決於容器內是否有該 `command`（例如 `npx`）。失敗時設定頁顯示找不到指令或啟動失敗。
- 遠端 HTTP 不依賴容器內的 Node。

## Settings UI

MCP 放在 Settings → Agent Behavior，位於 Skills 下方。不新增左側分頁。

清單每一列顯示：

- 名稱
- 類型：本機 / 遠端
- 啟用開關
- 「呼叫前先問我」開關
- 狀態：`connected` / `needs_login` / `error` / `disabled` / `connecting`
- 狀態為 `error` 時顯示簡短原因
- 遠端且需要或已完成 OAuth 時，顯示登入或登出
- 編輯、刪除

另外提供「新增 MCP」與空狀態。

新增 / 編輯提供兩種輸入，可互相切換：

1. 表單
   - 名稱
   - 類型
   - 本機：command、args（一行一個）、env（key/value）
   - 遠端：url、headers（key/value）
   - 啟用
   - 呼叫前先問我
2. 貼上設定
   - 接受單一 server 物件，或 Cursor 風格 `{ "mcpServers": { "<name>": { ... } } }`
   - 若貼上多個 server，一次匯入全部；名稱衝突則整批拒絕並說明哪個名稱重複
   - 有 `command` 視為 `stdio`；有 `url` 視為 `http`
   - 只解析出一個 server 時，填入表單讓使用者確認後再存
   - 解析出多個 server 時，確認後批次建立
   - 解析失敗保留原文並顯示錯誤

OAuth：

- 桌面版可開啟系統瀏覽器。
- 設定頁一律顯示授權網址，並提供貼上回呼網址的欄位，行為對齊現有 Codex 登入。
- 登入成功後自動重連該 MCP。
- 登出需確認，確認後清除該 MCP 的 OAuth 憑證。

其他行為：

- 刪除需確認。
- 啟用 / 停用、核准開關、設定儲存後，下一輪 Agent 對話使用新工具清單，不必重啟整個 WinkTerm。
- 既有密碼 / API Key 保留邏輯不變。
- i18n 補 `zh`、`zh-TW`、`en`、`fr`。

## API

全部放在現有 settings API 旁。

| Method | Path | Purpose |
|--------|------|---------|
| GET | `/api/settings/mcp` | 列出 servers：`name`、`transport`、`enabled`、`require_approval`、`status`、`error`、`tool_count`、`oauth_logged_in`。不含 secret 原文。 |
| POST | `/api/settings/mcp` | 建立一筆。body 為單筆 server，或 `{ "mcpServers": { ... } }` 批次匯入。批次中任一筆不合法或名稱衝突，整批不寫入。 |
| GET | `/api/settings/mcp/{name}` | 讀取單筆，secret 遮罩。 |
| PUT | `/api/settings/mcp/{name}` | 更新設定。不可改名。secret 未改則保留舊值。 |
| PUT | `/api/settings/mcp/{name}/enabled` | `{ "enabled": true/false }` |
| PUT | `/api/settings/mcp/{name}/require-approval` | `{ "require_approval": true/false }` |
| DELETE | `/api/settings/mcp/{name}` | 刪除設定、關閉連線、清除該 server 的 OAuth 憑證。 |
| POST | `/api/settings/mcp/{name}/oauth/start` | 開始 OAuth，回傳 `auth_url`。stdio server 或不支援 OAuth 的遠端回 400。 |
| POST | `/api/settings/mcp/{name}/oauth/callback` | `{ "callback_url": "..." }` 完成授權。 |
| POST | `/api/settings/mcp/{name}/oauth/logout` | 清除該 server 的 OAuth 憑證並重連。 |
| GET | `/api/settings/mcp/oauth/{issuer_hash}/callback` | 瀏覽器授權後的導向頁；瀏覽器能連到本機後端時直接完成登入，否則改用貼上網址。 |
| POST | `/api/settings/mcp/parse` | `{ "text": "..." }` 解析貼上內容，成功回傳正規化後的 server 列表，不寫檔。 |

錯誤：

- 名稱不合法、transport 欄位不合法、重新命名、名稱衝突：400。
- 找不到 server：404。
- 讀寫設定檔失敗：500，detail 可給前端 toast。
- OAuth 尚未開始就送 callback、callback 無效、state 不符：400。

## Context7 example

第一版必須能用下列任一方式接上 Context7：

本機：

```json
{
  "command": "npx",
  "args": ["-y", "@upstash/context7-mcp"]
}
```

遠端金鑰：

```json
{
  "url": "https://mcp.context7.com/mcp",
  "headers": {
    "Authorization": "Bearer YOUR_API_KEY"
  }
}
```

遠端登入：使用需要 OAuth 的 Context7 網址 `https://mcp.context7.com/mcp/oauth`，由使用者在設定頁完成登入。

連上後，Agent 應能看到並呼叫 Context7 的 `resolve-library-id` 與 `query-docs`（實際工具名以 server 回傳為準，前面加上 `context7__`）。

本機方式需要執行環境有 Node.js 與 `npx`。遠端方式不需要。

## Error handling

- 設定儲存失敗：toast 後端錯誤，保留編輯內容。
- 單一 MCP 連線失敗：該列顯示錯誤，其他 MCP 與既有 Agent 功能繼續可用。
- 找不到本機指令：狀態 `error`，原因需指出 command 無法啟動。
- 遠端逾時或 DNS 失敗：狀態 `error`，原因需指出連線失敗。
- 需要登入：狀態 `needs_login`，不把該 server 工具交給 Agent。
- OAuth 失敗或過期且無法 refresh：狀態回到 `needs_login`。
- `mcp.json` 損壞：設定頁顯示讀取失敗，Agent 不載入 MCP tools。
- Tool 呼叫失敗：回短錯誤字串給模型。
- 名稱衝突的 tool：略過該 tool，不讓整個 server 的其他 tool 一起消失。

## Out of scope

- 自訂 Agent 定義
- Hooks
- MCP resources、prompts、sampling、roots
- 舊版 HTTP+SSE transport
- 從 `~/.cursor/mcp.json` 自動同步
- 專案層 `.winkterm/mcp.json`
- 把 WinkTerm 自己的 `winkterm-mcp` 預設裝進內建 Agent
- 在 Docker image 內預裝 Node，只為了跑本機 MCP

## Testing

Backend：

- 合法 stdio / http 設定可建立；缺 command 或 url、非法名稱、stdio 與 http 欄位混用會被拒絕
- GET 遮罩 env / headers；更新時遮罩值或空值保留舊 secret
- 損壞的 `mcp.json` 不會被空設定覆寫
- 啟用後可連上測試用 stdio MCP，並列出 tools
- 啟用後可連上測試用 HTTP MCP，並帶上 headers
- HTTP 401 + OAuth metadata 時狀態為 `needs_login`，此時 Agent 看不到該 server 工具
- OAuth callback 成功後狀態變 `connected`，工具出現
- 停用或刪除後工具消失；stdio 子行程結束
- `require_approval=true` 時，非 Ask mode 也會要求確認
- Ask mode 對 MCP 工具仍要求確認
- 一個 MCP 失敗不影響另一個 MCP

Frontend / runtime：

- 設定頁：表單新增、貼上匯入、編輯、啟用、停用、刪除
- 遠端可貼 Context7 網址並連線；有金鑰時請求帶上 Authorization
- 需要登入時可開啟或複製授權網址，並可貼回呼網址完成登入
- Chat 或 Craft 能呼叫已連上的 MCP tool
- 終端 `#` 能呼叫已連上的 MCP tool
- 未設定任何 MCP 時，現有聊天、終端、Skills 行為不變

手動驗證可用 Context7，但自動化測試用本機假 MCP server，不依賴外網或真實 API Key。

## Implementation notes

- MCP 設定讀寫、secret 遮罩、名稱驗證集中在同一個 backend module，settings API 與 runtime 共用。
- 連線與 tool 轉換集中在 MCP manager；Agent factory 只向 manager 要目前可用 tools。Manager 快取最近一次成功的 tool 清單，讓目前同步的 graph 編譯不必在編譯當下做網路 I/O。
- FastAPI 路由必須先註冊 `/api/settings/mcp/parse`，再註冊 `/api/settings/mcp/{name}`，避免 `parse` 被當成 server 名稱。
- 已停用的 server 狀態固定為 `disabled`，即使先前曾經連上。
- 新增 Python 依賴時同步更新 `backend/requirements.txt`。優先使用官方 MCP Python SDK；若使用 LangChain MCP adapters，也要固定可重現的依賴宣告。
- 程式註解與 docstring 用英文。設定頁文案走現有 i18n。
- Skills 的 catalog / `read_skill` 路徑不變。MCP tools 是額外工具，不取代 Skills。
