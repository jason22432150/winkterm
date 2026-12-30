# Modern Chat Card 設計

以已通過 CI 的 `chore/pnpm-migration` 6acb26e 為基準，在獨立分支 `feat/modern-chat-card` 實作使用者選定的 Voice Assistant Card remix（transitions.dev 社群）。以既有 AIPanel 為唯一真實資料與操作來源，使用 Modern UI 選項，不另建模擬聊天室。Classic 原樣，深/淺色、設定中的動畫開關及 reduced-motion 保留。

## Approaches
- 複製完整 demo：會取代現有訊息、工具核准與共用終端，拒絕。
- **現有元件增強**：保留 useChatWs、真正對話清單、IME/Shift+Enter、@skill、模型/模式/effort/context、排隊、停止、工具核准、刪除/重新命名與新會話；Modern 模式加入選單/X、過場、真實文字輸入的浮層動畫、VoiceBeam 裝飾。採用。
- CSS だけ：無法完成會話清單導航或真實狀態連動，不採用。

頁面依 sidebar 寬高伸縮，不使用 demo 的固定 360×340。動畫 250ms 滑動與 icon swap、150ms 標題淡入淡出、1000ms 送出光暈（不延遲送出、不複製使用者文字）、原始 cubic-bezier(0.22,1,0.36,1)。VoiceBeam 使用真實 streaming 狀態，裝飾不攔截輸入、失效時一般界面可用。純文字：不啟用麥克風、圖片、音訊、模擬文字、外部傳輸。切換頁面或樣式不應重置會話、撰寫中的草稿或既有工具核准。所有不可見控制不接受鍵盤/滑鼠焦點，Escape 可退出；工具核准優先讓對話畫面可見。
