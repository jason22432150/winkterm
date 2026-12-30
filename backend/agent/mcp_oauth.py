"""OAuth logins for remote MCP servers, kept in the MCP SDK's encrypted store."""

from __future__ import annotations

import asyncio
import json
import logging
import os
import secrets
import sqlite3
import tempfile
from functools import cached_property
from pathlib import Path
from urllib.parse import parse_qsl, urlsplit

from mcp.client.oauth import (
    Challenge,
    FileOAuthStore,
    OAuthApp,
    OAuthError,
    PreRegistrationRequiredError,
    StoreKey,
    UserAuth,
)

from backend.agent.mcp_store import McpServerConfig, McpStore, McpStoreError
from backend.agent.private_files import restrict_private_file

logger = logging.getLogger("agent.mcp")

# The SDK replaces {issuer_hash}; FastAPI reads the same text as a path parameter.
OAUTH_CALLBACK_PATH = "/settings/mcp/oauth/{issuer_hash}/callback"

START_TIMEOUT_SECONDS = 60.0
FORGET_TIMEOUT_SECONDS = 15.0
_PENDING_TTL_SECONDS = 60 * 60  # As long as the SDK keeps its own half of a pending login.
_MIN_KEY_LENGTH = 32
_MAX_ERROR_LENGTH = 300

_ERROR_MESSAGES = {
    "metadata_not_found": "this server does not support OAuth login",
    "insecure_server_url": "OAuth login needs an https server URL",
    "access_denied": "the login was declined",
}


class McpOAuth:
    """Log in to remote MCP servers; each login belongs to one server name and URL.

    The files are next to mcp.json and are not created before the first login starts.
    """

    def __init__(self, store: McpStore) -> None:
        config_dir = store.config_file.parent
        self._directory = config_dir / "mcp-oauth"
        self._key_file = config_dir / "mcp-oauth.key"

    async def auth_for(self, config: McpServerConfig) -> UserAuth | None:
        """Return the auth for a server with a saved login, even an expired one, or None.

        Do not attach a `UserAuth` without a login: it removes the user's own Authorization header.
        """
        if await self._login_state(config) == "not_authorized":
            return None
        return self._auth(config)

    async def is_logged_in(self, config: McpServerConfig) -> bool:
        """Whether there is a saved login that has not expired for good."""
        return await self._login_state(config) == "authorized"

    async def start(self, config: McpServerConfig, challenge: Challenge | None, port: int) -> str:
        """Start a login and return the URL where the user approves it."""
        session_id = secrets.token_urlsafe(32)
        try:
            async with asyncio.timeout(START_TIMEOUT_SECONDS):
                request = await self._auth(config).start_authorization(
                    challenge,
                    session_id=session_id,
                    # Always loopback: OAuth servers refuse plain http elsewhere. If the browser
                    # is on another machine, the user pastes the URL that failed to load.
                    redirect_uri=f"http://127.0.0.1:{port}/api" + OAUTH_CALLBACK_PATH,
                )
        except TimeoutError as exc:
            raise McpStoreError("the login service did not answer in time") from exc
        except OAuthError as exc:
            raise _login_error(exc) from exc
        pending = {"name": config.name, "server_url": config.url, "session_id": session_id}
        await self._save_pending(request.state, pending)
        return request.url

    async def finish(self, config: McpServerConfig, callback_url: str) -> None:
        """Exchange the code in the callback URL for tokens; repeating a finished login is harmless."""
        callback_url = callback_url.strip()
        params = _callback_params(callback_url)
        if not params.get("state") or not (params.get("code") or params.get("error")):
            raise McpStoreError("the callback URL must contain code and state")
        pending = await self._load_pending(params["state"])
        if pending is None:
            raise McpStoreError("this login was not started here or has expired; start it again")
        if (pending["name"], pending["server_url"]) != (config.name, config.url):
            raise McpStoreError("this login was started for another server or URL; start it again")
        try:
            await self._app.finish_authorization(
                callback_url, user_id=config.name, session_id=pending["session_id"]
            )
        except OAuthError as exc:
            raise _login_error(exc) from exc

    async def server_for(self, callback_url: str) -> str | None:
        """Return the name of the server whose pending login this callback URL belongs to."""
        state = _callback_params(callback_url).get("state")
        pending = await self._load_pending(state) if state else None
        return pending["name"] if pending else None

    async def forget(self, config: McpServerConfig) -> None:
        """Delete the saved login and, if the server allows it, revoke it; raise OSError on failure."""
        if config.transport != "http" or not self._directory.exists():
            return
        try:
            auth = self._auth(config)
            try:
                async with asyncio.timeout(FORGET_TIMEOUT_SECONDS):
                    await auth.delete_tokens()
            except TimeoutError:
                # Revoking is best effort, but the local copy must be gone.
                logger.warning("Revoking the login of MCP server %s timed out", config.name)
                await auth.delete_tokens(revoke=False)
        except OAuthError as exc:
            raise OSError(f"could not clear the saved login: {exc}") from exc

    async def _login_state(self, config: McpServerConfig) -> str:
        if config.transport != "http" or not self._directory.exists():
            return "not_authorized"
        try:
            return (await self._auth(config).status()).state
        except (OAuthError, OSError) as exc:
            # Servers that only need headers must keep working without the login store.
            logger.error("Saved login of MCP server %s is unreadable: %s", config.name, exc)
            return "not_authorized"

    def _auth(self, config: McpServerConfig) -> UserAuth:
        return self._app.auth(config.url, user_id=config.name)

    @cached_property
    def _app(self) -> OAuthApp:
        return OAuthApp("WinkTerm", store=self._store)

    @cached_property
    def _store(self) -> FileOAuthStore:
        return FileOAuthStore(self._directory, encryption_key=_load_or_create_key(self._key_file))

    async def _save_pending(self, state: str, pending: dict[str, str]) -> None:
        """Save a pending login in the encrypted store, so it can finish after a restart."""
        try:
            await self._store.compare_and_set(
                _pending_key(state), None, json.dumps(pending), _PENDING_TTL_SECONDS
            )
        except sqlite3.Error as exc:
            raise OSError("could not save the pending login") from exc

    async def _load_pending(self, state: str) -> dict[str, str] | None:
        if not self._directory.exists():
            return None
        try:
            value = await self._store.get(_pending_key(state))
        except sqlite3.Error as exc:
            raise OSError("could not read the pending login") from exc
        return json.loads(value) if value else None


def _pending_key(state: str) -> StoreKey:
    return StoreKey(kind="winkterm_pending_login", id=state)


def _callback_params(callback_url: str) -> dict[str, str]:
    try:
        return dict(parse_qsl(urlsplit(callback_url).query))
    except ValueError as exc:
        raise McpStoreError("the callback URL is not a valid URL") from exc


def _login_error(exc: OAuthError) -> McpStoreError | OSError:
    if exc.reason == "store_failed":
        return OSError(str(exc))
    if isinstance(exc, PreRegistrationRequiredError):
        return McpStoreError(
            "this server does not let WinkTerm register for OAuth login; use a header with an API key"
        )
    message = _ERROR_MESSAGES.get(exc.reason, f"OAuth login failed: {exc}")
    return McpStoreError(message[:_MAX_ERROR_LENGTH])


def _load_or_create_key(path: Path) -> str:
    """Return the store's encryption key; create it, readable only by the user, if missing."""
    if path.exists() or path.is_symlink():
        restrict_private_file(path)
        key = path.read_text(encoding="utf-8").strip()
        if len(key) >= _MIN_KEY_LENGTH:
            return key
        # The SDK never accepted a key this short, so no saved login is lost.
        logger.warning("Replacing the invalid key in %s", path.name)
    key = secrets.token_urlsafe(32)
    # Protect the empty temporary file before writing any key material.
    fd, tmp_name = tempfile.mkstemp(prefix=path.name, dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            restrict_private_file(Path(tmp_name))
            handle.write(key)
        os.replace(tmp_name, path)
    finally:
        if os.path.exists(tmp_name):
            os.unlink(tmp_name)
    return key
