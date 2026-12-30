# 三個獨立 pnpm 專案遷移 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把 `frontend`、`cli`、`scripts` 各自改成獨立 pnpm 專案，刪除 npm lockfile，並讓 Docker、CI、打包與現行文件全部改用 pnpm。

**Architecture:** 三個目錄維持各自安裝、各自擁有 `pnpm-lock.yaml`，不做根目錄 workspace。`frontend/package.json` 的 `packageManager` 改為 `pnpm@12.31.0`，`frontend/pnpm-workspace.yaml` 只承載 `allowBuilds` 與 `@scarf/scarf` override。CI / Docker / 桌面打包用 `pnpm ci --ignore-scripts`；本機開發用 `pnpm install`。

**Tech Stack:** pnpm 12.31.0、Node.js 26.15.1、既有 Next.js 16.5.3 / React 19.3.1、`node --test`。

## Global Constraints

- 規格：`docs/superpowers/specs/2026-12-30-pnpm-migration-design.md`
- 三份 `package.json` 都設定 `"packageManager": "pnpm@12.31.0"`。
- 刪除 `frontend/package-lock.json`、`cli/package-lock.json`、`scripts/package-lock.json`。
- 提交 `frontend/pnpm-lock.yaml`、`cli/pnpm-lock.yaml`、`scripts/pnpm-lock.yaml`。
- 不做 repo 根目錄 pnpm workspace。
- 不升級 Next.js、React 或其他依賴版本。Next.js 維持 `16.5.3`，React / React DOM 維持 `19.3.1`。
- 已發佈 CLI 的使用者安裝方式維持 `npx winkterm`、`npm install -g winkterm`。
- 不回溯改寫舊的 superpowers plan、report、brief。
- Docker frontend stage 維持 `FROM node:26.15.1-alpine AS frontend-builder`。
- frontend 的 Docker / CI / 桌面打包安裝使用 `pnpm ci --ignore-scripts`。
- 程式碼註解用英文；文件用繁體中文。`README.md` 維持英文。
- 未經使用者確認不得 commit。
- 現有本機 `frontend/pnpm-lock.yaml` 已過期，缺少 `border-beam`、`metal-fx` 等依賴，必須依目前 `frontend/package.json` 重新產生。

## File Structure

- Modify: `frontend/scripts/test-build-toolchain.cjs` — 改讀 pnpm lockfile 與 `packageManager`。
- Modify: `frontend/package.json` — pnpm pin、scripts、拿掉 npm engines / overrides。
- Modify: `frontend/pnpm-workspace.yaml` — 明確 `allowBuilds` 與 scarf override。
- Create: `frontend/pnpm-lock.yaml` — 依目前依賴重新產生並提交。
- Delete: `frontend/package-lock.json`
- Modify: `.gitignore` — 不再忽略 `frontend/pnpm-lock.yaml`。
- Modify: `cli/package.json`、`scripts/package.json` — 加上 pnpm pin。
- Create: `cli/pnpm-lock.yaml`、`scripts/pnpm-lock.yaml`
- Delete: `cli/package-lock.json`、`scripts/package-lock.json`
- Modify: `Dockerfile`、`.github/workflows/security-build.yml`、`build/build.bat`、`frontend/scripts/build-desktop.sh`、`frontend/scripts/smoke-visual-mode.mjs`、`scripts/test-all.ps1`
- Modify: `README.md`、`README.zh-CN.md`、`CONTRIBUTING.md`、`AGENTS.md`、`CLAUDE.md`、`cli/README.md`

---

### Task 1: 先改 toolchain 測試，讓它要求 pnpm

**Files:**
- Modify: `frontend/scripts/test-build-toolchain.cjs`
- Test: `frontend/scripts/test-build-toolchain.cjs`

**Interfaces:**
- Consumes: 目前仍是 npm 的 `frontend/package.json` 與 `frontend/package-lock.json`
- Produces: 測試改為要求 `packageManager === "pnpm@12.31.0"`、存在 `frontend/pnpm-lock.yaml`、Android scripts 使用 `pnpm run build`

- [ ] **Step 1: 把測試改成 pnpm 斷言**

把 `frontend/scripts/test-build-toolchain.cjs` 整份換成：

```javascript
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(__dirname,'../..');
const pkg = require('../package.json');
const lockPath = path.join(__dirname,'../pnpm-lock.yaml');
test('Next.js and React are pinned to supported patched versions', () => {
  const lock = fs.readFileSync(lockPath,'utf8');
  assert.equal(pkg.dependencies.next,'16.5.3');
  assert.equal(pkg.dependencies.react,'19.3.1');
  assert.equal(pkg.dependencies['react-dom'],'19.3.1');
  assert.match(lock,/^      next:\n        specifier: 16\.5\.3\n        version: 16\.5\.3/m);
  assert.match(lock,/^      react:\n        specifier: 19\.3\.1\n        version: 19\.3\.1/m);
  assert.match(lock,/^      react-dom:\n        specifier: 19\.3\.1\n        version: 19\.3\.1/m);
});
test('local and Docker builds agree on patched Node and pnpm', () => {
  assert.equal(fs.readFileSync(path.join(root,'.nvmrc'),'utf8').trim(),'26.15.1');
  assert.match(fs.readFileSync(path.join(root,'Dockerfile'),'utf8'),/^FROM node:26\.15\.1-alpine AS frontend-builder/m);
  assert.equal(pkg.engines.node,'>=26.15.1 <27');
  assert.equal(pkg.packageManager,'pnpm@12.31.0');
  assert.equal(pkg.engines.npm,undefined);
});
test('desktop, Android and ordinary builds retain existing Webpack configuration', () => {
  assert.match(pkg.scripts.build,/next build --webpack/);
  assert.match(pkg.scripts.dev,/next dev --webpack/);
  assert.match(pkg.scripts['build:android'],/pnpm run build/);
  assert.match(pkg.scripts['android:apk'],/pnpm run build/);
  assert.match(fs.readFileSync(path.join(root,'frontend/scripts/build-desktop.mjs'),'utf8'),/"build", "--webpack"/);
});
```

- [ ] **Step 2: 跑測試，確認它失敗**

Run:

```bash
cd frontend && node --test scripts/test-build-toolchain.cjs
```

Expected: FAIL。`packageManager` 仍是 `npm@11.21.3`，Android scripts 仍是 `npm run build`。若本機已有舊的 `pnpm-lock.yaml`，lockfile 版本斷言也可能因內容過期而失敗。

- [ ] **Step 3: Commit**

只有在使用者明確要求時才 commit。建議訊息：

```text
test: frontend - 將 toolchain 測試改為要求 pnpm lockfile
```

---

### Task 2: 把 frontend 改成獨立 pnpm 專案

**Files:**
- Modify: `frontend/package.json`
- Modify: `frontend/pnpm-workspace.yaml`
- Modify: `.gitignore`
- Create: `frontend/pnpm-lock.yaml`
- Delete: `frontend/package-lock.json`
- Test: `frontend/scripts/test-build-toolchain.cjs`

**Interfaces:**
- Consumes: Task 1 的 pnpm 斷言
- Produces: 可提交的 `frontend/pnpm-lock.yaml`；`pnpm run dev` 不再需要 `pnpm with current`

- [ ] **Step 1: 更新 `frontend/package.json` scripts 與 pin**

把 scripts 與結尾設定改成：

```json
  "scripts": {
    "dev": "next dev --webpack",
    "build": "next build --webpack",
    "build:desktop": "node scripts/build-desktop.mjs",
    "build:android": "pnpm run build && cap sync android",
    "android:apk": "pnpm run build && cap sync android && cd android && gradlew.bat assembleDebug",
    "start": "next start",
    "lint": "eslint src",
    "gen:api": "orval",
    "test": "node --test scripts/test-*.cjs",
    "typecheck": "tsc --noEmit",
    "test:visual-smoke": "node scripts/smoke-visual-mode.mjs",
    "check:toolchain": "node scripts/check-toolchain.mjs",
    "predev": "node scripts/check-toolchain.mjs",
    "prebuild": "node scripts/check-toolchain.mjs",
    "prebuild:desktop": "node scripts/check-toolchain.mjs"
  },
```

```json
  "engines": {
    "node": ">=26.15.1 <27"
  },
  "packageManager": "pnpm@12.31.0"
```

刪除整個 `"overrides"` 區塊。dependencies / devDependencies 版本一字不改。

- [ ] **Step 2: 寫入可用的 `frontend/pnpm-workspace.yaml`**

```yaml
allowBuilds:
  core-js: false
  esbuild: true
  sharp: true

overrides:
  '@scarf/scarf': 'link:./vendor/no-telemetry'
```

`sharp` 與 `esbuild` 需要 native build。`core-js` 的 postinstall 可省略。若 `pnpm install` 另外點名其他 ignored builds，只把 Next.js / native binary 需要的套件改成 `true`，其餘維持 `false`，並把最終值留在這個檔。

- [ ] **Step 3: 讓 git 追蹤 frontend pnpm lockfile**

從 `.gitignore` 刪這一行：

```
frontend/pnpm-lock.yaml
```

- [ ] **Step 4: 重新產生 frontend lockfile 並安裝**

舊的本機 `frontend/pnpm-lock.yaml` 缺少 `border-beam`、`bot-avatars`、`distortion-waves`、`metal-fx`、`thinking-orbs`，不可直接提交。

Run:

```bash
cd frontend
rm -rf node_modules pnpm-lock.yaml
pnpm install
```

Expected: 成功結束，沒有 `ERR_PNPM_OTHER_PM_EXPECTED`，也沒有未處理的 `ERR_PNPM_IGNORED_BUILDS`。產生新的 `frontend/pnpm-lock.yaml`，且內容含 `border-beam` 與 `metal-fx`。

- [ ] **Step 5: 刪除 npm lockfile**

```bash
rm frontend/package-lock.json
```

- [ ] **Step 6: 跑 toolchain 測試與 frontend test**

```bash
cd frontend
node --test scripts/test-build-toolchain.cjs
pnpm test
```

Expected: toolchain 測試 PASS。`pnpm test` 其餘既有測試也 PASS。

- [ ] **Step 7: Commit**

只有在使用者明確要求時才 commit。建議訊息：

```text
feat: frontend - 改用 pnpm 管理依賴並提交 pnpm-lock.yaml
```

---

### Task 3: 把 cli 與 scripts 改成獨立 pnpm 專案

**Files:**
- Modify: `cli/package.json`
- Modify: `scripts/package.json`
- Create: `cli/pnpm-lock.yaml`
- Create: `scripts/pnpm-lock.yaml`
- Delete: `cli/package-lock.json`
- Delete: `scripts/package-lock.json`

**Interfaces:**
- Consumes: Task 2 已固定的 pnpm 版本 `12.31.0`
- Produces: `cli` 與 `scripts` 各自可用 `pnpm install` 重現安裝

- [ ] **Step 1: 替 cli 加上 packageManager**

在 `cli/package.json` 的 `"license"` 前新增：

```json
  "packageManager": "pnpm@12.31.0",
```

不要改 `engines.node`，也不要改 dependencies。

- [ ] **Step 2: 替 scripts 加上 packageManager**

在 `scripts/package.json` 的 `"dependencies"` 前新增：

```json
  "packageManager": "pnpm@12.31.0",
```

- [ ] **Step 3: 產生兩份 lockfile**

```bash
cd cli
rm -rf node_modules pnpm-lock.yaml
pnpm install
cd ../scripts
rm -rf node_modules pnpm-lock.yaml
pnpm install
```

Expected: 兩個目錄都成功，並各自出現 `pnpm-lock.yaml`。

- [ ] **Step 4: 刪除 npm lockfile**

```bash
rm cli/package-lock.json scripts/package-lock.json
```

- [ ] **Step 5: 確認 CLI 仍可執行**

```bash
cd cli
pnpm exec node bin/winkterm.js help
```

Expected: 印出 CLI help，exit code 0。

- [ ] **Step 6: Commit**

只有在使用者明確要求時才 commit。建議訊息：

```text
feat: cli - 將 cli 與 scripts 改為獨立 pnpm 專案
```

---

### Task 4: 更新 Docker、CI、打包與測試腳本

**Files:**
- Modify: `Dockerfile:1-15`
- Modify: `.github/workflows/security-build.yml`
- Modify: `build/build.bat:20-31`
- Modify: `frontend/scripts/build-desktop.sh:17`
- Modify: `frontend/scripts/smoke-visual-mode.mjs:4`
- Modify: `scripts/test-all.ps1`

**Interfaces:**
- Consumes: Task 2 的 `frontend/pnpm-lock.yaml` 與 `frontend/pnpm-workspace.yaml`；Task 3 的 `scripts/pnpm-lock.yaml`
- Produces: Docker / CI / Windows 打包 / `test-all.ps1` 全部改走 pnpm

- [ ] **Step 1: 改 Dockerfile frontend stage**

把 frontend builder 換成：

```dockerfile
# Stage 1: Build frontend
FROM node:26.15.1-alpine AS frontend-builder

WORKDIR /frontend
RUN corepack enable && corepack prepare pnpm@12.31.0 --activate
COPY frontend/package.json frontend/pnpm-lock.yaml frontend/pnpm-workspace.yaml ./
COPY frontend/vendor/no-telemetry/ ./vendor/no-telemetry/
# Install lockfile-pinned native SWC binaries, without lifecycle scripts.
# Static export uses images.unoptimized — Next does not need sharp at build time.
RUN pnpm ci --ignore-scripts

COPY frontend/ .
ENV NEXT_TELEMETRY_DISABLED=1
RUN pnpm run build
```

若 Alpine 映像沒有可用的 Corepack，改成 `RUN npm install -g pnpm@12.31.0`，仍須得到 `pnpm --version` = `12.31.0`。

- [ ] **Step 2: 改 GitHub Actions**

把 `.github/workflows/security-build.yml` 的 Node / install / audit / test 步驟改成：

```yaml
      - uses: actions/checkout@v7.0.1
      - uses: pnpm/action-setup@v4
        with:
          version: 12.31.0
      - uses: actions/setup-node@v7.2.0
        with:
          node-version-file: .nvmrc
          cache: pnpm
          cache-dependency-path: frontend/pnpm-lock.yaml
      - uses: actions/setup-python@v7.1.0
        with:
          python-version: '3.12'
      - name: Check Node and install locked frontend packages
        working-directory: frontend
        run: |
          node --version
          pnpm --version
          pnpm ci --ignore-scripts
      - name: Production dependency security gate
        working-directory: frontend
        run: pnpm audit --prod
      - name: Frontend tests, lint, static desktop build and typecheck
        working-directory: frontend
        run: |
          pnpm test
          pnpm run lint
          pnpm run build:desktop
          pnpm run typecheck
```

- [ ] **Step 3: 改 Windows 桌面打包**

`build/build.bat` 這一段：

```bat
echo Installing locked npm dependencies...
call npm ci --ignore-scripts --include=optional --no-audit --no-fund
if errorlevel 1 exit /b 1
call npm run build:desktop
```

改成：

```bat
echo Installing locked pnpm dependencies...
call pnpm ci --ignore-scripts
if errorlevel 1 exit /b 1
call pnpm run build:desktop
```

- [ ] **Step 4: 改 desktop shell 與 smoke 提示**

`frontend/scripts/build-desktop.sh` 最後一行改成：

```bash
pnpm run build
```

`frontend/scripts/smoke-visual-mode.mjs` 第 4 行改成：

```javascript
if(!fs.existsSync(path.join(out,"index.html"))) throw Error("Run pnpm run build:desktop first");
```

- [ ] **Step 5: 改 `scripts/test-all.ps1`**

把 frontend / scripts 相關呼叫改成：

```powershell
  Run "Frontend lint" { pnpm run lint }

  Run "Frontend production build" { pnpm run build }

  Run "Frontend typecheck" { pnpm exec tsc --noEmit }
```

```powershell
      Run "Install scripts dependencies" { pnpm install --frozen-lockfile }
```

```powershell
    $frontendProcess = Start-Process -FilePath pnpm.cmd -ArgumentList @("run", "dev", "--", "--port", "$FrontendPort") -WorkingDirectory $frontend -RedirectStandardOutput $frontendOut -RedirectStandardError $frontendErr -PassThru -WindowStyle Hidden
```

- [ ] **Step 6: 驗證 frontend 建置指令**

```bash
cd frontend
pnpm test
pnpm run lint
pnpm run typecheck
pnpm run build
```

Expected: test / typecheck / build 成功。lint 允許既有 warnings，不可新增 error。

- [ ] **Step 7: 驗證 Docker frontend stage**

```bash
docker build --target frontend-builder -t winkterm-frontend-verification .
```

Expected: image 建置成功。這一步需要 Docker 可用；若本機沒有 Docker，記錄未驗證，不要假裝成功。

- [ ] **Step 8: Commit**

只有在使用者明確要求時才 commit。建議訊息：

```text
build: toolchain - 將 Docker、CI 與打包腳本改為 pnpm
```

---

### Task 5: 更新現行文件

**Files:**
- Modify: `README.md`
- Modify: `README.zh-CN.md`
- Modify: `CONTRIBUTING.md`
- Modify: `AGENTS.md`
- Modify: `CLAUDE.md`
- Modify: `cli/README.md`

**Interfaces:**
- Consumes: Task 2–4 已落地的 pnpm 指令
- Produces: 現行開發文件不再叫人用 npm 安裝這三個專案

- [ ] **Step 1: 更新 README 開發段**

`README.md` Prerequisites 增加一行：`- pnpm 12.31.0`。

Frontend 段改成：

```bash
cd frontend
pnpm install
pnpm run dev
```

README media 段改成：

```bash
cd scripts && pnpm install
```

API Types 段改成：

```bash
cd frontend
pnpm run gen:api
```

`README.zh-CN.md` 做同樣替換，指令本身維持英文。

- [ ] **Step 2: 更新 CONTRIBUTING.md**

Prerequisites 改為 Node.js 26.15.1，並加上 pnpm 12.31.0。

Frontend 段改成：

```bash
cd frontend
pnpm install
pnpm run dev
```

lockfile 說明改成：

```markdown
If you change `frontend/package.json` or any frontend dependency, commit the
updated `frontend/pnpm-lock.yaml` in the same change. Before pushing, verify
the Docker install path locally:

```bash
cd frontend
pnpm ci --ignore-scripts
```

The Docker image and test-server deploy use this install path, so lockfile drift
will break online deployment even when a local `pnpm install` appears healthy.
```

Lint 段改成 `pnpm run lint`。把過期的 Node.js 20+ 與 `npx npm@10.8.2` 說明一併拿掉。

- [ ] **Step 3: 更新 AGENTS.md 與 CLAUDE.md**

Frontend 開發指令改成：

```bash
cd frontend
pnpm ci --ignore-scripts
pnpm run dev
pnpm run build
pnpm run lint
pnpm run gen:api
```

lockfile 規則改成提交 `frontend/pnpm-lock.yaml`，並用下面指令驗證 Docker 安裝路徑：

```bash
cd frontend
pnpm ci --ignore-scripts
```

`AGENTS.md` 裡「Always commit the matching `frontend/package-lock.json`」整段改成 pnpm lockfile。臨時 puppeteer 安裝可維持 `npm install puppeteer-core`，因為那是 repo 外的暫存目錄，不在這次三個專案範圍內。

- [ ] **Step 4: 更新 cli/README.md 開發段**

只改「From the repo (development)」：

```bash
cd cli
pnpm install
node bin/winkterm.js help
# optional: pnpm link --global
```

保留這段：

```bash
npx winkterm help
npm install -g winkterm
```

- [ ] **Step 5: 搜尋殘留的開發用 npm lockfile 指令**

```bash
rg -n "package-lock.json|npm ci|npm install|npm run" README.md README.zh-CN.md CONTRIBUTING.md AGENTS.md CLAUDE.md Dockerfile build/build.bat scripts/test-all.ps1 .github/workflows/security-build.yml frontend/package.json frontend/scripts
```

Expected: 現行開發 / 建置路徑不再出現 frontend / cli / scripts 的 `package-lock.json`、`npm ci`、`npm run`。允許留下：

- `cli/README.md` 給最終使用者的 `npx` / `npm install -g`
- 文件或註解裡示範「在終端執行 npm install」這類一般 shell 例子
- 舊的 `docs/superpowers/plans/`、`.superpowers/sdd/`

- [ ] **Step 6: Commit**

只有在使用者明確要求時才 commit。建議訊息：

```text
docs: toolchain - 將開發與建置文件改為 pnpm
```

---

### Task 6: 總驗證

**Files:**
- Test: `frontend/scripts/test-build-toolchain.cjs`
- Test: `frontend/package.json`
- Test: `cli/package.json`
- Test: `scripts/package.json`

**Interfaces:**
- Consumes: Task 1–5 的全部產物
- Produces: 可重現的 pnpm 安裝與前端建置證據

- [ ] **Step 1: 三個專案都能 frozen 安裝**

```bash
cd frontend && pnpm ci --ignore-scripts
cd ../cli && pnpm ci
cd ../scripts && pnpm ci
```

Expected: 三個指令都 exit 0。

- [ ] **Step 2: frontend 品質門檻**

```bash
cd frontend
pnpm test
pnpm run lint
pnpm run typecheck
pnpm run build
```

Expected: test / typecheck / build 成功。lint 0 errors。

- [ ] **Step 3: 確認 npm lockfile 已不在開發路徑**

```bash
test ! -f frontend/package-lock.json
test ! -f cli/package-lock.json
test ! -f scripts/package-lock.json
test -f frontend/pnpm-lock.yaml
test -f cli/pnpm-lock.yaml
test -f scripts/pnpm-lock.yaml
cd frontend && pnpm run check:toolchain && pnpm run dev --help
```

Expected: 三份 npm lockfile 不存在，三份 pnpm lockfile 存在。`pnpm run dev --help` 不再出現 `ERR_PNPM_OTHER_PM_EXPECTED`。不要在這個步驟長時間佔住 3000 port；看完 help 就停。

- [ ] **Step 4: 回報未驗證項**

若 Docker 或 Windows `build/build.bat` / `scripts/test-all.ps1` 無法在目前環境執行，在完成說明裡列出未跑的指令，不要標成已通過。
