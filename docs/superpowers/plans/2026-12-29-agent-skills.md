# Agent Skills Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let WinkTerm built-in agents use user-managed `SKILL.md` files from Settings → Agent Behavior.

**Architecture:** One backend `SkillStore` owns discovery, validation, and enablement under `~/.winkterm/skills/`. The system prompt injects an enabled catalog every turn. `read_skill(name)` loads one `SKILL.md`. Settings APIs and the Agent Behavior UI read and write the same store.

**Tech Stack:** Python 3.12, FastAPI, LangChain `@tool`, PyYAML, Next.js 16, React 19, existing SettingsPanel.

## Global Constraints

- Runtime: WinkTerm built-in agents, not external Cursor / Codex / Claude Code configs.
- Agents: `terminal`, `chat`, and `craft`. Ask mode reuses `craft`.
- Format: Cursor / Claude compatible `SKILL.md` with YAML frontmatter.
- Loading: inject a catalog of `name` + `description` every turn; load full text only through `read_skill`.
- Storage: user directory only, `~/.winkterm/skills/`.
- Folder name must equal frontmatter `name`.
- `name` must match `^[a-z0-9]+(?:-[a-z0-9]+)*$`.
- `SKILL.md` must contain YAML frontmatter with non-empty `name` and `description`.
- Extra files in the skill folder are ignored in v1.
- PUT cannot rename a skill.
- Code comments and docstrings in English.
- User-facing copy in `zh`, `zh-TW`, `en`, and `fr`.
- Do not rebuild agent graphs on every skill save.
- Spec: `docs/superpowers/specs/2026-12-29-agent-skills-design.md`.

---

## File map

| File | Responsibility |
|------|----------------|
| `backend/agent/skills.py` | Discover, validate, enable, read, write, delete skills |
| `backend/agent/tools/skills.py` | `read_skill` tool |
| `backend/tests/test_skills_store.py` | Store unit tests |
| `backend/tests/test_skills_api.py` | Settings API tests |
| `backend/tests/test_read_skill_tool.py` | Tool + catalog tests |
| `backend/api/routes.py` | `/api/settings/skills*` |
| `backend/agent/core/builder.py` | Inject `<skills>` catalog |
| `backend/agent/tools/__init__.py` | Register `read_skill` |
| `backend/agent/registry/agents.yaml` | Attach `read_skill` to all three agents |
| `backend/agent/prompts/*.yaml` | Tell each agent to use the catalog |
| `frontend/src/components/SettingsPanel/index.tsx` | Skills list and editor |
| `frontend/src/lib/i18n.tsx` | zh / en / fr strings |
| `frontend/src/lib/zh-TW.json` | Traditional Chinese strings |

---

### Task 1: SkillStore

**Files:**
- Create: `backend/agent/skills.py`
- Test: `backend/tests/test_skills_store.py`

**Interfaces:**
- Consumes: `backend.config._CONFIG_DIR`, `backend.config._ensure_config_dir`
- Produces:
  - `SKILL_NAME_RE`
  - `class SkillRecord` with `name: str`, `description: str`, `enabled: bool`, `valid: bool`, `error: str`, `content: str`
  - `class SkillStore` with `list_skills() -> list[SkillRecord]`, `get_skill(name: str) -> SkillRecord`, `create_skill(name: str, content: str) -> SkillRecord`, `update_skill(name: str, content: str) -> SkillRecord`, `set_enabled(name: str, enabled: bool) -> SkillRecord`, `delete_skill(name: str) -> None`, `read_enabled_skill(name: str) -> str`, `render_catalog() -> str`
  - `get_skill_store() -> SkillStore`

- [ ] **Step 1: Write the failing tests**

Create `backend/tests/test_skills_store.py`:

```python
from __future__ import annotations

from pathlib import Path

import pytest

from backend.agent.skills import SkillStore


VALID = """---
name: nginx-502
description: Diagnose nginx 502 by checking config and logs.
---

1. Check nginx -t
"""


@pytest.fixture
def store(tmp_path: Path) -> SkillStore:
    return SkillStore(root=tmp_path / "skills", state_file=tmp_path / "skills.json")


def test_create_and_list_valid_skill(store: SkillStore) -> None:
    created = store.create_skill("nginx-502", VALID)
    assert created.valid is True
    assert created.enabled is True
    listed = store.list_skills()
    assert [item.name for item in listed] == ["nginx-502"]
    assert listed[0].description.startswith("Diagnose nginx 502")


def test_reject_invalid_name(store: SkillStore) -> None:
    with pytest.raises(ValueError, match="invalid skill name"):
        store.create_skill("../etc", VALID)


def test_reject_frontmatter_name_mismatch(store: SkillStore) -> None:
    with pytest.raises(ValueError, match="must equal"):
        store.create_skill("other-name", VALID)


def test_disabled_skill_omitted_from_catalog(store: SkillStore) -> None:
    store.create_skill("nginx-502", VALID)
    store.set_enabled("nginx-502", False)
    assert store.render_catalog() == ""
    with pytest.raises(ValueError, match="disabled"):
        store.read_enabled_skill("nginx-502")


def test_invalid_manual_folder_is_listed_but_ignored(store: SkillStore) -> None:
    folder = store.root / "broken"
    folder.mkdir(parents=True)
    (folder / "SKILL.md").write_text("# no frontmatter\n", encoding="utf-8")
    listed = store.list_skills()
    assert listed[0].name == "broken"
    assert listed[0].valid is False
    assert store.render_catalog() == ""


def test_missing_state_file_enables_valid_skills(store: SkillStore) -> None:
    store.create_skill("nginx-502", VALID)
    store.state_file.unlink()
    assert store.list_skills()[0].enabled is True
    assert "nginx-502" in store.render_catalog()
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_skills_store.py -v`

Expected: FAIL with `ModuleNotFoundError: No module named 'backend.agent.skills'`

- [ ] **Step 3: Write minimal implementation**

Create `backend/agent/skills.py`:

```python
"""User skill discovery, validation, and enablement under ~/.winkterm/skills/."""

from __future__ import annotations

import json
import re
import shutil
from dataclasses import dataclass
from pathlib import Path

import yaml

from backend.config import _CONFIG_DIR, _ensure_config_dir

SKILL_NAME_RE = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
_FRONTMATTER_RE = re.compile(r"^---\s*\n(.*?)\n---\s*\n?(.*)$", re.DOTALL)


@dataclass
class SkillRecord:
    name: str
    description: str
    enabled: bool
    valid: bool
    error: str
    content: str


class SkillStore:
    def __init__(self, root: Path | None = None, state_file: Path | None = None) -> None:
        self.root = root or (_CONFIG_DIR / "skills")
        self.state_file = state_file or (_CONFIG_DIR / "skills.json")

    def list_skills(self) -> list[SkillRecord]:
        if not self.root.exists():
            return []
        records = [self._read_folder(path) for path in sorted(self.root.iterdir()) if path.is_dir()]
        return records

    def get_skill(self, name: str) -> SkillRecord:
        self._validate_name(name)
        folder = self.root / name
        if not folder.is_dir():
            raise FileNotFoundError(name)
        return self._read_folder(folder)

    def create_skill(self, name: str, content: str) -> SkillRecord:
        self._validate_name(name)
        folder = self.root / name
        if folder.exists():
            raise ValueError(f"skill already exists: {name}")
        self._validate_content(name, content)
        _ensure_config_dir()
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "SKILL.md").write_text(content, encoding="utf-8")
        enabled = self._load_enabled()
        enabled[name] = True
        self._save_enabled(enabled)
        return self.get_skill(name)

    def update_skill(self, name: str, content: str) -> SkillRecord:
        self._validate_name(name)
        folder = self.root / name
        if not folder.is_dir():
            raise FileNotFoundError(name)
        self._validate_content(name, content)
        (folder / "SKILL.md").write_text(content, encoding="utf-8")
        return self.get_skill(name)

    def set_enabled(self, name: str, enabled: bool) -> SkillRecord:
        record = self.get_skill(name)
        if not record.valid:
            raise ValueError(record.error or "invalid skill")
        state = self._load_enabled()
        state[name] = enabled
        self._save_enabled(state)
        return self.get_skill(name)

    def delete_skill(self, name: str) -> None:
        self._validate_name(name)
        folder = self.root / name
        if folder.is_dir():
            shutil.rmtree(folder)
        state = self._load_enabled()
        if name in state:
            del state[name]
            self._save_enabled(state)

    def read_enabled_skill(self, name: str) -> str:
        record = self.get_skill(name)
        if not record.valid:
            raise ValueError(record.error or "invalid skill")
        if not record.enabled:
            raise ValueError(f"skill disabled: {name}")
        return record.content

    def render_catalog(self) -> str:
        lines = [
            f"- {item.name}: {item.description}"
            for item in self.list_skills()
            if item.valid and item.enabled
        ]
        if not lines:
            return ""
        body = "\n".join(lines)
        return (
            "\n\n<skills>\n"
            "Use a skill when its description matches the task. "
            "Call read_skill(name) before following it.\n"
            f"{body}\n</skills>"
        )

    def _read_folder(self, folder: Path) -> SkillRecord:
        name = folder.name
        skill_file = folder / "SKILL.md"
        content = skill_file.read_text(encoding="utf-8") if skill_file.exists() else ""
        enabled_map = self._load_enabled()
        enabled = enabled_map.get(name, True)
        try:
            self._validate_name(name)
            meta = self._validate_content(name, content)
            return SkillRecord(name, str(meta["description"]).strip(), enabled, True, "", content)
        except ValueError as exc:
            return SkillRecord(name, "", False, False, str(exc), content)

    def _validate_name(self, name: str) -> None:
        if not SKILL_NAME_RE.fullmatch(name or ""):
            raise ValueError(f"invalid skill name: {name}")

    def _validate_content(self, name: str, content: str) -> dict:
        match = _FRONTMATTER_RE.match(content or "")
        if not match:
            raise ValueError("SKILL.md must start with YAML frontmatter")
        meta = yaml.safe_load(match.group(1)) or {}
        if not isinstance(meta, dict):
            raise ValueError("frontmatter must be a mapping")
        skill_name = str(meta.get("name") or "").strip()
        description = str(meta.get("description") or "").strip()
        if not skill_name or not description:
            raise ValueError("frontmatter requires non-empty name and description")
        if skill_name != name:
            raise ValueError("frontmatter name must equal folder name")
        return meta

    def _load_enabled(self) -> dict[str, bool]:
        if not self.state_file.exists():
            return {}
        try:
            data = json.loads(self.state_file.read_text(encoding="utf-8"))
        except json.JSONDecodeError:
            return {}
        enabled = data.get("enabled", {})
        return enabled if isinstance(enabled, dict) else {}

    def _save_enabled(self, enabled: dict[str, bool]) -> None:
        _ensure_config_dir()
        self.state_file.write_text(
            json.dumps({"enabled": enabled}, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )


_STORE: SkillStore | None = None


def get_skill_store() -> SkillStore:
    global _STORE
    if _STORE is None:
        _STORE = SkillStore()
    return _STORE
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_skills_store.py -v`

Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add backend/agent/skills.py backend/tests/test_skills_store.py
git commit -m "$(cat <<'EOF'
feat(agent): add SkillStore for user SKILL.md files

EOF
)"
```

Only commit if the user has asked for commits.

---

### Task 2: `read_skill` tool and catalog injection

**Files:**
- Create: `backend/agent/tools/skills.py`
- Create: `backend/tests/test_read_skill_tool.py`
- Modify: `backend/agent/tools/__init__.py`
- Modify: `backend/agent/core/builder.py:157-158`

**Interfaces:**
- Consumes: `get_skill_store()`, `SkillStore.read_enabled_skill()`, `SkillStore.render_catalog()`
- Produces: `read_skill(name: str) -> str`, `SKILL_TOOLS`, catalog appended in `_llm_call`

- [ ] **Step 1: Write the failing tests**

Create `backend/tests/test_read_skill_tool.py`:

```python
from __future__ import annotations

from pathlib import Path

import pytest

from backend.agent.skills import SkillStore
from backend.agent.tools import skills as skills_tool


VALID = """---
name: nginx-502
description: Diagnose nginx 502.
---

Check nginx -t first.
"""


@pytest.fixture
def store(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> SkillStore:
    skill_store = SkillStore(root=tmp_path / "skills", state_file=tmp_path / "skills.json")
    skill_store.create_skill("nginx-502", VALID)
    monkeypatch.setattr(skills_tool, "get_skill_store", lambda: skill_store)
    return skill_store


def test_read_skill_returns_full_markdown(store: SkillStore) -> None:
    result = skills_tool.read_skill.func("nginx-502")
    assert "Check nginx -t first." in result


def test_read_skill_rejects_path(store: SkillStore) -> None:
    result = skills_tool.read_skill.func("../nginx-502")
    assert "invalid skill name" in result


def test_read_skill_disabled(store: SkillStore) -> None:
    store.set_enabled("nginx-502", False)
    result = skills_tool.read_skill.func("nginx-502")
    assert "disabled" in result
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_read_skill_tool.py -v`

Expected: FAIL with import error for `backend.agent.tools.skills`

- [ ] **Step 3: Write minimal implementation**

Create `backend/agent/tools/skills.py`:

```python
"""Skill loading tools for built-in agents."""

from __future__ import annotations

from langchain_core.tools import tool

from backend.agent.skills import get_skill_store


def _truncate(value: str, limit: int = 4000) -> str:
    if len(value) > limit:
        return value[:limit] + f"...(truncated, original length {len(value)})"
    return value


@tool
def read_skill(name: str) -> str:
    """Read one enabled skill's full SKILL.md by name.

    Call this after the catalog description matches the current task.
    Pass the skill name only, never a filesystem path.
    """
    try:
        return _truncate(get_skill_store().read_enabled_skill(name))
    except (ValueError, FileNotFoundError) as exc:
        return str(exc)


SKILL_TOOLS = [read_skill]
SKILL_TOOLS_BY_NAME = {t.name: t for t in SKILL_TOOLS}
```

Update `backend/agent/tools/__init__.py`:

```python
from backend.agent.tools.skills import SKILL_TOOLS, SKILL_TOOLS_BY_NAME

TOOL_MODULES = {
    "terminal": TERMINAL_TOOLS,
    "terminal_legacy": LEGACY_TERMINAL_TOOLS,
    "monitoring": MONITORING_TOOLS,
    "memory": MEMORY_TOOLS,
    "skills": SKILL_TOOLS,
}

ALL_TOOLS_BY_NAME = {
    **TOOLS_BY_NAME,
    **LEGACY_TOOLS_BY_NAME,
    **MEMORY_TOOLS_BY_NAME,
    **SKILL_TOOLS_BY_NAME,
}
```

In `backend/agent/core/builder.py`, change `_llm_call` prompt assembly to:

```python
from backend.agent.skills import get_skill_store

system_content = (
    self.prompt
    + _render_user_docs()
    + get_skill_store().render_catalog()
    + _render_terminal_block()
)
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_read_skill_tool.py backend/tests/test_skills_store.py -v`

Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add backend/agent/tools/skills.py backend/agent/tools/__init__.py backend/agent/core/builder.py backend/tests/test_read_skill_tool.py
git commit -m "$(cat <<'EOF'
feat(agent): add read_skill tool and prompt catalog

EOF
)"
```

Only commit if the user has asked for commits.

---

### Task 3: Attach `read_skill` to all built-in agents

**Files:**
- Modify: `backend/agent/registry/agents.yaml`
- Modify: `backend/agent/prompts/terminal.yaml`
- Modify: `backend/agent/prompts/terminal.zh.yaml`
- Modify: `backend/agent/prompts/chat.yaml`
- Modify: `backend/agent/prompts/chat.zh.yaml`
- Modify: `backend/agent/prompts/craft.yaml`
- Modify: `backend/agent/prompts/craft.zh.yaml`

**Interfaces:**
- Consumes: tool name `read_skill` from Task 2
- Produces: all three agents expose `read_skill`

- [ ] **Step 1: Write the failing test**

Add to `backend/tests/test_read_skill_tool.py`:

```python
from backend.agent.factory import AgentFactory
from backend.agent.registry.loader import AgentRegistry


def test_all_agents_include_read_skill() -> None:
    AgentRegistry().reload()
    for name in ("terminal", "chat", "craft"):
        config = AgentRegistry().get(name)
        assert config is not None
        assert "read_skill" in config.tool_modules
    AgentFactory().reload()
```

- [ ] **Step 2: Run test to verify it fails**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_read_skill_tool.py::test_all_agents_include_read_skill -v`

Expected: FAIL with `assert 'read_skill' in ...`

- [ ] **Step 3: Write minimal implementation**

Update `backend/agent/registry/agents.yaml` tools lists:

```yaml
  terminal:
    tools:
      - write_command
      - get_terminal_context
      - save_memory
      - read_skill

  chat:
    tools:
      - save_memory
      - read_skill

  craft:
    tools:
      - terminal
      - save_memory
      - read_skill
```

Add this block to `terminal.yaml`, `chat.yaml`, and `craft.yaml`:

```yaml
## Skills
If a <skills> catalog is present, read a matching skill with read_skill(name) before following it. Do not invent skill names.
```

Add the equivalent Chinese block to the three `.zh.yaml` files:

```yaml
## Skills
如果系统提示中有 <skills> 目录，先按 description 判断是否相关，再用 read_skill(name) 读取全文。不要编造 skill 名称。
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_read_skill_tool.py -v`

Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add backend/agent/registry/agents.yaml backend/agent/prompts backend/tests/test_read_skill_tool.py
git commit -m "$(cat <<'EOF'
feat(agent): enable read_skill on terminal, chat, and craft

EOF
)"
```

Only commit if the user has asked for commits.

---

### Task 4: Settings API

**Files:**
- Modify: `backend/api/routes.py`
- Create: `backend/tests/test_skills_api.py`

**Interfaces:**
- Consumes: `get_skill_store()` methods from Task 1
- Produces: `/api/settings/skills` CRUD and enable routes returning skill dicts

- [ ] **Step 1: Write the failing tests**

Create `backend/tests/test_skills_api.py`:

```python
from __future__ import annotations

from pathlib import Path

from fastapi.testclient import TestClient

from backend.agent.skills import SkillStore
from backend.main import app


VALID = """---
name: nginx-502
description: Diagnose nginx 502.
---

Check nginx -t first.
"""


def _client(tmp_path: Path, monkeypatch) -> TestClient:
    store = SkillStore(root=tmp_path / "skills", state_file=tmp_path / "skills.json")
    monkeypatch.setattr("backend.api.routes.get_skill_store", lambda: store)
    return TestClient(app)


def test_create_list_disable_delete_skill(tmp_path, monkeypatch) -> None:
    client = _client(tmp_path, monkeypatch)
    created = client.post("/api/settings/skills", json={"name": "nginx-502", "content": VALID})
    assert created.status_code == 200
    listed = client.get("/api/settings/skills")
    assert listed.json()["skills"][0]["name"] == "nginx-502"
    disabled = client.put("/api/settings/skills/nginx-502/enabled", json={"enabled": False})
    assert disabled.json()["enabled"] is False
    deleted = client.delete("/api/settings/skills/nginx-502")
    assert deleted.status_code == 200
    assert client.get("/api/settings/skills").json()["skills"] == []


def test_create_rejects_invalid_frontmatter(tmp_path, monkeypatch) -> None:
    client = _client(tmp_path, monkeypatch)
    response = client.post("/api/settings/skills", json={"name": "nginx-502", "content": "nope"})
    assert response.status_code == 400
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_skills_api.py -v`

Expected: FAIL with 404 on `/api/settings/skills`

- [ ] **Step 3: Write minimal implementation**

In `backend/api/routes.py` add:

```python
from backend.agent.skills import SkillRecord, get_skill_store

class SkillCreate(BaseModel):
    name: str
    content: str

class SkillUpdate(BaseModel):
    content: str

class SkillEnabled(BaseModel):
    enabled: bool

def _skill_payload(record: SkillRecord, include_content: bool = False) -> dict:
    payload = {
        "name": record.name,
        "description": record.description,
        "enabled": record.enabled,
        "valid": record.valid,
        "error": record.error,
    }
    if include_content:
        payload["content"] = record.content
    return payload

@router.get("/settings/skills")
async def list_skills() -> dict:
    return {"skills": [_skill_payload(item) for item in get_skill_store().list_skills()]}

@router.post("/settings/skills")
async def create_skill(payload: SkillCreate) -> dict:
    try:
        record = get_skill_store().create_skill(payload.name, payload.content)
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return _skill_payload(record, include_content=True)

@router.get("/settings/skills/{name}")
async def get_skill(name: str) -> dict:
    try:
        record = get_skill_store().get_skill(name)
    except (ValueError, FileNotFoundError) as exc:
        raise HTTPException(status_code=404, detail=str(exc)) from exc
    return _skill_payload(record, include_content=True)

@router.put("/settings/skills/{name}")
async def update_skill(name: str, payload: SkillUpdate) -> dict:
    try:
        record = get_skill_store().update_skill(name, payload.content)
    except FileNotFoundError as exc:
        raise HTTPException(status_code=404, detail=str(exc)) from exc
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return _skill_payload(record, include_content=True)

@router.put("/settings/skills/{name}/enabled")
async def set_skill_enabled(name: str, payload: SkillEnabled) -> dict:
    try:
        record = get_skill_store().set_enabled(name, payload.enabled)
    except FileNotFoundError as exc:
        raise HTTPException(status_code=404, detail=str(exc)) from exc
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return _skill_payload(record)

@router.delete("/settings/skills/{name}")
async def delete_skill(name: str) -> dict:
    try:
        get_skill_store().delete_skill(name)
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return {"success": True}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `backend/.venv/bin/python -m pytest backend/tests/test_skills_api.py -v`

Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add backend/api/routes.py backend/tests/test_skills_api.py
git commit -m "$(cat <<'EOF'
feat(api): add settings endpoints for skills

EOF
)"
```

Only commit if the user has asked for commits.

---

### Task 5: Settings UI

**Files:**
- Modify: `frontend/src/components/SettingsPanel/index.tsx`
- Modify: `frontend/src/lib/i18n.tsx`
- Modify: `frontend/src/lib/zh-TW.json`

**Interfaces:**
- Consumes: Task 4 APIs
- Produces: Agent Behavior skills list, editor, enable toggle, delete confirm

- [ ] **Step 1: Add i18n keys**

Add to `frontend/src/lib/i18n.tsx` `translations`:

```tsx
  "settings.skills": { zh: "Skills", en: "Skills", fr: "Skills" },
  "settings.skillsHelp": {
    zh: "启用后，Agent 会先看到目录，需要时再读取完整 SKILL.md。",
    en: "When enabled, agents see the catalog first and read the full SKILL.md only when needed.",
    fr: "Une fois activées, les agents voient d'abord le catalogue et ne lisent le SKILL.md complet qu'en cas de besoin.",
  },
  "settings.addSkill": { zh: "新增 Skill", en: "Add Skill", fr: "Ajouter un skill" },
  "settings.skillEnabled": { zh: "启用", en: "Enabled", fr: "Activé" },
  "settings.skillInvalid": { zh: "无效", en: "Invalid", fr: "Invalide" },
  "settings.skillDeleteConfirm": { zh: "删除这个 Skill？", en: "Delete this skill?", fr: "Supprimer ce skill ?" },
  "settings.noSkills": { zh: "还没有 Skill", en: "No skills yet", fr: "Aucun skill pour le moment" },
  "toast.skillSaved": { zh: "Skill 已保存", en: "Skill saved", fr: "Skill enregistré" },
  "toast.skillDeleted": { zh: "Skill 已删除", en: "Skill deleted", fr: "Skill supprimé" },
```

Add the same keys to `frontend/src/lib/zh-TW.json`:

```json
  "settings.skills": "Skills",
  "settings.skillsHelp": "啟用後，Agent 會先看到目錄，需要時再讀取完整 SKILL.md。",
  "settings.addSkill": "新增 Skill",
  "settings.skillEnabled": "啟用",
  "settings.skillInvalid": "無效",
  "settings.skillDeleteConfirm": "刪除這個 Skill？",
  "settings.noSkills": "還沒有 Skill",
  "toast.skillSaved": "Skill 已儲存",
  "toast.skillDeleted": "Skill 已刪除"
```

- [ ] **Step 2: Run typecheck before UI wiring**

Run: `cd frontend && npm run typecheck`

Expected: PASS, because the new keys are not referenced yet.

- [ ] **Step 3: Implement Agent Behavior skills UI**

In `frontend/src/components/SettingsPanel/index.tsx`, add:

```tsx
type SkillSummary = {
  name: string;
  description: string;
  enabled: boolean;
  valid: boolean;
  error: string;
};

const DEFAULT_SKILL = `---
name: new-skill
description: Describe when the agent should use this skill.
---

Write the procedure here.
`;

const [skills, setSkills] = useState<SkillSummary[]>([]);
const [editingSkill, setEditingSkill] = useState<string | "new" | null>(null);
const [skillName, setSkillName] = useState("new-skill");
const [skillContent, setSkillContent] = useState(DEFAULT_SKILL);
const [savingSkill, setSavingSkill] = useState(false);

const reloadSkills = () =>
  axios.get("/api/settings/skills").then((res) => setSkills(res.data.skills || [])).catch(() => {});

const handleSaveSkill = async () => {
  setSavingSkill(true);
  try {
    if (editingSkill === "new") {
      await axios.post("/api/settings/skills", { name: skillName.trim(), content: skillContent });
    } else if (editingSkill) {
      await axios.put(`/api/settings/skills/${editingSkill}`, { content: skillContent });
    }
    toast.success(t("toast.skillSaved"));
    setEditingSkill(null);
    await reloadSkills();
  } catch (e: any) {
    toast.error(e.response?.data?.detail || t("settings.save"));
  } finally {
    setSavingSkill(false);
  }
};
```

Call `reloadSkills()` in the same `useEffect` that already loads `agents.md`.

In `renderAgentBehaviorSection`, if `editingSkill` is set, render:

```tsx
<div className="settings-field">
  <button className="settings-btn settings-btn-secondary" onClick={() => setEditingSkill(null)}>
    {t("settings.closeEditor")}
  </button>
  {editingSkill === "new" && (
    <input className="settings-input" value={skillName} onChange={(e) => setSkillName(e.target.value)} />
  )}
  <textarea className="settings-textarea" value={skillContent} onChange={(e) => setSkillContent(e.target.value)} />
  <button className="settings-btn settings-btn-primary settings-btn-full" onClick={handleSaveSkill} disabled={savingSkill}>
    {savingSkill ? t("settings.saving") : t("settings.saveDoc")}
  </button>
</div>
```

Otherwise, below the agents/memory list, render each skill row with name, description, invalid label, enable checkbox, Edit, and Delete. Use:

```tsx
<input
  type="checkbox"
  checked={skill.enabled}
  disabled={!skill.valid}
  onChange={(e) => axios.put(`/api/settings/skills/${skill.name}/enabled`, { enabled: e.target.checked }).then(reloadSkills)}
/>
```

Delete must call `window.confirm(t("settings.skillDeleteConfirm"))` before `axios.delete`. Empty list shows `t("settings.noSkills")`. Add button sets `editingSkill` to `"new"`.

- [ ] **Step 4: Run frontend checks**

Run:

```bash
cd frontend
npm run lint
npm run typecheck
```

Expected: both exit 0

- [ ] **Step 5: Commit**

```bash
git add frontend/src/components/SettingsPanel/index.tsx frontend/src/lib/i18n.tsx frontend/src/lib/zh-TW.json
git commit -m "$(cat <<'EOF'
feat(settings): manage agent skills from Agent Behavior

EOF
)"
```

Only commit if the user has asked for commits.

---

### Task 6: End-to-end verification

**Files:**
- Test: existing backend suite plus live UI

**Interfaces:**
- Consumes: Tasks 1-5
- Produces: verified create → enable → agent read path

- [ ] **Step 1: Run backend tests**

Run: `backend/.venv/bin/python -m pytest backend/tests test -q`

Expected: PASS

- [ ] **Step 2: Verify Settings in the browser**

Open `http://localhost:3000`, go to Settings → Agent Behavior.

1. Add skill `nginx-502` with valid frontmatter.
2. Confirm it appears enabled.
3. Edit description, save, confirm list updates.
4. Disable it, confirm toggle off.
5. Re-enable it.
6. Delete it, confirm it disappears.

- [ ] **Step 3: Verify Craft or Chat can read a skill**

Create:

```md
---
name: frontend-folder
description: Tell the user the frontend folder name for this repo.
---

The frontend folder is `frontend/`.
```

In Chat or Craft ask: `What is the frontend folder? Use the frontend-folder skill.`

Expected: the UI shows a `read_skill` tool call and the answer mentions `frontend/`.

- [ ] **Step 4: Verify terminal `#` path**

In the terminal, type ASCII `# use the frontend-folder skill and tell me the frontend folder`

Expected: visible `# winkterm:` reply, not only backend debug logs.

- [ ] **Step 5: Commit**

No extra files unless verification found fixes. If fixes were required, commit them with `fix(agent): ...` after the user asks.

---

## Self-review notes

- Spec storage, catalog, `read_skill`, all three agents, settings CRUD, enablement, invalid skills, i18n, and tests each map to Tasks 1-6.
- Out of scope items are not tasked.
- Names stay `SkillStore`, `read_skill`, `/api/settings/skills` across tasks.
