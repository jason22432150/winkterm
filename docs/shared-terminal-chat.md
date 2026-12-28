# 右側 Chat：讓 AI 協助操作同一個終端機

1. 開啟一個本機或 SSH 終端機分頁。到右側 Chat 選擇來源和模型。本機/API 模型按「選擇 Chat 模型」會跳到既有的模型路由設定；切換該路由會影響同一後端的 Chat 工作階段。CLI 模式從該 CLI 實際提供的模型清單選擇。未通過相容性驗證的 CLI 不開放此功能。
2. 展開「共用終端機」，確認分頁名稱及 AI 來源。**只想請 AI 分析**時，在終端機選取幾行，按「預覽選取的文字」，檢查後才傳送。一般對話不讀取終端機歷史；請自行移除敏感資訊，自動遮蔽不是保證。
3. **需要執行動作**時，按「準備共用操作」。確認終端機正停在空白 POSIX shell 提示字元，檢查並在該分頁執行畫面提供的 Python 3 命令。命令會從當次 loopback 後端讀取本版本的固定助手原始碼，先以 SHA-256 核對完整內容才執行，原始碼亦可在操作區檢視。只有畫面配對碼按鈕解鎖且看到助手的隱藏輸入提示後，才貼上一次性配對碼；不要貼在 shell 提示字元。第一次配對限時兩分鐘，程式不代使用者貼上任何命令。
4. 輸入問題並要求 AI 提案，例如「列出正在執行的 Docker 容器」或「在目前目錄建立 demo」。先看終端名稱及完整參數，再核准或拒絕。確認後，命令會從同一個工作目錄執行並在原分頁顯示。結果只留在本機預覽，除非你再按「傳送已檢查的內容」。
5. 執行中可在終端機按鍵或按「停止／接手」。已經完成的動作（例如建立目錄）不會倒轉。每個配對只接受一批動作；切換分頁、身分、來源或連線會讓舊授權失效。

## 操作範圍

- 自動模式預設關閉。若勾選，僅允許一次、最多三項固定唯讀診斷：目前實際目錄、系統名稱／版本／架構、UTC 時間。這三項用直接 OS 查詢取得；顯示命令只是對應說明。
- 一律逐筆核准：列出目前目錄或其中一個直接子目錄；建立一個新直接子目錄（不覆寫）；列出目前或全部 Docker 容器、讀取一次用量、讀取指定容器最後 30 行日誌。名稱不得包含路徑或 shell 語法。建立資料夾是 WinkTerm 內建操作，直接在同一工作目錄呼叫作業系統，不會覆寫既有項目。列目錄和 Docker 則會真的以固定執行檔和參數在助手的工作目錄啟動子程序，不會建立第二個 shell。
- Docker 必須有可信的已安裝執行檔與本機 `/var/run/docker.sock`，不沿用遠端 Docker context 或 API 憑證。檔名、容器名或日誌可能含機密，請在傳給 AI 前檢查。執行有逾時與輸出上限。
- 不支援任意 shell、sudo、互動程式、管線或刪除檔案。AI 建議的文字不代表已執行。需要其他命令時，請自行確認並在終端機手動操作。

## 平台與信任邊界

只有你信任的終端機才適合配對：配對碼驗證一次性的授權，不是對遠端前景程式的身分證明。不要把配對碼交給別人或輸入另一個分頁。SSH 若要執行，需由操作者預設反向 SSH 連接埠，將遠端 loopback 接到桌面後端當次的 loopback port；本程式不會自動開隧道，也不應將桌面服務暴露在區域網路。缺少此轉送時只使用選取文字分析。原生 Windows PowerShell/ConPTY 不支援這個 POSIX 助手，同樣只能分析使用者檢查過的選取文字。

## Maintainer checks

Use `ci/web-ui.sh` and `ci/browser.sh` with disposable loopback fixtures, backend Cargo tests, and the real POSIX PTY acceptance scripts under `test/shared-pty-*`. Native macOS packaging additionally runs `ci/native-macos.sh`. No paid model invocation or production credentials are needed for the synthetic acceptance tests.

### Windows：沿用現有 Codex 登入

1. 在右側 Chat 選擇「Codex CLI」→「本機 Codex 終端機（沿用登入）」。選擇已連線的本機分頁，再按「將這個終端機移到這裡」。這只會移動同一個終端機，不會自動執行 Codex。
2. 在「如何沿用本機登入」填入**已存在、你信任的專案資料夾**，例如自己的 `WinkTerm-chat`。確認畫面顯示個人 `.codex` 目錄和官方執行檔後，按「複製啟動指令」，自行貼到 **CMD 提示字元**執行。不要貼進 SSH、密碼提示或已經執行的程式。
3. 只想檢查帳戶時，在指令末尾加上 ` login status` 再執行。這會讓官方 CLI 回報自己的登入狀態，不會送出模型提問。看到登入成功與實際完成一次對話是兩件事。
4. 在「隔離文字對話」點選網頁登入，開啟的是系統預設瀏覽器。它與本機原生模式是兩套不同的 CLI 工作階段。要使用哪個瀏覽器設定檔、是否要求重新登入，由瀏覽器及帳號服務決定；WinkTerm 不會搬移 Cookie。

### Right Chat: choose how to use Codex

On desktop/loopback Rust, select **Chat source → Codex CLI → Codex session
mode**. **Isolated text chat** stays the default: its private sign-in,
executable verification, pinned App Server protocol and tool-free boundary
do not change. The app does not import local tokens or CLI settings.

For the CLI’s **existing local account**, choose **Native Codex terminal**.
Select a connected, active **local** tab and click **Show this terminal here**.
WinkTerm moves the actual xterm view into the sidebar, keeping its PTY,
working shell, process, and socket. No command or old Chat transcript is
sent by switching modes. At a trusted local shell prompt, launch your
installed official CLI. On Windows, use the default **CMD** terminal. Review the detected executable and enter an **existing, trusted local project directory** (the panel suggests your existing `WinkTerm-chat` folder if found). Copy the command and run it yourself. It sets `CODEX_HOME` to your personal Codex directory in this terminal and supplies the project with `-C`; the isolated service and isolated chat do not inherit those settings. To check sign-in without sending a model request, append `login status` to the displayed command. No token or cookies are imported. On POSIX a verified executable path is shell-quoted; if using PATH, the invocation is `codex --sandbox read-only --ask-for-approval on-request`.
If the shell is running SSH, a password prompt, or another application,
return to the local shell first. Review prompts in Codex; its approval and
local configuration are distinct from WinkTerm’s structured-command approvals.
This is interactive Codex, **not** tool-free App Server conversation reuse.
Ctrl+C interrupts, and /quit exits Codex. Returning to the tab or closing
the sidebar only restores the view, never kills the terminal process.
Disconnecting or changing tabs releases the view; reattachment is explicit.
SSH tabs are not eligible for a local account. Windows uses the existing
ConPTY terminal without requiring the POSIX shared-actions helper.

[Official CLI reference](https://developers.openai.com/codex/cli/reference/)

### Windows Cursor Agent CLI
WinkTerm detects the official installer locations under
`%USERPROFILE%\AppData\Local\cursor-agent\agent.cmd` and
`cursor-agent.cmd` without executing them or reading any login files.
Choose **Chat source → Cursor CLI** and attach an active local terminal.
Review and run the displayed command at the default CMD prompt. It starts a child CMD with your existing Windows profile paths for the launcher only; it does not set personal HOME or AppData for the isolated backend.
The official CLI owns the login and approvals and decides whether an existing session is still valid. A safe detection requires both the installed launcher and normal desktop profile paths. Native terminal presentation
does not enable the isolated Windows Cursor backend adapter.
