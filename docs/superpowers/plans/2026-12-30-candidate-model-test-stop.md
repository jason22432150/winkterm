# 候選模型測試停止按鈕 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在設定頁候選模型區塊加入停止按鈕，測試中可立刻中止目前請求並停止後續排隊，被中止模型回到「未測」。

**Architecture:** 把 abort 判斷、批次停止後的狀態還原抽到 `frontend/src/lib/candidateModelTest.ts`。SettingsPanel 用獨立的 `candidateAbortRef` 保存 AbortController，候選模型 `fetch` 帶上 signal。串流連線測試繼續使用既有 `streamAbortRef`，兩套停止互不干擾。

**Tech Stack:** Next.js 16.5.3、React 19.3.1、既有 `node --test` 前端測試。

## Global Constraints

- 規格：`docs/superpowers/specs/2026-12-30-candidate-model-test-stop-design.md`
- 立刻中止目前這一筆，並停止後續排隊。
- 被中止且原本為「測試中」的模型回到「未測」，清掉該列錯誤。
- 已完成的可用/失敗結果保留。
- `AbortError` 不標成「失敗」。
- 非 abort 失敗仍標成「失敗」並顯示原本錯誤。
- 停止按鈕只在任一候選模型為「測試中」時顯示，放在「測試勾選」旁。
- 測試中時「測試勾選」與各列「測試」維持停用。
- 停止文案沿用 `settings.streamTestStop`（停止 / Stop / Arrêter）。
- 離開設定頁時 abort 候選模型測試。
- 不改後端 `stream-test` 斷線取消。
- 不做瀏覽器驗證，只跑自動測試。
- 程式碼註解用英文；文件用繁體中文。
- 未經使用者確認不得 commit。

## File Structure

- Create: `frontend/src/lib/candidateModelTest.ts` — abort 判斷、測試中狀態還原、批次是否繼續。
- Create: `frontend/scripts/test-candidate-model-test.cjs` — helper 單元測試。
- Modify: `frontend/src/components/SettingsPanel/index.tsx` — AbortController、停止按鈕、fetch signal、unmount abort。

---

### Task 1: 候選模型測試 helper 與單元測試

**Files:**
- Create: `frontend/src/lib/candidateModelTest.ts`
- Create: `frontend/scripts/test-candidate-model-test.cjs`

**Interfaces:**
- Consumes: 無
- Produces:
  - `export type CandidateTestStatus = "unknown" | "testing" | "ok" | "failed"`
  - `export type CandidateTestModel = { id: string; status: CandidateTestStatus; error?: string }`
  - `export function isAbortError(error: unknown): boolean`
  - `export function restoreAbortedCandidateModels<T extends CandidateTestModel>(models: T[]): T[]`
  - `export function shouldContinueCandidateBatch(signal: AbortSignal | null | undefined): boolean`

- [ ] **Step 1: Write the failing test**

Create `frontend/scripts/test-candidate-model-test.cjs`:

```js
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const ts = require('typescript');
require.extensions['.ts'] = (m, file) => m._compile(ts.transpileModule(fs.readFileSync(file, 'utf8'), {compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2017}}).outputText,file);
const {
  isAbortError,
  restoreAbortedCandidateModels,
  shouldContinueCandidateBatch,
} = require('../src/lib/candidateModelTest.ts');

test('isAbortError accepts DOMException and Error named AbortError', () => {
  const abort = new Error('The operation was aborted');
  abort.name = 'AbortError';
  assert.equal(isAbortError(abort), true);
  assert.equal(isAbortError(new Error('model failed')), false);
  assert.equal(isAbortError('AbortError'), false);
});

test('restoreAbortedCandidateModels resets testing rows and keeps finished results', () => {
  const restored = restoreAbortedCandidateModels([
    { id: 'ok-model', status: 'ok', error: '' },
    { id: 'failed-model', status: 'failed', error: 'boom' },
    { id: 'testing-model', status: 'testing', error: 'stale' },
    { id: 'unknown-model', status: 'unknown' },
  ]);
  assert.deepEqual(restored, [
    { id: 'ok-model', status: 'ok', error: '' },
    { id: 'failed-model', status: 'failed', error: 'boom' },
    { id: 'testing-model', status: 'unknown', error: '' },
    { id: 'unknown-model', status: 'unknown' },
  ]);
});

test('shouldContinueCandidateBatch stops after abort and continues otherwise', () => {
  const controller = new AbortController();
  assert.equal(shouldContinueCandidateBatch(controller.signal), true);
  controller.abort();
  assert.equal(shouldContinueCandidateBatch(controller.signal), false);
  assert.equal(shouldContinueCandidateBatch(null), true);
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:

```bash
cd frontend && node --test scripts/test-candidate-model-test.cjs
```

Expected: FAIL because `frontend/src/lib/candidateModelTest.ts` does not exist.

- [ ] **Step 3: Write minimal implementation**

Create `frontend/src/lib/candidateModelTest.ts`:

```ts
export type CandidateTestStatus = "unknown" | "testing" | "ok" | "failed";

export type CandidateTestModel = {
  id: string;
  status: CandidateTestStatus;
  error?: string;
};

export function isAbortError(error: unknown): boolean {
  return Boolean(
    error
    && typeof error === "object"
    && "name" in error
    && (error as { name?: string }).name === "AbortError",
  );
}

export function restoreAbortedCandidateModels<T extends CandidateTestModel>(models: T[]): T[] {
  return models.map((model) => (
    model.status === "testing"
      ? { ...model, status: "unknown", error: "" }
      : model
  ));
}

export function shouldContinueCandidateBatch(signal: AbortSignal | null | undefined): boolean {
  return !signal?.aborted;
}
```

- [ ] **Step 4: Run test to verify it passes**

Run:

```bash
cd frontend && node --test scripts/test-candidate-model-test.cjs
```

Expected: PASS, 3 tests.

- [ ] **Step 5: Commit**

未經使用者確認不得 commit。若使用者要求 commit，訊息使用：

```text
feat: settings - 抽出候選模型測試停止 helper
```

---

### Task 2: SettingsPanel 接上停止按鈕與 abort

**Files:**
- Modify: `frontend/src/components/SettingsPanel/index.tsx`
- Test: `frontend/scripts/test-candidate-model-test.cjs`

**Interfaces:**
- Consumes: `isAbortError`, `restoreAbortedCandidateModels`, `shouldContinueCandidateBatch` from Task 1
- Produces: 候選模型測試期間可按「停止」；abort 後測試中列回到 `unknown`

- [ ] **Step 1: Write the failing source assertion**

Append to `frontend/scripts/test-candidate-model-test.cjs`:

```js
test('SettingsPanel wires candidate-model stop to AbortController', () => {
  const source = fs.readFileSync(require('node:path').join(__dirname, '../src/components/SettingsPanel/index.tsx'), 'utf8');
  assert.match(source, /candidateAbortRef/);
  assert.match(source, /handleStopCandidateTests/);
  assert.match(source, /settings\.streamTestStop/);
  assert.match(source, /signal:\s*controller\.signal/);
  assert.match(source, /restoreAbortedCandidateModels/);
  assert.match(source, /shouldContinueCandidateBatch/);
  assert.match(source, /isAbortError/);
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:

```bash
cd frontend && node --test scripts/test-candidate-model-test.cjs
```

Expected: FAIL because SettingsPanel does not yet contain `candidateAbortRef`.

- [ ] **Step 3: Write minimal implementation**

In `frontend/src/components/SettingsPanel/index.tsx`:

1. Add import:

```ts
import {
  isAbortError,
  restoreAbortedCandidateModels,
  shouldContinueCandidateBatch,
} from "@/lib/candidateModelTest";
```

2. Next to `streamAbortRef`, add:

```ts
const candidateAbortRef = useRef<AbortController | null>(null);
```

3. Extend the existing unmount effect:

```ts
  useEffect(() => {
    return () => {
      streamAbortRef.current?.abort();
      candidateAbortRef.current?.abort();
    };
  }, []);
```

4. Change `testModelAvailability` to accept a signal and pass it to fetch:

```ts
  const testModelAvailability = async (modelId: string, signal?: AbortSignal) => {
    const baseUrl = getApiBaseUrl() || (typeof window !== "undefined" ? window.location.origin : "");
    const headers: Record<string, string> = { "Content-Type": "application/json" };
    const accessKey = getAccessKey();
    if (accessKey) headers["X-Access-Key"] = accessKey;

    const resp = await fetch(`${baseUrl}/api/models/stream-test`, {
      method: "POST",
      headers,
      body: JSON.stringify({
        base_url: settings.base_url,
        api_key: settings.api_key,
        api_format: settings.api_format,
        model: modelId,
      }),
      signal,
    });
```

Keep the rest of `testModelAvailability` unchanged. After `reader.read()`, if `signal?.aborted`, throw an `AbortError`:

```ts
      const { done: streamDone, value } = await reader.read();
      if (signal?.aborted) {
        const abortError = new Error("The operation was aborted");
        abortError.name = "AbortError";
        throw abortError;
      }
```

5. Replace candidate test handlers:

```ts
  const beginCandidateTestController = () => {
    candidateAbortRef.current?.abort();
    const controller = new AbortController();
    candidateAbortRef.current = controller;
    return controller;
  };

  const finishCandidateTestController = (controller: AbortController) => {
    if (candidateAbortRef.current === controller) {
      candidateAbortRef.current = null;
    }
  };

  const handleStopCandidateTests = () => {
    candidateAbortRef.current?.abort();
    candidateAbortRef.current = null;
    setCandidateModels((prev) => restoreAbortedCandidateModels(prev));
  };

  const handleTestCandidate = async (id: string) => {
    const controller = beginCandidateTestController();
    setCandidateModels(prev => prev.map(m => (
      m.id === id ? { ...m, status: "testing", error: "" } : m
    )));
    try {
      await testModelAvailability(id, controller.signal);
      if (!shouldContinueCandidateBatch(controller.signal)) {
        setCandidateModels((prev) => restoreAbortedCandidateModels(prev));
        return;
      }
      setCandidateModels(prev => prev.map(m => (
        m.id === id ? { ...m, status: "ok", error: "" } : m
      )));
    } catch (e: unknown) {
      if (isAbortError(e) || !shouldContinueCandidateBatch(controller.signal)) {
        setCandidateModels((prev) => restoreAbortedCandidateModels(prev));
        return;
      }
      setCandidateModels(prev => prev.map(m => (
        m.id === id ? { ...m, status: "failed", error: (e as Error).message } : m
      )));
    } finally {
      finishCandidateTestController(controller);
    }
  };

  const handleTestCandidates = async () => {
    const controller = beginCandidateTestController();
    try {
      for (const model of candidateModels.filter(m => m.selected)) {
        if (!shouldContinueCandidateBatch(controller.signal)) break;
        setCandidateModels(prev => prev.map(m => (
          m.id === model.id ? { ...m, status: "testing", error: "" } : m
        )));
        try {
          await testModelAvailability(model.id, controller.signal);
          if (!shouldContinueCandidateBatch(controller.signal)) {
            setCandidateModels((prev) => restoreAbortedCandidateModels(prev));
            break;
          }
          setCandidateModels(prev => prev.map(m => (
            m.id === model.id ? { ...m, status: "ok", error: "" } : m
          )));
        } catch (e: unknown) {
          if (isAbortError(e) || !shouldContinueCandidateBatch(controller.signal)) {
            setCandidateModels((prev) => restoreAbortedCandidateModels(prev));
            break;
          }
          setCandidateModels(prev => prev.map(m => (
            m.id === model.id ? { ...m, status: "failed", error: (e as Error).message } : m
          )));
        }
      }
    } finally {
      finishCandidateTestController(controller);
    }
  };
```

`handleTestCandidates` must not call `handleTestCandidate`, otherwise each row would abort the shared batch controller.

6. In the candidate actions row, after the「測試勾選」button, add:

```tsx
            {candidateModels.some(m => m.status === "testing") && (
              <button
                className="settings-btn settings-btn-secondary"
                onClick={handleStopCandidateTests}
              >
                {t("settings.streamTestStop")}
              </button>
            )}
```

Keep existing disable rules:

```tsx
disabled={candidateModels.some(m => m.status === "testing") || !candidateModels.some(m => m.selected)}
```

and per-row:

```tsx
disabled={m.status === "testing"}
```

Also disable per-row test while any candidate is testing, so a single-row click cannot abort a batch unexpectedly:

```tsx
disabled={candidateModels.some(item => item.status === "testing")}
```

- [ ] **Step 4: Run tests to verify they pass**

Run:

```bash
cd frontend && npm test
```

Expected: PASS, including the new candidate-model tests and existing scripts.

Then run:

```bash
cd frontend && npm run lint && npm run typecheck
```

Expected: lint has no new errors; typecheck passes.

- [ ] **Step 5: Commit**

未經使用者確認不得 commit。若使用者要求 commit，訊息使用：

```text
feat: settings - 候選模型測試可停止並還原未測狀態
```

---

## Spec coverage

- 停止按鈕與顯示條件：Task 2
- AbortController、signal、批次中止、單列測試、unmount abort：Task 2
- 測試中回到未測、保留已完成結果：Task 1 + Task 2
- AbortError 不標失敗、其他失敗維持失敗：Task 1 + Task 2
- 自動測試、不做瀏覽器驗證：Task 1 + Task 2
- 不改後端：無後端 task
