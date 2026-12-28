# 右側 Chat 可使用哪些本機 CLI？

「本機已安裝」只代表可以找到程式，**不等於右側可以安全地把對話傳給它**。右側的純文字對話和「AI 工作區 → 本機代理」的互動終端是兩種不同的操作。桌面版不應因沒有 API 金鑰而偷偷改跑代理，也不應使用另一個已登入的帳戶來補救失敗。

| 選項 | 在 WinkTerm 裡怎麼用 | 判斷依據 |
|---|---|---|
| Codex | 使用右側 Chat 顯示的相容性與登入狀態。若未通過檢查，先在本機代理驗證官方 CLI，依畫面的隔離登入指令操作。 | 帳戶由官方 Codex CLI 管理；不可把唯讀沙箱或忽略工具輸出當作禁止執行工具的保證。不要貼上 token。 |
| Cursor CLI | 使用「AI 工作區 → 本機代理 → Cursor」的官方互動模式；不是無工具純文字 Chat。 | 官方支援 CLI 自動化；但 Ask 模式可調查程式碼（唯讀不是無工具）。目前沒有驗證到**此適配器支援的 Cursor 執行檔**可在每輪先強制停用所有工具，不能用另一種 CLI 的參數代替。 |
| Claude Code | 在「AI 工作區 → 本機代理 → Claude」操作原版 CLI，直接由使用者登入、輸入並看見它回應。要用 WinkTerm 自己的模型對話框，可另外明確設定 Anthropic API 模型；API 的計費與訂閱不同。 | 不把 Claude 個人訂閱當成 WinkTerm 的模型端點。官方區分使用者直接操作未修改的 Claude Code，和第三方應用替使用者以訂閱額度送出請求；不能假設已有供應商批准。 |

既有 API 模式、llama.cpp 和本機模型設定不變。切換服務不應搬運另一個服務的聊天紀錄或終端輸出。禁止拿程式設定、cookie 或權杖檔當作替代登入方式。

## 在 Windows、macOS 或 Linux 桌面版接上 Codex

1. 開啟 **AI 工作區 → 本機代理**，提供者選 **Codex**。從「已安裝 CLI 位置」選取官方執行檔，驗證它。本版只開放已核對協定的 `codex-cli 0.180.0`；其他版本不會被自動安裝、更新或假設相容。
2. 如果這是第一次使用 WinkTerm 的隔離帳戶，依該頁顯示的登入指令，在官方 CLI 完成 ChatGPT 登入。已經在這個隔離環境登入可略過；平常終端機登入過不一定代表這裡已登入。**不用填 API 金鑰，也不用建立或授權專案。**
3. 開啟右側 **Chat → 對話來源 → Codex CLI**。按「讀取模型」向已驗證官方 CLI 取得清單與其標記的預設模型，再手動選擇。尚未取得清單時會標示預設名稱未知。清單僅代表 CLI 回傳的模型資訊，不證明帳號有權使用或剩餘額度。若預設或所選模型遭拒，請自行選擇清單中的其他模型；WinkTerm 不會在背景切換或重送。既有 API 模型顯示停用不妨礙已驗證的 Codex 選項。
4. 輸入問題並送出。等待時會有狀態，也可按「停止」。它只把這串對話的近期內容交給所選帳戶，不會帶入左側終端的畫面，也不會替你下指令。官方訂閱或帳戶用量限制仍適用。

切換模型或來源會開始新的對話；讀取或重新整理清單不會更改已選模型、不會提交推理要求。若 CLI 被更換、帳號改變、版本未通過或登入失效，請到「本機代理」重新驗證或登入；不會改用另一個帳號、API 模式或較寬鬆的代理模式。這版文字對話適用於具有相容官方 CLI 的 Windows、macOS、Linux 原生桌面環境；純 Web 不啟動本機 CLI。

## 官方參考與驗證界線

- [Cursor CLI 官方介紹](https://cursor.com/blog/cli)與[Ask mode 說明](https://cursor.com/changelog/cli-jan-16-2026)：官方 CLI 支援腳本執行；Ask 的設計是查閱程式碼而不改動。這不證明所有工具都停用，也不表示 Cursor 禁止所有程式化使用。使用仍應依照 [Cursor 條款](https://cursor.com/terms-of-service)。未嘗試對供應商服務做推理或測試。
- [Claude Code 法務說明](https://code.claude.com/docs/en/legal-and-compliance)的 *Can customers offer Claude Code in their products?* 和 *Authentication and credential use* 必須一起讀。原版程式有可用的官方登入方式，不代表第三方產品可將個人方案當成自製模型服務；不要自行匯入帳戶或限制原版程式的登入選項。組織持有不同商務協議時，需另外確認其適用範圍。
- [Claude Code 非互動模式](https://code.claude.com/docs/en/headless)把 `-p` 列入 Agent SDK 使用方式；[SDK 的驗證說明](https://code.claude.com/docs/en/agent-sdk/overview)另列第三方產品的驗證條件。[CLI 參數](https://code.claude.com/docs/en/cli-reference)提供停用工具等控制，但工具限制不能取代身分授權。
- [Codex App Server 官方協定](https://developers.openai.com/codex/app-server)：支援能力與版本有關。只在相容的協定可保證必要界線時開放。本次檢視官方 0.180.0 CLI 產生的結構：`thread/start` 的 `isolatedDynamicTools` 要求不載入既有指令、MCP 與內建工具，回覆中的同名布林值才代表主程式確實套用。在傳出聊天內容之前需等到明確的 `true`，且傳入的動態工具清單必須為空。只有版本號或唯讀沙箱並不足以判定安全。Windows 模型清單經同一個隔離 App Server 作業及帳戶檢查，僅回傳可顯示的模型 ID 與官方標記的預設名稱，禁止轉送帳號資料或權杖。

### 失敗診斷

若 CLI 未回覆，WinkTerm 會顯示已確認的失敗階段（初始化、帳戶檢查、準備隔離對話、啟動要求、接收回覆或程序）及固定錯誤類別。未通過隔離檢查時不傳送訊息；未取得可解析的真實錯誤原因則顯示未知／協定失敗，不猜測模型遭拒或額度問題。原始 CLI 訊息、stderr、帳戶身份、提示詞或登入憑證不進入錯誤通知。沒有自動重試、替換模型或取消既有隔離限制。

維護驗證可跑 `python backend-rust/tests/official_codex_chat_preflight.py /path/to/official/codex`（Linux/macOS，版本 0.180.0）。測試使用無帳號的臨時 HOME/CODEX_HOME 和無效 loopback proxy，只查看模型目錄及空的隔離 thread acknowledgement；沒有 `turn/start` 或真實 OAuth 登入。此測試並不證明已登入 Windows 帳號有推理權限。
