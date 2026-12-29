"""Stdio MCP server with one short tool and one tool whose exposed name exceeds 64 characters."""

from mcp.server import MCPServer

mcp = MCPServer("long")

# "names__" is 7 characters, so this original name makes the exposed name 65 characters.
TOO_LONG = "a" * 58


@mcp.tool()
def ping() -> str:
    """A short sibling that must stay available when another tool is skipped."""
    return "pong"


@mcp.tool(name=TOO_LONG)
def too_long() -> str:
    """Must not be offered to the model."""
    return "too-long"


if __name__ == "__main__":
    mcp.run()
