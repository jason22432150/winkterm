# Skill Mention Picker Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 讓側邊欄 Chat / Craft / Ask 輸入 `@` 時跳出 skill 候選清單，插入 `@skill-name`，並讓 Agent 依 catalog 規則先呼叫 `read_skill`。

**Architecture:** 前端 helper 解析 `@` token 並依名稱前綴篩選；`AIPanel` 負責清單 UI 與插入。後端不新增 API。`render_catalog()` 與三個 agent 的 Skills 提示補上 `@name` 規則。送出內容仍是 textarea 原文。

**Tech Stack:** Python 3、FastAPI、既有 SkillStore、Next.js 16、React 19、axios、`node --test`。

## Global Constraints

- 入口：只做側邊欄 Chat、Craft、Ask。終端 `#` 輸入維持不變。
- 插入：選取後寫入 `@skill-name` 並加一個尾隨空白。送出內容就是 textarea 原文。
- 清單內容：只列出已啟用且有效的 skill，顯示 `name` 與 `description`。
- 提示：使用者訊息若含有對得上目錄名稱的 `@name`，先呼叫 `read_skill(name)`。
- 觸發：只有 `@` 出現在輸入開頭，或前一個字元是空白／換行時才打開清單。
- 篩選：只依 `name` 做不分大小寫的前綴比對。
- Chat WebSocket payload 維持 `{ type: "chat", content }`。
- 全形 `＠` 不觸發清單。
- Code comments and docstrings in English.
- Spec: `docs/superpowers/specs/2026-12-29-skill-mention-picker-design.md`.
- Do not commit unless the user explicitly asks.

---

## File map

| File | Responsibility |
|------|----------------|
| `backend/agent/skills.py` | Catalog 新增 `@name` 規則 |
| `backend/tests/test_skills_store.py` | Catalog 規則測試 |
| `backend/tests/test_ws_chat_skill_catalog.py` | Codex 側邊欄帶出同一句 |
| `backend/agent/prompts/chat.yaml` | Chat 英文 Skills 提示 |
| `backend/agent/prompts/chat.zh.yaml` | Chat 中文 Skills 提示 |
| `backend/agent/prompts/craft.yaml` | Craft 英文 Skills 提示 |
| `backend/agent/prompts/craft.zh.yaml` | Craft 中文 Skills 提示 |
| `backend/agent/prompts/terminal.yaml` | Terminal 英文 Skills 提示 |
| `backend/agent/prompts/terminal.zh.yaml` | Terminal 中文 Skills 提示 |
| `frontend/src/lib/skillMention.ts` | `@` token 解析、篩選、插入 |
| `frontend/scripts/test-skill-mention.cjs` | Helper 單元測試 |
| `frontend/src/components/AIPanel/index.tsx` | 清單開關、鍵盤、插入、載入 skills |
| `frontend/src/components/AIPanel/AIPanel.css` | 清單樣式 |

---

### Task 1: Catalog and prompt mention rule

**Files:**
- Modify: `backend/agent/skills.py:146-151`
- Modify: `backend/tests/test_skills_store.py`
- Modify: `backend/tests/test_ws_chat_skill_catalog.py:80-90`
- Modify: `backend/agent/prompts/chat.yaml:22-23`
- Modify: `backend/agent/prompts/chat.zh.yaml:22-23`
- Modify: `backend/agent/prompts/craft.yaml:44-45`
- Modify: `backend/agent/prompts/craft.zh.yaml:44-45`
- Modify: `backend/agent/prompts/terminal.yaml:26-27`
- Modify: `backend/agent/prompts/terminal.zh.yaml:24-25`

**Interfaces:**
- Consumes: existing `SkillStore.render_catalog() -> str`
- Produces: catalog text that includes  
  `If the user message contains @name matching a catalog entry, call read_skill(name) first.`  
  whenever at least one enabled valid skill exists. Empty catalog stays `""`.

- [ ] **Step 1: Write the failing tests**

Append to `backend/tests/test_skills_store.py`:

```python
MENTION_RULE = (
    "If the user message contains @name matching a catalog entry, "
    "call read_skill(name) first."
)


def test_catalog_includes_mention_rule(store: SkillStore) -> None:
    store.create_skill("nginx-502", VALID)
    catalog = store.render_catalog()
    assert MENTION_RULE in catalog
    assert "Use a skill when its description matches the task." in catalog
    assert "- nginx-502:" in catalog


def test_empty_catalog_omits_mention_rule(store: SkillStore) -> None:
    assert store.render_catalog() == ""
    store.create_skill("nginx-502", VALID)
    store.set_enabled("nginx-502", False)
    assert store.render_catalog() == ""
```

In `backend/tests/test_ws_chat_skill_catalog.py`, add this assertion inside `test_codex_sidebar_includes_catalog` after `assert CATALOG_LINE in captured[0]`:

```python
    assert (
        "If the user message contains @name matching a catalog entry, "
        "call read_skill(name) first."
    ) in captured[0]
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_skills_store.py::test_catalog_includes_mention_rule backend/tests/test_ws_chat_skill_catalog.py::test_codex_sidebar_includes_catalog -v`

Expected: FAIL because the mention rule is missing from `render_catalog()`.

- [ ] **Step 3: Update catalog rendering**

In `backend/agent/skills.py`, change the `render_catalog` return value to:

```python
        return (
            "\n\n<skills>\n"
            "Use a skill when its description matches the task. "
            "Call read_skill(name) before following it.\n"
            "If the user message contains @name matching a catalog entry, "
            "call read_skill(name) first.\n"
            f"{body}\n</skills>"
        )
```

- [ ] **Step 4: Update agent Skills prompts**

Replace the Skills section body in each file.

`backend/agent/prompts/chat.yaml`, `craft.yaml`, `terminal.yaml`:

```text
If a <skills> catalog is present, read a matching skill with read_skill(name) before following it. If the user message contains @name matching a catalog entry, call read_skill(name) first. Do not invent skill names.
```

`backend/agent/prompts/chat.zh.yaml`, `craft.zh.yaml`, `terminal.zh.yaml`:

```text
如果系统提示中有 <skills> 目录，先按 description 判断是否相关，再用 read_skill(name) 读取全文。如果用户消息含有与目录名称相符的 @name，先调用 read_skill(name)。不要编造 skill 名称。
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_skills_store.py backend/tests/test_ws_chat_skill_catalog.py backend/tests/test_read_skill_tool.py -q`

Expected: PASS

- [ ] **Step 6: Commit only if the user asks**

```bash
git add backend/agent/skills.py backend/tests/test_skills_store.py backend/tests/test_ws_chat_skill_catalog.py backend/agent/prompts/chat.yaml backend/agent/prompts/chat.zh.yaml backend/agent/prompts/craft.yaml backend/agent/prompts/craft.zh.yaml backend/agent/prompts/terminal.yaml backend/agent/prompts/terminal.zh.yaml
git commit -m "$(cat <<'EOF'
feat(agent): treat @skill mentions as read_skill requests

EOF
)"
```

---

### Task 2: Skill mention helper

**Files:**
- Create: `frontend/src/lib/skillMention.ts`
- Create: `frontend/scripts/test-skill-mention.cjs`

**Interfaces:**
- Consumes: none
- Produces:
  - `export type SkillMention = { start: number; end: number; query: string }`
  - `export type MentionSkill = { name: string; description: string; enabled: boolean; valid: boolean }`
  - `findSkillMention(text: string, caret: number): SkillMention | null`
  - `usableSkills(skills: MentionSkill[]): MentionSkill[]`
  - `filterSkillsByNamePrefix(skills: MentionSkill[], query: string): MentionSkill[]`
  - `insertSkillMention(text: string, mention: SkillMention, name: string): { text: string; caret: number }`

- [ ] **Step 1: Write the failing test**

Create `frontend/scripts/test-skill-mention.cjs`:

```javascript
const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const ts = require("typescript");
require.extensions[".ts"] = (m, file) =>
  m._compile(
    ts.transpileModule(fs.readFileSync(file, "utf8"), {
      compilerOptions: {
        module: ts.ModuleKind.CommonJS,
        target: ts.ScriptTarget.ES2017,
      },
    }).outputText,
    file,
  );
const {
  findSkillMention,
  usableSkills,
  filterSkillsByNamePrefix,
  insertSkillMention,
} = require("../src/lib/skillMention.ts");

const SKILLS = [
  { name: "nginx-502", description: "Diagnose nginx 502.", enabled: true, valid: true },
  { name: "disk-full", description: "Check disk usage.", enabled: true, valid: true },
  { name: "disabled-one", description: "Hidden.", enabled: false, valid: true },
  { name: "broken", description: "Invalid.", enabled: true, valid: false },
];

test("opens at start of input", () => {
  assert.deepEqual(findSkillMention("@ng", 3), { start: 0, end: 3, query: "ng" });
});

test("opens after whitespace", () => {
  assert.deepEqual(findSkillMention("use @di", 7), { start: 4, end: 7, query: "di" });
});

test("opens after newline", () => {
  assert.deepEqual(findSkillMention("use\n@n", 6), { start: 4, end: 6, query: "n" });
});

test("ignores user@host", () => {
  assert.equal(findSkillMention("user@host", 9), null);
});

test("ignores fullwidth at-sign", () => {
  assert.equal(findSkillMention("＠ng", 3), null);
});

test("empty query after @ still opens", () => {
  assert.deepEqual(findSkillMention("@", 1), { start: 0, end: 1, query: "" });
});

test("usableSkills keeps enabled valid skills only", () => {
  assert.deepEqual(
    usableSkills(SKILLS).map((item) => item.name),
    ["nginx-502", "disk-full"],
  );
});

test("filters by case-insensitive name prefix", () => {
  assert.deepEqual(
    filterSkillsByNamePrefix(usableSkills(SKILLS), "NG").map((item) => item.name),
    ["nginx-502"],
  );
});

test("returns no match for unknown prefix", () => {
  assert.deepEqual(filterSkillsByNamePrefix(usableSkills(SKILLS), "zzz"), []);
});

test("inserts mention with trailing space", () => {
  const mention = findSkillMention("please @ng now", 10);
  assert.deepEqual(insertSkillMention("please @ng now", mention, "nginx-502"), {
    text: "please @nginx-502  now",
    caret: 18,
  });
});

test("keeps text after the caret when inserting", () => {
  const mention = findSkillMention("@幫我檢查設定", 1);
  assert.deepEqual(mention, { start: 0, end: 1, query: "" });
  assert.deepEqual(insertSkillMention("@幫我檢查設定", mention, "nginx-502"), {
    text: "@nginx-502 幫我檢查設定",
    caret: 11,
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cd frontend && node --test scripts/test-skill-mention.cjs`

Expected: FAIL with cannot find module `../src/lib/skillMention.ts`

- [ ] **Step 3: Write the helper**

Create `frontend/src/lib/skillMention.ts`:

```typescript
export type SkillMention = {
  start: number;
  end: number;
  query: string;
};

export type MentionSkill = {
  name: string;
  description: string;
  enabled: boolean;
  valid: boolean;
};

function isTokenBreak(char: string | undefined): boolean {
  return char === undefined || /\s/.test(char);
}

/** Find the @mention token that contains the caret, or null when @ is not a trigger. */
export function findSkillMention(text: string, caret: number): SkillMention | null {
  if (caret < 0 || caret > text.length) return null;

  let start = caret;
  while (start > 0 && !isTokenBreak(text[start - 1])) start -= 1;
  if (text[start] !== "@") return null;
  if (start > 0 && !isTokenBreak(text[start - 1])) return null;
  if (caret < start + 1) return null;

  return { start, end: caret, query: text.slice(start + 1, caret) };
}

export function usableSkills(skills: MentionSkill[]): MentionSkill[] {
  return skills.filter((skill) => skill.enabled && skill.valid);
}

export function filterSkillsByNamePrefix(
  skills: MentionSkill[],
  query: string,
): MentionSkill[] {
  const needle = query.toLowerCase();
  return skills.filter((skill) => skill.name.toLowerCase().startsWith(needle));
}

export function insertSkillMention(
  text: string,
  mention: SkillMention,
  name: string,
): { text: string; caret: number } {
  const inserted = `@${name} `;
  return {
    text: text.slice(0, mention.start) + inserted + text.slice(mention.end),
    caret: mention.start + inserted.length,
  };
}
```

- [ ] **Step 4: Run test to verify it passes**

Run: `cd frontend && node --test scripts/test-skill-mention.cjs`

Expected: PASS, 11 tests

- [ ] **Step 5: Commit only if the user asks**

```bash
git add frontend/src/lib/skillMention.ts frontend/scripts/test-skill-mention.cjs
git commit -m "$(cat <<'EOF'
feat(frontend): parse sidebar @skill mention tokens

EOF
)"
```

---

### Task 3: Sidebar mention picker UI

**Files:**
- Modify: `frontend/src/components/AIPanel/index.tsx`
- Modify: `frontend/src/components/AIPanel/AIPanel.css`

**Interfaces:**
- Consumes:
  - `findSkillMention`, `usableSkills`, `filterSkillsByNamePrefix`, `insertSkillMention`, `MentionSkill`, `SkillMention` from `@/lib/skillMention`
  - `GET /api/settings/skills` → `{ skills: MentionSkill[] }`
  - existing `shouldIgnoreEnterForIme`, `isComposingRef`, `handleSubmit`
- Produces: sidebar picker that inserts `@skill-name ` and never changes the chat WebSocket payload

- [ ] **Step 1: Add picker state, refs, and loader**

In `frontend/src/components/AIPanel/index.tsx`, add:

```typescript
import {
  filterSkillsByNamePrefix,
  findSkillMention,
  insertSkillMention,
  usableSkills,
  type MentionSkill,
  type SkillMention,
} from "@/lib/skillMention";
```

Inside `AIPanel`, add state and refs next to `isComposingRef`:

```typescript
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const mentionMenuRef = useRef<HTMLDivElement>(null);
  const mentionRequestRef = useRef(0);
  const [mention, setMention] = useState<SkillMention | null>(null);
  const [mentionSkills, setMentionSkills] = useState<MentionSkill[]>([]);
  const [mentionIndex, setMentionIndex] = useState(0);
```

Add helpers inside `AIPanel`:

```typescript
  const mentionMatches = mention
    ? filterSkillsByNamePrefix(mentionSkills, mention.query)
    : [];
  const mentionOpen = mention !== null && mentionMatches.length > 0;

  const closeMention = () => {
    mentionRequestRef.current += 1;
    setMention(null);
    setMentionSkills([]);
    setMentionIndex(0);
  };

  const loadMentionSkills = async () => {
    const requestId = mentionRequestRef.current + 1;
    mentionRequestRef.current = requestId;
    try {
      const res = await axios.get("/api/settings/skills");
      if (requestId !== mentionRequestRef.current) return;
      const skills = usableSkills(Array.isArray(res.data.skills) ? res.data.skills : []);
      setMentionSkills(skills);
      setMentionIndex(0);
    } catch {
      if (requestId !== mentionRequestRef.current) return;
      closeMention();
    }
  };

  const syncMention = (text: string, caret: number) => {
    if (isComposingRef.current) {
      closeMention();
      return;
    }
    const next = findSkillMention(text, caret);
    if (!next) {
      closeMention();
      return;
    }
    const opening = mention === null;
    setMention(next);
    if (opening) {
      void loadMentionSkills();
    }
  };

  const applyMention = (name: string) => {
    if (!mention) return;
    const next = insertSkillMention(input, mention, name);
    setInput(next.text);
    closeMention();
    requestAnimationFrame(() => {
      const el = inputRef.current;
      if (!el) return;
      el.focus();
      el.setSelectionRange(next.caret, next.caret);
    });
  };
```

Reset highlight when matches change:

```typescript
  useEffect(() => {
    setMentionIndex(0);
  }, [mention?.query, mentionSkills]);
```

Extend the existing outside-click effect so a click outside `mentionMenuRef` and the textarea closes the list:

```typescript
      if (
        mentionMenuRef.current
        && !mentionMenuRef.current.contains(e.target as Node)
        && inputRef.current
        && !inputRef.current.contains(e.target as Node)
      ) {
        closeMention();
      }
```

Keep `closeMention` stable enough for that effect; if the linter requires it, wrap `closeMention` in `useCallback` with an empty dependency list because it only uses refs and setters.

- [ ] **Step 2: Wire textarea events and render the list**

Replace the textarea block with:

```tsx
          <textarea
            ref={inputRef}
            className="ai-input"
            value={input}
            onChange={(e) => {
              const value = e.target.value;
              setInput(value);
              syncMention(value, e.target.selectionStart ?? value.length);
            }}
            onClick={(e) => {
              const el = e.currentTarget;
              syncMention(el.value, el.selectionStart ?? el.value.length);
            }}
            onKeyUp={(e) => {
              if (e.key === "ArrowLeft" || e.key === "ArrowRight" || e.key === "Home" || e.key === "End") {
                const el = e.currentTarget;
                syncMention(el.value, el.selectionStart ?? el.value.length);
              }
            }}
            onCompositionStart={() => {
              isComposingRef.current = true;
              closeMention();
            }}
            onCompositionEnd={(e) => {
              isComposingRef.current = false;
              const el = e.currentTarget;
              syncMention(el.value, el.selectionStart ?? el.value.length);
            }}
            onKeyDown={(e) => {
              if (mentionOpen) {
                if (e.key === "ArrowDown") {
                  e.preventDefault();
                  setMentionIndex((index) => (index + 1) % mentionMatches.length);
                  return;
                }
                if (e.key === "ArrowUp") {
                  e.preventDefault();
                  setMentionIndex((index) => (index - 1 + mentionMatches.length) % mentionMatches.length);
                  return;
                }
                if (e.key === "Escape") {
                  e.preventDefault();
                  closeMention();
                  return;
                }
                if ((e.key === "Enter" && !e.shiftKey) || e.key === "Tab") {
                  if (shouldIgnoreEnterForIme(e, isComposingRef)) return;
                  e.preventDefault();
                  applyMention(mentionMatches[mentionIndex].name);
                  return;
                }
              }
              if (e.key === "Enter" && !e.shiftKey) {
                if (shouldIgnoreEnterForIme(e, isComposingRef)) return;
                e.preventDefault();
                handleSubmit(e);
              }
            }}
            placeholder={isConnected ? t("ai.placeholder") : t("ai.waitingConnection")}
            disabled={!isConnected}
            rows={1}
          />
```

Make `.ai-input-area` the positioning context and render the list above the textarea. Immediately inside `<div className="ai-input-area">`, before the form:

```tsx
        {mentionOpen && (
          <div className="ai-skill-mention" ref={mentionMenuRef} role="listbox">
            {mentionMatches.map((skill, index) => (
              <button
                key={skill.name}
                type="button"
                role="option"
                aria-selected={index === mentionIndex}
                className={`ai-skill-mention-item ${index === mentionIndex ? "active" : ""}`}
                onMouseDown={(e) => {
                  e.preventDefault();
                  applyMention(skill.name);
                }}
              >
                <span className="ai-skill-mention-name">{skill.name}</span>
                <span className="ai-skill-mention-desc">{skill.description}</span>
              </button>
            ))}
          </div>
        )}
```

Use `onMouseDown` + `preventDefault` so the textarea does not blur before insertion.

Also close the mention list at the start of `handleSubmit`:

```typescript
    closeMention();
```

- [ ] **Step 3: Add CSS**

Append to `frontend/src/components/AIPanel/AIPanel.css`:

```css
.ai-input-area {
  position: relative;
}

.ai-skill-mention {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 100%;
  margin-bottom: 4px;
  background: var(--bg-primary);
  border: 1px solid var(--border-default);
  border-radius: var(--radius-md);
  padding: 4px;
  max-height: 220px;
  overflow-y: auto;
  box-shadow: var(--shadow-lg);
  z-index: 110;
}

.ai-skill-mention-item {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
  width: 100%;
  padding: 6px 8px;
  border: none;
  border-radius: var(--radius-sm, 6px);
  background: transparent;
  color: var(--fg-primary);
  text-align: left;
  cursor: pointer;
}

.ai-skill-mention-item.active,
.ai-skill-mention-item:hover {
  background: var(--bg-hover);
}

.ai-skill-mention-name {
  font-size: 12px;
  font-weight: 600;
}

.ai-skill-mention-desc {
  font-size: 11px;
  color: var(--fg-muted);
}
```

`.ai-input-area` already exists. Merge `position: relative;` into the existing rule instead of duplicating the selector.

- [ ] **Step 4: Typecheck and lint the frontend**

Run:

```bash
cd frontend && npm run typecheck && npm run lint && node --test scripts/test-skill-mention.cjs
```

Expected: typecheck PASS, lint 0 errors, helper tests PASS.

- [ ] **Step 5: Commit only if the user asks**

```bash
git add frontend/src/components/AIPanel/index.tsx frontend/src/components/AIPanel/AIPanel.css
git commit -m "$(cat <<'EOF'
feat(frontend): add sidebar @skill mention picker

EOF
)"
```

---

### Task 4: Runtime verification

**Files:**
- Modify: none unless verification finds a defect
- Test: browser against `http://localhost:3000`

**Interfaces:**
- Consumes: Task 1 catalog rule, Task 2 helper, Task 3 picker
- Produces: verified Chat / Craft / Ask mention flow

- [ ] **Step 1: Confirm backend and frontend are running**

Run:

```bash
curl -s http://localhost:8000/api/agent/handshake
curl -s -o /dev/null -w "%{http_code}" http://localhost:3000
```

Expected: handshake JSON with a token, frontend HTTP `200`. If either is down, start them with the repository's existing backend and frontend development commands.

- [ ] **Step 2: Create one enabled skill for the picker**

Use Settings → Agent Behavior, or:

```bash
curl -s -X POST http://localhost:8000/api/settings/skills \
  -H 'Content-Type: application/json' \
  -d '{"name":"nginx-502","content":"---\nname: nginx-502\ndescription: Diagnose nginx 502.\n---\n\nCheck nginx -t first.\n"}'
```

Expected: payload with `"name":"nginx-502"`, `"enabled":true`, `"valid":true`.

- [ ] **Step 3: Verify picker behavior in the Cursor browser**

Open `http://localhost:3000`, then:

1. Open the AI sidebar.
2. In Chat, type `@` and confirm the list shows `nginx-502` and `Diagnose nginx 502.`
3. Type `ng` and confirm only matching names remain.
4. Press Enter and confirm the textarea becomes `@nginx-502 `.
5. Repeat steps 2-4 in Craft and Ask.
6. Type `user@host` and confirm the list does not open.
7. Disable `nginx-502` in Settings, type `@` again, and confirm the list does not show it.

- [ ] **Step 4: Verify the agent reads the mentioned skill**

Re-enable `nginx-502`. In Chat send:

```text
@nginx-502 what should I check first?
```

Expected: the conversation shows a `read_skill` tool call for `nginx-502`, and the answer uses the skill body such as `nginx -t`.

- [ ] **Step 5: Clean up the verification skill**

```bash
curl -s -X DELETE http://localhost:8000/api/settings/skills/nginx-502
```

Expected: `{"success": true}` and `GET /api/settings/skills` no longer lists `nginx-502`.

- [ ] **Step 6: Commit only if the user asks**

No commit unless verification required a code fix and the user asks to commit that fix.

---

## Self-review notes

- Spec interaction, architecture, catalog text, error handling, testing, and out-of-scope items each map to Task 1-4.
- No TBD / TODO placeholders.
- Helper names are consistent: `findSkillMention`, `usableSkills`, `filterSkillsByNamePrefix`, `insertSkillMention`.
