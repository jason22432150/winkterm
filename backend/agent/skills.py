"""User skill discovery, validation, and enablement under ~/.winkterm/skills/."""

from __future__ import annotations

import json
import logging
import re
import shutil
from dataclasses import dataclass
from pathlib import Path

import yaml

from backend.config import _CONFIG_DIR, _ensure_config_dir

logger = logging.getLogger("skills")

SKILL_NAME_RE = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
_FRONTMATTER_RE = re.compile(r"^---\s*\n(.*?)\n---\s*\n?(.*)$", re.DOTALL)
_CATALOG_CLOSE_RE = re.compile(r"<(?=\s*/\s*skills\b)", re.IGNORECASE)


def _catalog_description(description: str) -> str:
    """Return the description on one line, unable to close the <skills> block."""
    return _CATALOG_CLOSE_RE.sub("&lt;", " ".join(description.split()))


@dataclass
class SkillRecord:
    """A skill folder as found on disk; `error` explains why `valid` is False."""

    name: str
    description: str
    enabled: bool
    valid: bool
    error: str
    content: str


class SkillStore:
    """File-backed skills; a valid skill is enabled unless the state file says otherwise."""

    def __init__(self, root: Path | None = None, state_file: Path | None = None) -> None:
        self.root = root or (_CONFIG_DIR / "skills")
        self.state_file = state_file or (_CONFIG_DIR / "skills.json")

    def list_skills(self) -> list[SkillRecord]:
        """Return every skill folder, including invalid ones, sorted by name."""
        if not self.root.exists():
            return []
        records = [self._read_folder(path) for path in sorted(self.root.iterdir()) if path.is_dir()]
        return records

    def get_skill(self, name: str) -> SkillRecord:
        """Return one skill; raise FileNotFoundError if its folder is missing."""
        self._validate_name(name)
        folder = self.root / name
        if not folder.is_dir():
            raise FileNotFoundError(name)
        return self._read_folder(folder)

    def create_skill(self, name: str, content: str) -> SkillRecord:
        """Validate and write a new skill, enabled by default."""
        self._validate_name(name)
        folder = self.root / name
        if folder.exists():
            raise ValueError(f"skill already exists: {name}")
        self._validate_content(name, content)
        _ensure_config_dir()
        # exist_ok=False guarantees the cleanup below only removes a folder made here.
        folder.mkdir(parents=True, exist_ok=False)
        try:
            (folder / "SKILL.md").write_text(content, encoding="utf-8")
            enabled = self._load_enabled()
            enabled[name] = True
            self._save_enabled(enabled)
        except Exception:
            # A leftover folder would make a retry fail with "skill already exists".
            try:
                shutil.rmtree(folder)
            except OSError:
                # Log only, so the original write error still reaches the caller.
                logger.exception("Failed to remove incomplete skill folder: %s", folder)
            raise
        return self.get_skill(name)

    def update_skill(self, name: str, content: str) -> SkillRecord:
        """Replace SKILL.md after validation, preserving the enabled state."""
        self._validate_name(name)
        folder = self.root / name
        if not folder.is_dir():
            raise FileNotFoundError(name)
        self._validate_content(name, content)
        (folder / "SKILL.md").write_text(content, encoding="utf-8")
        return self.get_skill(name)

    def set_enabled(self, name: str, enabled: bool) -> SkillRecord:
        """Toggle a valid skill; raise ValueError for an invalid one."""
        record = self.get_skill(name)
        if not record.valid:
            raise ValueError(record.error or "invalid skill")
        state = self._load_enabled()
        state[name] = enabled
        self._save_enabled(state)
        return self.get_skill(name)

    def delete_skill(self, name: str) -> None:
        """Remove the skill folder and its state; a missing skill only rewrites the state file."""
        self._validate_name(name)
        folder = self.root / name
        if folder.is_dir():
            shutil.rmtree(folder)
        state = self._load_enabled()
        state.pop(name, None)
        # Always save so a missing or invalid state file is rewritten.
        self._save_enabled(state)

    def read_enabled_skill(self, name: str) -> str:
        """Return SKILL.md content; raise ValueError if invalid or disabled."""
        record = self.get_skill(name)
        if not record.valid:
            raise ValueError(record.error or "invalid skill")
        if not record.enabled:
            raise ValueError(f"skill disabled: {name}")
        return record.content

    def render_catalog(self) -> str:
        """Render the prompt section for enabled skills, or "" if there are none.

        Unreadable storage also yields "", so it can neither break a chat turn
        nor expose skills the user may have disabled.
        """
        try:
            records = self.list_skills()
        except OSError as exc:
            logger.warning("Skill catalog omitted, storage is unreadable: %s", exc)
            return ""
        lines = [
            f"- {item.name}: {_catalog_description(item.description)}"
            for item in records
            if item.valid and item.enabled
        ]
        if not lines:
            return ""
        body = "\n".join(lines)
        return (
            "\n\n<skills>\n"
            "Use a skill when its description matches the task. "
            "Call read_skill(name) before following it.\n"
            "If the user message contains @name matching a catalog entry, "
            "call read_skill(name) first.\n"
            f"{body}\n</skills>"
        )

    def _read_folder(self, folder: Path) -> SkillRecord:
        name = folder.name
        skill_file = folder / "SKILL.md"
        content = ""
        enabled_map = self._load_enabled()
        enabled = enabled_map.get(name, True)
        try:
            # Decode errors are ValueErrors, so a non-UTF-8 file is reported as invalid.
            if skill_file.exists():
                content = skill_file.read_text(encoding="utf-8")
            self._validate_name(name)
            meta = self._validate_content(name, content)
            return SkillRecord(name, str(meta["description"]).strip(), enabled, True, "", content)
        except (ValueError, OSError) as exc:
            # OSError covers an unreadable SKILL.md, e.g. a directory with that name.
            return SkillRecord(name, "", False, False, str(exc), content)

    def _validate_name(self, name: str) -> None:
        if not SKILL_NAME_RE.fullmatch(name or ""):
            raise ValueError(f"invalid skill name: {name}")

    def _validate_content(self, name: str, content: str) -> dict:
        match = _FRONTMATTER_RE.match(content or "")
        if not match:
            raise ValueError("SKILL.md must start with YAML frontmatter")
        try:
            meta = yaml.safe_load(match.group(1)) or {}
        except yaml.YAMLError as exc:
            # YAMLError is not a ValueError; convert it so callers handle one type.
            raise ValueError(f"invalid YAML frontmatter: {exc}") from exc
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
        try:
            data = json.loads(self.state_file.read_text(encoding="utf-8"))
        except (FileNotFoundError, json.JSONDecodeError, UnicodeDecodeError):
            # Other OSErrors propagate: unreadable state must not mean "all enabled".
            return {}
        enabled = data.get("enabled", {}) if isinstance(data, dict) else {}
        return enabled if isinstance(enabled, dict) else {}

    def _save_enabled(self, enabled: dict[str, bool]) -> None:
        _ensure_config_dir()
        self.state_file.write_text(
            json.dumps({"enabled": enabled}, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )


_STORE: SkillStore | None = None


def get_skill_store() -> SkillStore:
    """Return the process-wide store backed by ~/.winkterm."""
    global _STORE
    if _STORE is None:
        _STORE = SkillStore()
    return _STORE
