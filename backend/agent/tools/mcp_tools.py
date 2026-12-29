"""LangChain wrappers around cached MCP tools."""

from __future__ import annotations

from typing import Any

from langchain_core.tools import BaseTool

from backend.agent.mcp_manager import get_mcp_manager
from backend.agent.tools.truncate import truncate_tool_result


class McpTool(BaseTool):
    """One MCP tool, with the server's JSON schema passed to the model unchanged.

    `args_schema` is a plain dict: converting it to a Pydantic model would lose
    nested types and send omitted optional arguments as null. This is not a
    `StructuredTool` because that class reserves the argument names `config`
    and `run_manager`, which an MCP tool may use for its own parameters.
    """

    def _run(self, /, **arguments: Any) -> Any:
        raise NotImplementedError("MCP tools can only be called asynchronously")

    async def _arun(self, /, **arguments: Any) -> Any:
        result = await get_mcp_manager().call_tool(self.name, arguments)
        return truncate_tool_result(result)


def build_mcp_langchain_tools() -> list:
    """Return one LangChain tool for each tool of the connected MCP servers."""
    return [
        McpTool(
            name=spec.exposed_name,
            description=spec.description or spec.exposed_name,
            args_schema=spec.input_schema,
        )
        for spec in get_mcp_manager().cached_tools()
    ]
