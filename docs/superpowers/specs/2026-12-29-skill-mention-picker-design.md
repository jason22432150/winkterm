# Skill Mention Picker Design

Date: 2026-12-29

## Goal

讓側邊欄 Chat / Craft / Ask 輸入框在使用者輸入 `@` 時跳出 skill 候選清單，選取後插入 `@skill-name`，再由 Agent 走現有的 `read_skill` 流程讀取該 skill。

這一刀不做終端 `@` 選單、不新增 API、不改寫送出內容，也不把完整 skill 全文注入提示。

## Confirmed decisions

- 入口：只做側邊欄 Chat、Craft、Ask。終端 `#` 輸入維持不變。
- 插入：選取後寫入 `@skill-name` 並加一個尾隨空白。送出內容就是 textarea 原文。
- 清單內容：只列出已啟用且有效的 skill，顯示 `name` 與 `description`。
- 提示：使用者訊息若含有對得上目錄名稱的 `@name`，先呼叫 `read_skill(name)`。
- 觸發：只有 `@` 出現在輸入開頭，或前一個字元是空白／換行時才打開清單。
- 篩選：只依 `name` 做不分大小寫的前綴比對。
- 做法：前端選單加上 catalog / prompt 提示。Chat WebSocket payload 維持 `{ type: "chat", content }`。

## Interaction

選單位於 `AIPanel` 既有的側邊欄 textarea。Chat、Craft、Ask 共用這個輸入框，因此三種模式行為相同。

打開規則：

- 檢查游標所在的 token。
- token 以 ASCII `@` 開頭。
- `@` 位於 index 0，或前一個字元是空白或換行。
- `user@host` 這類 token 中間的 `@` 不會打開清單。
- 全形 `＠` 不會打開清單。
- IME 組字期間不打開清單，也不把 Enter 當成選取。沿用 `shouldIgnoreEnterForIme`。

清單規則：

- 清單打開時請求 `GET /api/settings/skills`。
- 只保留 `enabled` 為 true 且 `valid` 為 true 的項目。
- query 是 `@` 之後、仍在同一 token 內、直到游標的文字。
- `name` 以該 query 為前綴即符合，比對不分大小寫。
- 每一列顯示 `name` 與 `description`。
- 沒有可用 skill，或前綴沒有命中時，不渲染清單。

鍵盤與指標：

- `ArrowUp` / `ArrowDown` 移動反白。
- `Enter` 或 `Tab` 插入目前反白的 skill。
- `Escape` 關閉清單，已輸入文字保持不變。
- 點選某一列即插入該 skill。
- 點選清單外側即關閉。
- 清單打開時，`Enter` 只做選取、不送出。`Shift+Enter` 仍插入換行。

插入：

- 只把 `@` 到游標這一段換成 `@skill-name `。游標後面、即使仍在同一個 token 內的文字必須保留。
- 游標停在尾隨空白之後。
- 同一則訊息可以有多個 mention。

使用者仍可手打 `@skill-name`。選單是可選捷徑，不是唯一入口。

## Architecture

前端：

- `AIPanel` 負責開關、游標追蹤、鍵盤處理與插入。
- 獨立 helper 解析目前的 `@` token，並依名稱前綴篩選 skill，方便單元測試。
- 選單呼叫既有的 settings 清單 API，不新增路由。

後端：

- Runtime 載入維持 catalog + `read_skill`。完整 `SKILL.md` 仍只透過 `read_skill` 讀取。
- `SkillStore.render_catalog()` 保留原本依 description 匹配的說明，並新增一句：使用者訊息若含有對得上目錄名稱的 `@name`，先呼叫 `read_skill(name)`。
- LangGraph `_llm_call` 與 Codex 側邊欄 `ws_chat.py` 都已附加 `render_catalog()`，因此兩邊都會拿到這句。
- 更新 `chat`、`craft`、`terminal` 的中英文 Skills 段落。Ask 沿用 `craft`。
- 終端 `#` 偵測與 pty 處理不改。若終端 `#` 訊息本身已含 `@name`，提示規則仍然適用。

資料流：

1. 使用者在側邊欄輸入 `@`
2. 前端載入 skill 清單並顯示符合的候選
3. 選取後寫入 `@skill-name `
4. 送出 textarea 原文，走既有 chat WebSocket
5. 系統提示帶上 catalog 與 `@name` 規則
6. Agent 呼叫 `read_skill`，再回答或繼續使用其他工具

## Catalog text

至少有一個已啟用且有效的 skill 時，附加：

```text
<skills>
Use a skill when its description matches the task. Call read_skill(name) before following it.
If the user message contains @name matching a catalog entry, call read_skill(name) first.
- nginx-502: Diagnose nginx 502 by checking config, upstream, and error log.
</skills>
```

沒有可用 skill 時省略整個區塊。儲存無法讀取時仍回傳 `""`。

## Error handling

- skill 清單請求失敗、`401`、或 payload 無法解析：關閉清單。輸入與送出仍可用。
- 沒有可用 skill，或前綴沒有命中：不顯示空清單。
- 清單打開後 skill 被停用或刪除，仍可能送出 `@name`。`read_skill` 回傳既有錯誤字串，Agent 再告訴使用者。
- 過期的清單回應：只採用最後一次打開請求的結果。
- 選單失敗不得阻斷 Chat / Craft / Ask。

## Testing

後端：

- 有可用 skill 時，`render_catalog()` 包含 `@name` → `read_skill(name)` 這一行；沒有 skill 時仍回傳 `""`。
- Codex 側邊欄 instructions 也包含同一句 catalog。
- 既有 catalog 與 `read_skill` 測試維持通過。

前端：

- 用現有 `node --test` TypeScript loader 測試 token helper：輸入開頭 `@`、空白後 `@`、忽略 `user@host`、不分大小寫前綴、無命中。
- 瀏覽器：Chat / Craft / Ask 輸入 `@` 會出現清單；選取後插入 `@skill-name `；送出後出現 `read_skill`；停用的 skill 不出現；`user@host` 不打開清單。

## Out of scope

- 終端 `@` 候選清單
- 新的 skills API
- Chat WebSocket 帶結構化 `skills: []`
- 送出前把 `@name` 改寫成說明文字
- 把完整 `SKILL.md` 注入提示
- 用全形 `＠` 觸發
- MCP、自訂 Agents、Hooks

## Implementation notes

- skill 探索、啟用狀態與 catalog 渲染繼續集中在 `backend/agent/skills.py`。
- 選單插入 mention 時不重建 agent graph。
- 只有選單需要 `name` / `description` 以外的可見文字時，才新增 i18n 字串。
- 新程式的註解與 docstring 使用英文，符合 repository 規則。
