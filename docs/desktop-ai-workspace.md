# WinkTerm 桌面 AI 工作區 / Desktop AI workspace

## 模型管理
1. 啟動原生桌面版，進入設定 → AI 工作區 → 模型。
2. llama.cpp/OpenAI-compatible：Base URL 例如 `http://127.0.0.1:8080/v1` 或使用明確信任的自己的區網/Tailscale IP 及端口。Model ID 與伺服器 GET /v1/models 結果一致。Ollama 例如 `http://127.0.0.1:11434`；Anthropic 使用 `https://api.anthropic.com/v1` 並提供 API key。
3. 儲存後「取得模型」讀取 provider 的官方模型清單，不會下載模型。選擇模型/預設模型。測試先詢問同意，再送一則簡短的提示，可能產生費用。現有 Chat 明確路由優先於預設。每個 provider/model ID 唯一，以免路由歧義。
4. API key 只允許 HTTPS 或數字 loopback。免金鑰的 HTTP 僅接受正規私有 IP/CGNAT (Tailscale)/loopback；HTTP prompt 未加密，不應傳不信任網路。請求由 Rust 發出，不跟隨重新導向或使用代理。
5. macOS 系統 Keychain、Windows Credential Manager、Linux Secret Service (`/usr/bin/secret-tool`，需使用者已有登入的系統 keyring)。鎖定/未安裝會安全失敗，不會另存明文。變更 endpoint/model 後不得沿用原 key；如果 OS 清理舊 key 失敗，會提供清理提醒。model metadata JSON 不含 key。

## 代理
- 本機：[官方 CLI 指南](desktop-agent-cli.md)。Codex 使用唯讀沙箱，Cursor Ask / Claude plan 初始互動終端由使用者操控供應商 UI 的登入、信任、核准與寫入，非自動代答或聲稱獨立 OS 沙箱。缺少 CLI 不自動安裝。Windows 本機代理受獨立進程管理限制；以 UI 顯示的支援為準。
- 雲端：[Cursor Cloud Agents v1](https://docs.grok.com/build/agents-window/cloud-agent/api/endpoints)。使用 scoped API key，預覽 repository/branch/model/prompt 並確認可能費用才啟動；預設不開 PR、不用現有 branch 寫入、不合併。查看 run/status/usage、停止指定 run、開啟原頁。若供應商拒絕 repository / model / 功能，請依官方帳戶設定，不使用非官方 API。Codex/Claude cloud 尚未驗證，不提供假按鈕。

## English
Use Settings → AI workspace. Add/edit model profiles and choose a default; explicit Chat/task routes take precedence. Discover and test with the chosen provider; tests require confirmation. No plaintext credential fallback; keys are in the OS secure store. Only explicitly trusted numeric private LAN/loopback may use keyless HTTP. [OpenAI-compatible llama.cpp](https://github.com/ggml-org/llama.cpp/tree/master/tools/server), [Ollama](https://docs.ollama.com/api/tags), [Anthropic](https://docs.claude.com/en/api/models-list), and [Cursor Cloud](https://docs.grok.com/build/agents-window/cloud-agent/api/endpoints) use their own official protocols. Existing remote/RBAC mode is unchanged. Local CLI mode/permissions are displayed, with operator approvals in vendor UI. No real account, credential, paid call, merge, or deployment in tests.
