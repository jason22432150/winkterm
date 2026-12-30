"""Per-chat diagnostic language; never transform user or shell output."""
from contextvars import ContextVar

diagnostic_locale: ContextVar[str] = ContextVar("diagnostic_locale", default="zh")


def diagnostic(simplified: str, traditional: str) -> str:
    return traditional if diagnostic_locale.get() == "zh-TW" else simplified
