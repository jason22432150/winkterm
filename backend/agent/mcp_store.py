"""Persist and validate user MCP server settings."""

from __future__ import annotations

import json
import os
import re
import tempfile
from dataclasses import asdict, dataclass, field, fields, replace
from pathlib import Path
from typing import Any

from backend.config import UserConfig, _CONFIG_DIR, _ensure_config_dir
from backend.agent.private_files import restrict_private_file

MCP_NAME_RE = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
MCP_CONFIG_FILE = _CONFIG_DIR / "mcp.json"


class McpStoreError(ValueError):
    """Invalid MCP settings payload."""


class McpStoreCorruptError(OSError):
    """mcp.json exists but cannot be parsed."""


@dataclass
class McpServerConfig:
    """One MCP server; `env` and `headers` hold unmasked secrets."""

    name: str
    transport: str
    enabled: bool = True
    require_approval: bool = False
    command: str = ""
    args: list[str] = field(default_factory=list)
    env: dict[str, str] = field(default_factory=dict)
    url: str = ""
    headers: dict[str, str] = field(default_factory=dict)


_SECRET_FIELDS = ("env", "headers")
_ENTRY_FIELDS = frozenset(item.name for item in fields(McpServerConfig)) - {"name"}


def _atomic_write(path: Path, payload: dict[str, Any]) -> None:
    """Replace the file in one step so a failed write never leaves half a file."""
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=path.name, dir=str(path.parent))
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            restrict_private_file(Path(tmp_name))
            json.dump(payload, handle, ensure_ascii=False, indent=2)
            handle.write("\n")
        os.replace(tmp_name, path)
    finally:
        if os.path.exists(tmp_name):
            os.unlink(tmp_name)


def _keep_unchanged_secrets(old: dict[str, str], new: Any) -> Any:
    """Restore stored values the client sent back blank or masked; omitted keys stay removed."""
    if not isinstance(new, dict):
        return new  # Left as is so _validate reports the type error.
    return {
        key: old[key]
        if key in old and value in ("", UserConfig._mask_secret(old[key]))
        else value
        for key, value in new.items()
    }


class McpStore:
    """File-backed MCP servers; a corrupt file raises instead of being overwritten."""

    def __init__(self, config_file: Path | None = None) -> None:
        self.config_file = config_file or MCP_CONFIG_FILE

    def list_servers(self) -> list[McpServerConfig]:
        """Return all servers sorted by name, with unmasked secrets."""
        servers = self._load()
        return [servers[name] for name in sorted(servers)]

    def get_server(self, name: str) -> McpServerConfig:
        """Return one server with unmasked secrets; raise FileNotFoundError if missing."""
        servers = self._load()
        if name not in servers:
            raise FileNotFoundError(name)
        return servers[name]

    def masked_server(self, name: str) -> dict[str, Any]:
        """Return one server as a dict that is safe to send to the client."""
        data = asdict(self.get_server(name))
        for secret_field in _SECRET_FIELDS:
            data[secret_field] = {
                key: UserConfig._mask_secret(value) for key, value in data[secret_field].items()
            }
        return data

    def create_server(self, config: McpServerConfig) -> McpServerConfig:
        """Validate and save one new server."""
        return self.create_servers([config])[0]

    def create_servers(self, configs: list[McpServerConfig]) -> list[McpServerConfig]:
        """Save several new servers; any invalid or duplicate one rejects the whole batch."""
        servers = self._load()
        for config in configs:
            self._validate(config)
            if config.name in servers:
                raise McpStoreError(f"mcp server already exists: {config.name}")
            servers[config.name] = config
        self._save(servers)
        return configs

    def update_server(self, name: str, patch: dict[str, Any]) -> McpServerConfig:
        """Apply a partial update.

        `env` and `headers` replace the stored map, but a blank or still-masked
        value keeps the stored secret.
        """
        servers = self._load()
        if name not in servers:
            raise FileNotFoundError(name)
        if patch.get("name", name) != name:
            raise McpStoreError("renaming an mcp server is not allowed")
        changes = {key: value for key, value in patch.items() if key != "name"}
        unknown = sorted(changes.keys() - _ENTRY_FIELDS)
        if unknown:
            raise McpStoreError(f"unknown mcp server fields: {', '.join(unknown)}")
        current = servers[name]
        for secret_field in _SECRET_FIELDS:
            if secret_field in changes:
                changes[secret_field] = _keep_unchanged_secrets(
                    getattr(current, secret_field), changes[secret_field]
                )
        servers[name] = self._validate(replace(current, **changes))
        self._save(servers)
        return servers[name]

    def set_enabled(self, name: str, enabled: bool) -> McpServerConfig:
        """Turn one server on or off."""
        return self.update_server(name, {"enabled": enabled})

    def set_require_approval(self, name: str, required: bool) -> McpServerConfig:
        """Set whether calls to this server's tools need user approval."""
        return self.update_server(name, {"require_approval": required})

    def delete_server(self, name: str) -> None:
        """Remove one server; raise FileNotFoundError if missing."""
        servers = self._load()
        if name not in servers:
            raise FileNotFoundError(name)
        del servers[name]
        self._save(servers)

    def parse_pasted(self, text: str) -> list[McpServerConfig]:
        """Parse a single server object or a Cursor `mcpServers` block without saving.

        A single object may omit its name; the result then has an empty name for
        the user to fill in.
        """
        try:
            data = json.loads(text)
        except json.JSONDecodeError as exc:
            raise McpStoreError(f"invalid JSON: {exc}") from exc
        if not isinstance(data, dict):
            raise McpStoreError("pasted config must be a JSON object")
        if "mcpServers" not in data:
            return [self._parse_entry(data.get("name", ""), data)]
        entries = data["mcpServers"]
        if not isinstance(entries, dict) or not entries:
            raise McpStoreError("mcpServers must be a non-empty object")
        return [self._validate(self._parse_entry(name, entry)) for name, entry in entries.items()]

    def _parse_entry(self, name: str, entry: Any) -> McpServerConfig:
        if not isinstance(entry, dict):
            raise McpStoreError(f"mcp server must be an object: {name}")
        has_command, has_url = bool(entry.get("command")), bool(entry.get("url"))
        if has_command == has_url:
            raise McpStoreError("mcp server requires exactly one of command or url")
        known = {key: value for key, value in entry.items() if key in _ENTRY_FIELDS}
        known["transport"] = "stdio" if has_command else "http"
        config = McpServerConfig(name=name, **known)
        # A placeholder lets the other fields be checked before the user picks a name.
        self._validate(replace(config, name="unnamed") if name == "" else config)
        return config

    def _read_raw(self) -> dict[str, Any]:
        if not self.config_file.exists():
            return {"servers": {}}
        try:
            data = json.loads(self.config_file.read_text(encoding="utf-8"))
        except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
            raise McpStoreCorruptError("mcp.json is unreadable or invalid") from exc
        if not isinstance(data, dict) or not isinstance(data.get("servers"), dict):
            raise McpStoreCorruptError("mcp.json is unreadable or invalid")
        return data

    def _load(self) -> dict[str, McpServerConfig]:
        servers = {}
        for name, entry in self._read_raw()["servers"].items():
            try:
                known = {key: value for key, value in entry.items() if key in _ENTRY_FIELDS}
                servers[name] = self._validate(McpServerConfig(name=name, **known))
            except (AttributeError, TypeError, McpStoreError) as exc:
                # Skipping a bad entry would silently drop it on the next save.
                raise McpStoreCorruptError("mcp.json is unreadable or invalid") from exc
        return servers

    def _save(self, servers: dict[str, McpServerConfig]) -> None:
        _ensure_config_dir()
        entries = {}
        for name, config in servers.items():
            entry = asdict(config)
            del entry["name"]
            entries[name] = entry
        _atomic_write(self.config_file, {"servers": entries})

    def _validate(self, config: McpServerConfig) -> McpServerConfig:
        # JSON input is untyped, so check types before using string methods.
        if not isinstance(config.name, str) or not MCP_NAME_RE.fullmatch(config.name):
            raise McpStoreError(f"invalid mcp name: {config.name}")
        if not isinstance(config.transport, str) or config.transport not in {"stdio", "http"}:
            raise McpStoreError("transport must be stdio or http")
        if not isinstance(config.enabled, bool) or not isinstance(config.require_approval, bool):
            raise McpStoreError("enabled and require_approval must be booleans")
        if not isinstance(config.command, str) or not isinstance(config.url, str):
            raise McpStoreError("command and url must be strings")
        if not isinstance(config.args, list) or not all(isinstance(a, str) for a in config.args):
            raise McpStoreError("args must be a list of strings")
        if config.transport == "stdio":
            if not config.command.strip():
                raise McpStoreError("stdio server requires command")
            if config.url:
                raise McpStoreError("stdio server cannot include url")
        else:
            if not (config.url.startswith("http://") or config.url.startswith("https://")):
                raise McpStoreError("http server requires http(s) url")
            if config.command:
                raise McpStoreError("http server cannot include command")
        for mapping in (config.env, config.headers):
            if not isinstance(mapping, dict) or not all(
                isinstance(k, str) and isinstance(v, str) for k, v in mapping.items()
            ):
                raise McpStoreError("env and headers must be string maps")
        return config


_STORE: McpStore | None = None


def get_mcp_store() -> McpStore:
    """Return the process-wide store backed by ~/.winkterm/mcp.json."""
    global _STORE
    if _STORE is None:
        _STORE = McpStore()
    return _STORE
