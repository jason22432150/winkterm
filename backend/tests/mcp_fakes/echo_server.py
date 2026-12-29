from mcp.server import MCPServer

mcp = MCPServer("echo")


@mcp.tool()
def ping(text: str) -> str:
    """Return pong plus the input text."""
    return f"pong:{text}"


if __name__ == "__main__":
    mcp.run()
