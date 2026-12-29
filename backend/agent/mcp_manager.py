"""Connect to the user's MCP servers, cache their tools, and call them."""

from __future__ import annotations

import asyncio
import json
import logging
import math
import re
from collections import defaultdict
from collections.abc import AsyncIterator, Callable
from contextlib import asynccontextmanager
from dataclasses import dataclass, field
from typing import Any
from urllib.parse import urlsplit

import anyio
import httpx2
from mcp import Client
from mcp.client import MCPMessage, SendNext
from mcp.client.auth.utils import (
    build_protected_resource_metadata_discovery_urls,
    extract_resource_metadata_from_www_auth,
)
from mcp.client.oauth import AuthorizationRequiredError, Challenge, UserAuth
from mcp.client.stdio import StdioServerParameters
from mcp.client.streamable_http import streamable_http_client
from mcp.shared.exceptions import ConnectionClosedError, SessionNotFoundError
from mcp_types import CallToolResult, TextContent, Tool

from backend.agent.mcp_oauth import McpOAuth
from backend.agent.mcp_store import McpServerConfig, McpStore, McpStoreError, get_mcp_store
from backend.config import settings

logger = logging.getLogger("agent.mcp")

CONNECT_TIMEOUT_SECONDS = 20.0  # Covers the handshake and tools/list.
CALL_TIMEOUT_SECONDS = 60.0
CLOSE_TIMEOUT_SECONDS = 10.0
OAUTH_PROBE_TIMEOUT_SECONDS = 5.0

_UNSAFE = re.compile(r"[^A-Za-z0-9_-]")
_NAME_SEPARATOR = "__"
# OpenAI Chat Completions function names: a-z A-Z 0-9 _ -, max 64 characters.
_MAX_EXPOSED_NAME_LENGTH = 64
# Shorter values such as "1" are not secrets, and replacing them would garble messages.
_MIN_REDACTED_LENGTH = 6
_MAX_ERROR_LENGTH = 300
_UNAUTHORIZED_ERROR = "the server rejected the request (HTTP 401)"


def sanitize_tool_name(server_id: str, tool_name: str) -> str:
    """Return the name the model sees for one server's tool."""
    cleaned = _UNSAFE.sub("_", tool_name) or "tool"
    return f"{server_id}{_NAME_SEPARATOR}{cleaned}"


@dataclass
class McpToolSpec:
    """One MCP tool as offered to the model."""

    server_name: str
    original_name: str
    exposed_name: str
    description: str
    input_schema: dict[str, Any]


@dataclass
class McpServerStatus:
    """Connection state of one server; `error` never contains env or header values."""

    name: str
    status: str  # connecting | connected | needs_login | error | disabled
    error: str = ""
    tool_count: int = 0
    oauth_logged_in: bool = False


class _Connection:
    """One open `Client`, owned by a dedicated task.

    The SDK's cancel scopes must be entered and exited by the same task, but
    start, reload and stop run in different ones (lifespan, API requests).
    """

    def __init__(self, config: McpServerConfig, auth: UserAuth | None = None) -> None:
        self.config = config
        self._auth = auth
        self._client: Client | None = None
        self._stop = asyncio.Event()
        self._scope = anyio.CancelScope()
        self._task: asyncio.Task[None] | None = None
        self.unauthorized: httpx2.Response | None = None

    @property
    def closed(self) -> bool:
        """Whether the connection is known to be gone, so a new call would not be sent."""
        if self._client is None:
            return True
        # The SDK has no public way to ask this. If the attributes ever move, the
        # call fails instead and is reported as possibly delivered, which is safe.
        dispatcher = getattr(self._client.session, "_dispatcher", None)
        return bool(getattr(dispatcher, "_closed", False))

    async def open(self) -> list[Tool]:
        """Connect and return the server's tools; raise if that fails or times out."""
        ready: asyncio.Future[list[Tool]] = asyncio.get_running_loop().create_future()
        self._task = asyncio.create_task(self._run(ready), name=f"mcp-{self.config.name}")
        try:
            return await ready
        except asyncio.CancelledError:
            await self.close()
            raise

    async def call(self, tool_name: str, arguments: dict[str, Any]) -> CallToolResult:
        if self._client is None:
            raise ConnectionClosedError(code=0, message="Connection closed")
        return await self._client.call_tool(tool_name, arguments)

    async def close(self) -> None:
        """Close the client and wait until its subprocess or HTTP session has ended."""
        if self._task is None:
            return
        self._stop.set()
        if self._client is None:
            self._scope.cancel()  # Still connecting, so nothing is waiting on _stop.
        _, pending = await asyncio.wait({self._task}, timeout=CLOSE_TIMEOUT_SECONDS)
        if pending:
            # A scope cancel keeps the SDK's shielded subprocess cleanup; Task.cancel() can break it.
            self._scope.cancel()
            await asyncio.wait(pending)

    async def _run(self, ready: asyncio.Future[list[Tool]]) -> None:
        try:
            with self._scope:
                self._scope.deadline = anyio.current_time() + CONNECT_TIMEOUT_SECONDS
                async with self._open_client() as client:
                    tools = await _list_all_tools(client)
                    self._scope.deadline = math.inf
                    self._client = client
                    if not ready.done():
                        ready.set_result(tools)
                    await self._stop.wait()
            if not ready.done():
                ready.set_exception(TimeoutError())
        except Exception as exc:
            if ready.done():
                logger.warning(
                    "MCP server %s connection ended: %s",
                    self.config.name,
                    _describe_error(exc, self.config),
                )
            else:
                ready.set_exception(exc)
        finally:
            self._client = None
            if not ready.done():
                ready.cancel()

    @asynccontextmanager
    async def _open_client(self) -> AsyncIterator[Client]:
        config = self.config
        if config.transport == "stdio":
            # The SDK merges `env` over a small allowlist (PATH, HOME, ...). Do not pass
            # os.environ: it holds the backend's API keys, which servers must not see.
            params = StdioServerParameters(
                command=config.command, args=config.args, env=config.env
            )
            async with Client(params, middleware=[_fill_missing_schemas]) as client:
                yield client
            return
        async with httpx2.AsyncClient(
            headers=config.headers,
            # The SDK's own defaults; the httpx2 default of 5 seconds would cut off slow tools.
            timeout=httpx2.Timeout(30.0, read=300.0),
            # Replaces a configured Authorization header; the other headers are still sent.
            auth=self._auth,
            # With a login, the SDK handles a 401 itself: it refreshes the token and sends the
            # request again, or raises AuthorizationRequiredError.
            event_hooks={"response": [] if self._auth else [self._note_unauthorized]},
        ) as http_client:
            transport = streamable_http_client(
                config.url,
                http_client=http_client,
                # Report a network error on the call that hit it instead of ending the client.
                keep_open_on_network_error=True,
            )
            async with Client(transport, middleware=[_fill_missing_schemas]) as client:
                yield client

    async def _note_unauthorized(self, response: httpx2.Response) -> None:
        # The SDK turns a 401 into a generic error, so the status has to be captured here.
        # Only POST carries calls; a server may refuse the optional GET stream and still work.
        if response.status_code == 401 and response.request.method == "POST":
            self.unauthorized = response


@dataclass
class _Server:
    status: McpServerStatus
    connection: _Connection | None = None
    tools: list[McpToolSpec] = field(default_factory=list)
    challenge: Challenge | None = None
    """Why the server needs a login; it can name the scopes and the login service to use."""


class McpManager:
    """Own all MCP connections; one failing server never affects the others."""

    def __init__(self, store: McpStore | None = None) -> None:
        self._store = store or get_mcp_store()
        self._oauth = McpOAuth(self._store)
        self.oauth_callback_port = settings.port
        """Port of this backend, which the browser is sent to after a login."""
        self._servers: dict[str, _Server] = {}
        # Serializes connect and disconnect per server.
        self._locks: defaultdict[str, asyncio.Lock] = defaultdict(asyncio.Lock)
        self.store_error = ""
        """Why mcp.json could not be loaded by `start()`, or an empty string."""
        self.on_tools_changed: Callable[[], object] | None = None
        """Called after `cached_tools()` may have changed, so agents can rebind their tools."""

    async def start(self) -> None:
        """Connect to every enabled server; failures are recorded, not raised."""
        try:
            configs = self._store.list_servers()
        except OSError as exc:  # Includes McpStoreCorruptError.
            self.store_error = str(exc)
            logger.error("MCP servers not loaded: %s", exc)
            return
        self.store_error = ""
        # In parallel, so slow servers do not add up their timeouts.
        await asyncio.gather(*(self._connect(config) for config in configs))

    async def stop(self) -> None:
        """Close every connection and wait for the subprocesses to end."""
        await asyncio.gather(*(self.disconnect_server(name) for name in list(self._servers)))

    async def reload_server(self, name: str) -> None:
        """Reconnect one server with its stored settings.

        Raises FileNotFoundError, after disconnecting, if the server is no longer stored.
        """
        try:
            config = self._store.get_server(name)
        except FileNotFoundError:
            await self.disconnect_server(name)
            raise
        self.store_error = ""
        await self._connect(config)

    async def disconnect_server(self, name: str) -> None:
        """Close one server and forget its status and tools."""
        async with self._locks[name]:
            server = self._servers.pop(name, None)
            self._notify_tools_changed()
            if server and server.connection:
                await server.connection.close()

    async def start_oauth(self, name: str) -> dict[str, str]:
        """Start a login and return `{"auth_url": ...}` for the user's browser.

        Raises McpStoreError if the server is local or does not support OAuth.
        """
        config = self._remote_server(name)
        server = self._servers.get(name)
        challenge = server.challenge if server else None
        if challenge and challenge.server_url != config.url:
            challenge = None
        return {"auth_url": await self._oauth.start(config, challenge, self.oauth_callback_port)}

    async def finish_oauth(self, name: str, callback_url: str) -> McpServerStatus:
        """Save the login from the URL the browser was sent to, and reconnect."""
        await self._oauth.finish(self._remote_server(name), callback_url)
        return await self._reload_status(name)

    async def logout_oauth(self, name: str) -> McpServerStatus:
        """Delete the saved login of one server, and reconnect without it."""
        await self._oauth.forget(self._remote_server(name))
        return await self._reload_status(name)

    def _remote_server(self, name: str) -> McpServerConfig:
        config = self._store.get_server(name)
        if config.transport != "http":
            raise McpStoreError("OAuth login is only available for remote servers")
        return config

    async def _reload_status(self, name: str) -> McpServerStatus:
        await self.reload_server(name)
        server = self._servers.get(name)
        if server is None:  # Deleted while it was reconnecting.
            raise FileNotFoundError(name)
        return server.status

    def _notify_tools_changed(self) -> None:
        if self.on_tools_changed is None:
            return
        try:
            self.on_tools_changed()
        except Exception:
            # The connection change itself succeeded and must still be completed.
            logger.exception("MCP tool change callback failed")

    def list_status(self) -> list[McpServerStatus]:
        """Return the status of every known server, sorted by name."""
        return [self._servers[name].status for name in sorted(self._servers)]

    def cached_tools(self) -> list[McpToolSpec]:
        """Return the tools of all connected servers."""
        return [tool for name in sorted(self._servers) for tool in self._servers[name].tools]

    def requires_approval(self, exposed_name: str) -> bool:
        """Whether the user must approve this call; False for tools that are not from MCP.

        Reads the store each time because changing this setting does not reconnect.
        The server comes from the name, not the tool cache, which is empty during a reconnect.
        """
        server_name, separator, _ = exposed_name.partition(_NAME_SEPARATOR)
        if not separator:
            return False
        try:
            return self._store.get_server(server_name).require_approval
        except FileNotFoundError:
            return False
        except OSError:
            return True  # The setting is unreadable, so ask.

    async def call_tool(self, exposed_name: str, arguments: dict[str, Any]) -> str:
        """Call one tool and return its text; every failure is returned as an `Error:` string.

        A lost connection is reopened once. The call is repeated only if it
        certainly never reached the server, because tools may have side effects.
        """
        server_name = exposed_name.partition(_NAME_SEPARATOR)[0]
        for is_last_attempt in (False, True):
            target = await self._find_tool(server_name, exposed_name)
            if target is None:
                return f"Error: MCP tool is not available: {exposed_name}"
            connection, tool = target
            not_sent = connection.closed
            if not not_sent:
                try:
                    result = await asyncio.wait_for(
                        connection.call(tool.original_name, arguments), CALL_TIMEOUT_SECONDS
                    )
                    return _result_text(result)
                except TimeoutError:
                    return f"Error: {exposed_name} timed out after {CALL_TIMEOUT_SECONDS:g} seconds"
                except (ConnectionClosedError, SessionNotFoundError) as exc:
                    not_sent = _never_reached_server(exc)
                except AuthorizationRequiredError as exc:
                    return await self._require_login(server_name, connection, exc.challenge)
                except Exception as exc:
                    if connection.unauthorized is not None:
                        return await self._handle_unauthorized(server_name, connection)
                    return f"Error: {_describe_error(exc, connection.config)}"
            if is_last_attempt:
                break
            if not await self._reconnect(server_name, connection):
                return f"Error: lost the connection to MCP server {server_name} and could not reconnect"
            if not not_sent:
                return (
                    f"Error: lost the connection during {exposed_name}. The tool may have run. "
                    "The server is connected again; check the outcome before calling it again."
                )
        outcome = "The tool did not run." if not_sent else "The tool may have run."
        return f"Error: lost the connection to MCP server {server_name} again after reconnecting. {outcome}"

    async def _handle_unauthorized(self, name: str, connection: _Connection) -> str:
        """Return the error for a call that got a 401, and disconnect if the user has to log in."""
        response, url = connection.unauthorized, connection.config.url
        if not await _has_oauth_metadata(url, response):
            connection.unauthorized = None  # Later failures may have another cause.
            return f"Error: {_UNAUTHORIZED_ERROR}"
        return await self._require_login(name, connection, Challenge.from_response(response, url))

    async def _require_login(
        self, name: str, connection: _Connection, challenge: Challenge | None
    ) -> str:
        """Disconnect a server that the user has to log in to, and return the error for the call."""
        async with self._locks[name]:
            server = self._servers.get(name)
            # Otherwise a concurrent call, reload or disconnect already replaced the connection.
            if server and server.connection is connection:
                logged_in = await self._oauth.is_logged_in(connection.config)
                status = McpServerStatus(name, "needs_login", oauth_logged_in=logged_in)
                self._servers[name] = _Server(status, challenge=challenge)
                logger.warning("MCP server %s: needs_login", name)
                self._notify_tools_changed()  # Before close(), which can take seconds.
                await connection.close()
        return f"Error: MCP server {name} requires the user to log in"

    async def _find_tool(
        self, server_name: str, exposed_name: str
    ) -> tuple[_Connection, McpToolSpec] | None:
        if server_name not in self._servers:
            return None
        # Waits for a reconnect that another call has started.
        async with self._locks[server_name]:
            server = self._servers.get(server_name)
            if server is None or server.connection is None:
                return None
            for tool in server.tools:
                if tool.exposed_name == exposed_name:
                    return server.connection, tool
            return None

    async def _connect(self, config: McpServerConfig) -> None:
        async with self._locks[config.name]:
            await self._connect_locked(config)

    async def _reconnect(self, name: str, failed: _Connection) -> bool:
        async with self._locks[name]:
            server = self._servers.get(name)
            if server and server.connection is failed:  # Otherwise another call already did it.
                await self._connect_locked(failed.config)
                server = self._servers[name]
            return server is not None and server.connection is not None

    async def _connect_locked(self, config: McpServerConfig) -> None:
        try:
            await self._replace_connection(config)
        finally:
            # Even if the tools are the same as before: an agent compiled while
            # the server was reconnecting was built without them.
            self._notify_tools_changed()

    async def _replace_connection(self, config: McpServerConfig) -> None:
        old = self._servers.get(config.name)
        status = McpServerStatus(name=config.name, status="connecting")
        server = self._servers[config.name] = _Server(status=status)
        if old and old.connection:
            await old.connection.close()
        status.oauth_logged_in = await self._oauth.is_logged_in(config)
        if not config.enabled:
            status.status = "disabled"
            return
        connection = _Connection(config, await self._oauth.auth_for(config))
        try:
            tools = await connection.open()
        except AuthorizationRequiredError as exc:
            status.status = "needs_login"
            # The attempt may have found out that the saved login can no longer be refreshed.
            status.oauth_logged_in = await self._oauth.is_logged_in(config)
            server.challenge = exc.challenge
            logger.warning("MCP server %s: needs_login", config.name)
            return
        except Exception as exc:
            if (response := connection.unauthorized) is not None:
                needs_login = await _has_oauth_metadata(config.url, response)
                status.status = "needs_login" if needs_login else "error"
                status.error = "" if needs_login else _UNAUTHORIZED_ERROR
                server.challenge = Challenge.from_response(response, config.url)
            else:
                status.status = "error"
                status.error = _describe_error(exc, config)
            logger.warning("MCP server %s: %s %s", config.name, status.status, status.error)
            return
        server.connection = connection
        server.tools, skipped = _build_specs(config.name, tools)
        if skipped:
            status.error = f"skipped tools: {', '.join(skipped)}"
        status.tool_count = len(server.tools)
        status.status = "connected"
        logger.info("MCP server %s connected with %d tools", config.name, status.tool_count)


async def _fill_missing_schemas(message: MCPMessage, call_next: SendNext) -> dict[str, Any]:
    """Client middleware that gives tools without an `inputSchema` an empty object schema.

    It has to run before the SDK validates the result, because one such tool
    would make the whole `tools/list` response invalid.
    """
    result = await call_next(message)
    tools = result.get("tools") if message.method == "tools/list" else None
    if not isinstance(tools, list):
        return result
    filled = [
        {**tool, "inputSchema": {"type": "object", "properties": {}}}
        if isinstance(tool, dict) and not tool.get("inputSchema")
        else tool
        for tool in tools
    ]
    return {**result, "tools": filled}


async def _list_all_tools(client: Client) -> list[Tool]:
    tools: list[Tool] = []
    cursor: str | None = None
    while True:  # A server that never stops paging runs into the connect timeout.
        page = await client.list_tools(cursor=cursor)
        tools.extend(page.tools)
        cursor = page.next_cursor
        if cursor is None:
            return tools


def _build_specs(server_name: str, tools: list[Tool]) -> tuple[list[McpToolSpec], list[str]]:
    """Return the specs, and original names dropped for a duplicate or too-long exposed name.

    A skipped tool is not offered to the model. Tools that remain keep `original_name` for `tools/call`.
    """
    specs: dict[str, McpToolSpec] = {}
    skipped = []
    for tool in tools:
        exposed_name = sanitize_tool_name(server_name, tool.name)
        if len(exposed_name) > _MAX_EXPOSED_NAME_LENGTH or exposed_name in specs:
            skipped.append(tool.name)
            continue
        specs[exposed_name] = McpToolSpec(
            server_name=server_name,
            original_name=tool.name,
            exposed_name=exposed_name,
            description=tool.description or "",
            input_schema=tool.input_schema,
        )
    return list(specs.values()), skipped


def _result_text(result: CallToolResult) -> str:
    texts = [block.text for block in result.content if isinstance(block, TextContent)]
    if texts:
        text = "\n".join(texts)
    elif result.structured_content is not None:
        text = json.dumps(result.structured_content, ensure_ascii=False)
    else:
        text = "(the tool returned no text)"
    return f"Error: {text}" if result.is_error else text


def _never_reached_server(exc: Exception) -> bool:
    """Whether the server certainly did not run the call that raised `exc`."""
    not_connected = (httpx2.ConnectError, httpx2.ConnectTimeout, httpx2.PoolTimeout)
    return isinstance(exc, SessionNotFoundError) or isinstance(exc.__cause__, not_connected)


def _describe_error(exc: BaseException, config: McpServerConfig) -> str:
    """Return a short reason that is safe to show, log, and give to the model."""
    while isinstance(exc, BaseExceptionGroup):
        exc = exc.exceptions[0]
    network_error = exc if isinstance(exc, httpx2.RequestError) else exc.__cause__
    if isinstance(network_error, httpx2.RequestError):
        # Only the type: the message can quote a header value.
        return f"could not connect to the server ({type(network_error).__name__})"
    if isinstance(exc, TimeoutError):
        return f"connecting timed out after {CONNECT_TIMEOUT_SECONDS:g} seconds"
    if isinstance(exc, ConnectionClosedError):
        return "the server closed the connection"
    if isinstance(exc, OSError) and config.transport == "stdio":
        return f"could not start command: {config.command} ({type(exc).__name__})"
    return _redact(f"{type(exc).__name__}: {exc}", config)[:_MAX_ERROR_LENGTH]


def _redact(text: str, config: McpServerConfig) -> str:
    """Hide env and header values that a server or library quoted in a message."""
    secrets: set[str] = set()
    for value in (*config.env.values(), *config.headers.values()):
        # Parts too, because "Bearer <token>" is often quoted without its scheme.
        secrets.update(part for part in (value, *value.split()) if len(part) >= _MIN_REDACTED_LENGTH)
    for secret in sorted(secrets, key=len, reverse=True):
        text = text.replace(secret, "***")
    return text


async def _has_oauth_metadata(server_url: str, response: httpx2.Response) -> bool:
    """Whether the server that sent this 401 publishes OAuth metadata.

    Only URLs on the server's own origin are fetched, without the user's headers, and any
    failure counts as "no". A URL elsewhere counts as "yes"; the SDK checks it when a login starts.
    """
    parts = urlsplit(server_url)
    origin = f"{parts.scheme}://{parts.netloc}"
    advertised = extract_resource_metadata_from_www_auth(response)
    if advertised and not advertised.startswith(f"{origin}/"):
        return True
    urls = build_protected_resource_metadata_discovery_urls(advertised, server_url)
    # Servers that follow the 2025-03-26 specification publish only this one.
    urls.append(f"{origin}/.well-known/oauth-authorization-server")
    try:
        async with asyncio.timeout(OAUTH_PROBE_TIMEOUT_SECONDS), httpx2.AsyncClient() as client:
            for url in dict.fromkeys(urls):
                reply = await client.get(url)
                if reply.status_code != 200:
                    continue
                try:
                    body = reply.json()
                except ValueError:
                    continue
                if isinstance(body, dict) and (
                    body.get("authorization_servers") or body.get("token_endpoint")
                ):
                    return True
    except (httpx2.HTTPError, httpx2.InvalidURL, TimeoutError) as exc:
        logger.info("MCP OAuth metadata lookup failed: %s", type(exc).__name__)
    return False


_MANAGER: McpManager | None = None


def get_mcp_manager() -> McpManager:
    """Return the process-wide manager backed by the default store."""
    global _MANAGER
    if _MANAGER is None:
        _MANAGER = McpManager()
    return _MANAGER
