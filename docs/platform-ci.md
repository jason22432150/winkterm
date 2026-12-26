# 平台 CI 與 macOS 測試包

GitHub 是原始碼來源。Linux x86_64 與 Windows x64 在 GitHub Actions 執行；macOS arm64 只在 Cursor Origin 的雲端 macOS Agent 打包，不使用 GitHub 的 Mac runner、開發者的 Mac 或 Linux 交叉編譯。

## Linux / Windows

從同一個 `main` 推送或面向 `main` 的 PR 觸發兩個 native workflows。兩者使用相同的事件 SHA；PR 的 `GITHUB_SHA` 是 GitHub 的測試合併版本，不是分支 HEAD。請在合併後以 `main` 的 SHA 對照 Origin。只有 Linux 提供額外的手動重跑入口。這些工作不發佈 Release 或部署。

Linux 保留五個階段：Rust 核心與 CLI、前端正式匯出、實際執行檔與離線測試、Chromium 共用終端機驗收、Debian 13 Tauri 打包。每個消費階段從完整的同版原始碼開始，使用前兩階段的二進位檔和前端產物。未簽署的 Linux 測試包不從公開 repo 上傳；Windows 的上傳開關不變。Origin 不再啟動第二份 Linux CI。

## macOS：在 Cursor 雲端 Mac 執行

1. 選定已通過 GitHub 兩個平台檢查的完整 `main` commit SHA。先比較 GitHub 與 Origin 的 `main` SHA；若不同，先用既有同步流程更新 Origin，不能改在舊版打包。
2. 在 Cursor Cloud Agents 選 `jhen/winkterm` 和已配置的 **macOS / Apple Silicon** 環境，指定完整 SHA。不選 Linux 或本機 Mac。所需工具參見 [native macOS 指南](../desktop-rust/README.md#separate-managed-macos-apple-silicon-build-runner)。
3. 要求 Agent 在乾淨的暫存 checkout 以以下指令執行，先將 `EXPECTED_SHA` 設為步驟 1 的完整 SHA：
   ```bash
   set -euo pipefail
   test "$(uname -s)/$(uname -m)" = Darwin/arm64
   test "$(git rev-parse HEAD)" = "${EXPECTED_SHA:?需要完整的 GitHub main SHA}"
   bash ci/native-macos.sh
   cd ci-out/macos
   shasum -a 256 -c winkterm-native-macos-arm64-test.dmg.sha256
   shasum -a 256 -c winkterm-native-macos-arm64-test.zip.sha256
   ```
4. 下載 Agent 的 DMG、ZIP 及兩個 checksum 檔，重新驗證，再以 commit SHA、Agent 連結及 checksum 報告。即使 Agent 回傳成功，若無法取回檔案，只能算建置完成，不能算交付。不要上傳 Release、簽署公證或自動安裝。
