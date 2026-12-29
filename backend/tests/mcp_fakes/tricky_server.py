"""Stdio MCP server whose tools fail, hang, exit, or have colliding names."""

import os
import time
from pathlib import Path

from mcp.server import MCPServer

mcp = MCPServer("tricky")


@mcp.tool()
def pid() -> str:
    """Return the server process ID."""
    return str(os.getpid())


@mcp.tool()
def read_env(name: str) -> str:
    """Return one environment variable."""
    return os.environ.get(name, "")


@mcp.tool()
def fail(text: str) -> str:
    """Always raise."""
    raise ValueError(f"boom:{text}")


@mcp.tool()
async def hang() -> str:
    """Never finish in time."""
    import anyio

    await anyio.sleep(60)
    return "late"


@mcp.tool()
def crash(log: str) -> str:
    """Record the call, then kill the server before it can answer."""
    with Path(log).open("a", encoding="utf-8") as handle:
        handle.write("called\n")
    time.sleep(0.05)
    os._exit(1)


@mcp.tool(name="same.name")
def first() -> str:
    """First of two tools that sanitize to the same name."""
    return "first"


@mcp.tool(name="same_name")
def second() -> str:
    """Second of two tools that sanitize to the same name."""
    return "second"


if __name__ == "__main__":
    mcp.run()
