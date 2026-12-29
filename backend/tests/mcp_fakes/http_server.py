import os

from mcp.server import MCPServer

mcp = MCPServer("echo-http")


@mcp.tool()
def ping(text: str) -> str:
    """Return pong plus the input text."""
    return f"pong:{text}"


if __name__ == "__main__":
    # Tests pass a free port because another local app may already use 8765.
    port = int(os.environ.get("MCP_FAKE_PORT", "8765"))
    mcp.run(transport="streamable-http", host="127.0.0.1", port=port)
