# Agent Skills Design

Date: 2026-12-29

## Goal

Let WinkTerm built-in agents use user-defined Skills. Users manage those Skills from the Settings page. This slice covers Skills only. MCP, custom Agents, and Hooks stay out of scope.

## Confirmed decisions

- Runtime: WinkTerm built-in agents, not external Cursor / Codex / Claude Code configs.
- Agents: `terminal`, `chat`, and `craft`. Ask mode reuses `craft`.
- Format: Cursor / Claude compatible `SKILL.md` with YAML frontmatter.
- Loading: inject a catalog of `name` + `description` every turn; load full text only through `read_skill`.
- Storage: user directory only, `~/.winkterm/skills/`.
- Settings UX: list, create, edit, enable/disable, and delete from Agent Behavior.

## Storage

```text
~/.winkterm/skills/<skill-name>/SKILL.md
~/.winkterm/skills.json
```

`skills.json` stores only enablement:

```json
{
  "enabled": {
    "nginx-502": true
  }
}
```

Rules:

- Folder name is the skill id.
- Folder name must equal frontmatter `name`. A mismatch marks the skill invalid.
- `name` must match `^[a-z0-9]+(?:-[a-z0-9]+)*$`.
- `SKILL.md` must contain YAML frontmatter with non-empty `name` and `description`.
- Extra files in the skill folder are ignored in v1.
- If `skills.json` is missing or invalid, treat every valid skill as enabled and rewrite the file on the next create, delete, or enable/disable change.
- If `skills.json` or the skills directory cannot be read, omit the catalog rather than treating every skill as enabled.
- A newly created valid skill is enabled by default.
- PUT cannot rename a skill. The frontmatter `name` must stay equal to the URL `{name}`.

## Runtime

Every LLM call already rebuilds the system prompt. Skills follow the same path as `agents.md` and `memory.md`.

If at least one enabled valid skill exists, append:

```text
<skills>
Use a skill when its description matches the task. Call read_skill(name) before following it.
- nginx-502: Diagnose nginx 502 by checking config, upstream, and error log.
</skills>
```

If none exist, omit the block.

`read_skill(name, offset=0)`:

- Accepts a skill name only, never a path.
- Reads only `~/.winkterm/skills/<name>/SKILL.md`.
- Returns one page of at most 4000 characters from `offset`. If more content remains, the page ends with a marker that tells the model the next offset.
- Returns an error string, not an uncaught exception, when the skill is missing, disabled, invalid, or `offset` is out of range.
- Uses the same 4000-character page size as the other agent tools, but paginates instead of dropping the remainder.

Agent tool assignment:

- `terminal`: add `read_skill`. After reading, it may explain or `write_command`, then wait for the user.
- `chat`: add `read_skill`. After reading, it answers from the skill text.
- `craft`: add `read_skill`. After reading, it may continue with terminal tools.
- Ask mode follows `craft`, including `read_skill`.

The compiled graphs are cached. Adding `read_skill` changes the tool list, so the first process start after this change must compile fresh graphs. Later skill content edits do not require recompilation because the catalog is re-read every turn and `read_skill` reads from disk.

`terminal` replies remain visible in the pty as `# winkterm: ...`. Skill loading must not print the full `SKILL.md` into the terminal.

## Settings UI

Place Skills in Settings → Agent Behavior, below `agents.md` and `memory.md`. Do not add a new left-nav section.

List row:

- `name`
- `description`
- enable toggle
- Edit
- Delete

Also provide Add Skill and an empty state.

Create and edit use one textarea containing the full `SKILL.md`, including frontmatter.

Behavior:

- Save with missing or invalid frontmatter is rejected; keep the editor content and show the backend error.
- Delete requires confirmation.
- Invalid folders already on disk still appear, marked invalid, and cannot be enabled.
- Enable/disable takes effect on the next agent turn without restart.
- Existing password / API key retention behavior is unchanged.

Add i18n strings for `zh`, `zh-TW`, `en`, and `fr`.

## API

All routes live with the other settings APIs.

| Method | Path | Purpose |
|--------|------|---------|
| GET | `/api/settings/skills` | List skills with `name`, `description`, `enabled`, `valid`, `error` |
| POST | `/api/settings/skills` | Create from `{ "name", "content" }` |
| GET | `/api/settings/skills/{name}` | Read one skill, including `content` |
| PUT | `/api/settings/skills/{name}` | Replace `SKILL.md` from `{ "content" }` |
| PUT | `/api/settings/skills/{name}/enabled` | Set `{ "enabled": true/false }` |
| DELETE | `/api/settings/skills/{name}` | Delete the skill folder and enablement entry |

Create and update reject path traversal, invalid names, and frontmatter whose `name` does not match the target id. Update cannot change the skill id.

## Error handling

- Settings save failure: toast the backend error; keep editor content.
- Manual invalid skill on disk: show it as invalid; agents ignore it.
- `read_skill` failure: return a short error string to the model.
- Catalog render failure for one skill: skip that skill and continue.

## Out of scope

- MCP client / server configuration
- Custom agent definitions
- Hooks
- Import from `~/.cursor/skills` or other tools
- Reading non-`SKILL.md` files inside a skill folder
- Project-local `.winkterm/skills/`
- Always-inject full skill bodies

## Testing

Backend:

- Parse valid frontmatter; reject missing `name` / `description`
- Reject invalid names and path traversal
- Enablement filter excludes disabled and invalid skills
- `read_skill` success and failure cases
- Settings API CRUD and enable toggle

Frontend / runtime:

- Settings: create → enable → edit → disable → delete
- Chat or Craft can call `read_skill` for an enabled skill
- Terminal `#` can call `read_skill` and still show the visible `# winkterm:` reply

## Implementation notes

- Persist skill files as UTF-8.
- Keep skill discovery, validation, and enablement in one backend module so Settings API, prompt catalog, and `read_skill` share one source of truth.
- Do not rebuild agent graphs on every skill save.
