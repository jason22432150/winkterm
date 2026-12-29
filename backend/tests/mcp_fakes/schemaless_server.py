"""Minimal MCP server that lists one valid tool and tools without a usable `inputSchema`.

Written without the SDK, whose server always sends a schema.
"""

from __future__ import annotations

import json
import sys
from typing import Any

PING_SCHEMA = {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}

TOOLS = [
    {"name": "ping", "description": "Echo the text.", "inputSchema": PING_SCHEMA},
    {"name": "no_schema", "description": "Has no inputSchema."},
    {"name": "null_schema", "inputSchema": None},
]


def respond(message: dict[str, Any]) -> dict[str, Any] | None:
    """Return the JSON-RPC response to one message, or None for a notification."""
    if "id" not in message:
        return None
    method, params = message["method"], message.get("params") or {}
    reply: dict[str, Any] = {"jsonrpc": "2.0", "id": message["id"]}
    if method == "initialize":
        reply["result"] = {
            "protocolVersion": "2025-06-18",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "schemaless", "version": "1"},
        }
    elif method == "tools/list":
        reply["result"] = {"tools": TOOLS}
    elif method == "tools/call":
        text = f"{params['name']}:{json.dumps(params.get('arguments') or {})}"
        reply["result"] = {"content": [{"type": "text", "text": text}]}
    else:
        reply["error"] = {"code": -32601, "message": "Method not found"}
    return reply


if __name__ == "__main__":
    for line in sys.stdin:
        response = respond(json.loads(line))
        if response is not None:
            print(json.dumps(response), flush=True)
