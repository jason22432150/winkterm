# 三個獨立 pnpm 專案遷移設計

日期：2026-12-30  
狀態：已核准

## 背景

WinkTerm 的 JavaScript 部分目前是三個互不相依的 npm 專案：`frontend`、`cli`、`scripts`。沒有根目錄 `package.json`，也沒有 workspaces。`frontend/package.json` 以 `packageManager: npm@11.21.3` 鎖定 npm，因此直接執行 `pnpm run dev` 會得到 `ERR_PNPM_OTHER_PM_EXPECTED`。

開發流程、Docker、CI、桌面打包與文件都綁在 `package-lock.json` 與 `npm ci` / `npm run`。

## 目標

把 `frontend`、`cli`、`scripts` 各自改成獨立 pnpm 專案，一次切乾淨：

- 刪除三份 `package-lock.json`
- 提交三份 `pnpm-lock.yaml`
- Docker、CI、打包腳本、測試與現行文件全部改用 pnpm
- 本機可直接跑 `pnpm install` 與 `pnpm run dev`，不再需要 `pnpm with current`

## 非目標

- 不做 repo 根目錄 pnpm workspace。
- 不改已發佈 CLI 的使用者安裝方式：`npx winkterm`、`npm install -g winkterm` 維持不變。
- 不回溯改寫舊的 superpowers plan、report、brief。
- 不順便升級 Next.js、React 或其他依賴版本。
- 不把 Python 後端改成其他工具鏈；後端仍用既有 venv / uv 流程。

## 架構

三個目錄繼續各自安裝、各自擁有 lockfile：

| 目錄 | lockfile | 用途 |
|------|----------|------|
| `frontend/` | `frontend/pnpm-lock.yaml` | 主介面、Docker、CI、桌面打包 |
| `cli/` | `cli/pnpm-lock.yaml` | 從 repo 開發 CLI |
| `scripts/` | `scripts/pnpm-lock.yaml` | README 錄影與截圖 |

`frontend/vendor/no-telemetry` 仍是 frontend 的本機依賴，不是第四個專案。

三份 `package.json` 都設定：

```json
"packageManager": "pnpm@12.31.0"
```

`frontend` 保留 `engines.node`，移除 `engines.npm`。

## 設定細節

### frontend scripts

- `predev`、`prebuild`、`prebuild:desktop` 改為 `node scripts/check-toolchain.mjs`，不再呼叫 `npm run`。
- `build:android`、`android:apk` 改為呼叫 `pnpm run build`。
- `frontend/scripts/build-desktop.sh` 改為 `pnpm run build`。
- `frontend/scripts/smoke-visual-mode.mjs` 的錯誤提示改為 pnpm 指令。

### pnpm-workspace.yaml

`frontend/pnpm-workspace.yaml` 即使不是 monorepo 也保留，因為 pnpm 12 用它承載 `allowBuilds` 與 `overrides`。

- `@scarf/scarf` override 以這個檔為準，指向 `link:./vendor/no-telemetry`。
- `package.json` 的 npm `overrides` 移除，避免兩套來源。
- 目前 `allowBuilds` 的 `set this to true or false` 佔位值必須改成明確布林值。實作時依安裝結果決定：Next.js / sharp 需要的 native build 設 `true`，純 postinstall telemetry 或可省略的腳本設 `false`。
- 本機 `pnpm install` 依 `allowBuilds` 執行已核准的 lifecycle scripts。Docker / CI 的 frontend 安裝使用 `--ignore-scripts`，對齊現行 npm 行為。

### gitignore

刪除 `.gitignore` 裡的 `frontend/pnpm-lock.yaml`，讓三份 pnpm lockfile 都能提交。繼續忽略 `node_modules/`。

## 安裝與建置

本機：

```bash
cd frontend && pnpm install && pnpm run dev
cd cli && pnpm install
cd scripts && pnpm install
```

CI、Docker、桌面打包使用 `pnpm ci`。frontend 的 Docker / CI / 桌面打包安裝加上 `--ignore-scripts`。

Docker 維持 `FROM node:26.15.1-alpine AS frontend-builder`，在該 stage 啟用 `pnpm@12.31.0`。複製 `package.json`、`pnpm-lock.yaml`、`pnpm-workspace.yaml` 與 `vendor/no-telemetry` 後再安裝。

GitHub Actions `security-build.yml`：

- 安裝並啟用同一版 pnpm
- cache 改指向 `frontend/pnpm-lock.yaml`
- `npm ci` 改為 pnpm 可重現安裝
- `npm audit --omit=dev` 改為對應的 `pnpm audit` 正式依賴檢查
- `npm test` / `npm run lint` / `npm run build:desktop` / `npm run typecheck` 改為 pnpm

`build/build.bat` 與 `scripts/test-all.ps1` 同步改成 pnpm。`test-all.ps1` 啟動前端開發伺服器時不再呼叫 `npm.cmd`。

## 測試

`frontend/scripts/test-build-toolchain.cjs` 不再讀 `package-lock.json`。改為確認：

- `package.json` 仍釘住 Next.js `16.5.3`、React / React DOM `19.3.1`
- `pnpm-lock.yaml` 存在，且 lock 到上述版本
- `packageManager` 為 `pnpm@12.31.0`
- Android scripts 改為 `pnpm run build`

遷移後至少執行：

- `frontend`：`pnpm install`、`pnpm test`、`pnpm run lint`、`pnpm run typecheck`、`pnpm run build`
- `cli`、`scripts`：各自 `pnpm install`
- Docker frontend stage 可建置
- repo 內開發與建置路徑不再依賴 `package-lock.json`

## 文件

更新現行開發文件中的安裝與執行指令：

- `README.md`
- `README.zh-CN.md`
- `CONTRIBUTING.md`
- `AGENTS.md`
- `CLAUDE.md`
- `cli/README.md` 的「From the repo (development)」段

`cli/README.md` 裡給最終使用者的 `npx` / `npm install -g` 說明保留。

## 成功條件

- 在 `frontend` 執行 `pnpm run dev` 不再出現 `ERR_PNPM_OTHER_PM_EXPECTED`。
- 三個專案都能用各自的 `pnpm-lock.yaml` 重現安裝。
- Docker 與 CI 不再讀取 `package-lock.json`。
- 已發佈 CLI 的使用者安裝說明不變。
