from __future__ import annotations

import asyncio
import logging
import re
import time

from fastapi import WebSocket, WebSocketDisconnect

from backend.terminal.pty_manager import PtyManager
from backend.terminal.session_manager import get_session_manager, TerminalSession

# Configure logging
logger = logging.getLogger("ws_handler")
logging.basicConfig(
    level=logging.DEBUG,
    format="%(asctime)s [%(levelname)s] %(name)s: %(message)s",
)

# resize event format: ESC[8;rows;colst
_RESIZE_PATTERN = re.compile(r"\x1b\[8;(\d+);(\d+)t")
# Terminal query ANSI (DA/DA2/DSR/Window report, etc.): must be stripped before sending to xterm,
# otherwise xterm parses and replies again → the shell shows the reply as input in the prompt.
# Windows ConPTY/PSReadLine also often eats the ESC, leaving orphan fragments like [?1;2c.
_ESC = "\x1b"
_TERM_QUERY_PATTERN = re.compile(re.escape(_ESC) + r"\[[\?>=]?[\d;]*[cn]")
# PSReadLine splits the DA into colored [?1 + … + 2c; the inline SGR must be stripped along with it.
_ORPHAN_DA_PATTERN = re.compile(
    r"\[\?(?:(?:" + re.escape(_ESC) + r"\[[0-9;]*m)|[0-9;])+c"
)
# DA/mode queries emitted during xterm init should not be written to the PTY (Windows shell wrongly echoes them as [?1;2c).
_XTERM_TERM_QUERY_INPUT = re.compile(
    r"^" + re.escape(_ESC) + r"(?:\[[\?>=]?[\d;]*c|O)$"
)


def _sanitize_pty_output(text: str) -> str:
    """Strip terminal capability query responses to avoid showing them as visible text in xterm."""
    text = _TERM_QUERY_PATTERN.sub("", text)
    text = _ORPHAN_DA_PATTERN.sub("", text)
    return text


# Screen content response format: ESC[?9999;screen;<encoded_content>h
_SCREEN_CONTENT_PATTERN = re.compile(r"\x1b\[\?9999;screen;([^\x1b]*)h")
# Activate session: ESC[?9999;activateh
_ACTIVATE_PATTERN = re.compile(r"\x1b\[\?9999;activateh")


def _truncate(data: str, max_len: int = 100) -> str:
    """Truncate and escape control characters for log display."""
    escaped = data.encode("unicode_escape").decode("ascii")
    if len(escaped) > max_len:
        return escaped[:max_len] + "..."
    return escaped


class TerminalWSHandler:
    """WebSocket terminal handling: supports multiple sessions."""

    def __init__(
        self,
        websocket: WebSocket,
        session_id: str = "default",
        terminal_type: str = "local",
        ssh_connection_id: str | None = None,
        locale: str = "zh",
    ) -> None:
        self.ws = websocket
        self.session_id = session_id
        self.terminal_type = terminal_type
        self.ssh_connection_id = ssh_connection_id
        self.locale = locale
        self.session_manager = get_session_manager()
        self.session: TerminalSession | None = None
        self.pty: PtyManager | None = None
        self._start_time = time.time()
        self._msg_count = 0
        self._bytes_sent = 0
        self._bytes_received = 0
        self._closed = False
        self._send_tasks: set[asyncio.Task] = set()
        client = websocket.client or "unknown"
        logger.info(f"[INIT] 客户端连接: {client}, session_id: {session_id}, type: {terminal_type}")

    async def handle(self) -> None:
        await self.ws.accept()
        logger.info(f"[ACCEPT] WebSocket 已接受连接, session_id: {self.session_id}")

        # Create or get the session
        try:
            self.session = self.session_manager.create_session(self.session_id)
        except RuntimeError as exc:
            self._closed = True
            logger.info(f"[SHUTDOWN] Reject terminal connection {self.session_id}: {exc}")
            try:
                await self.ws.close(code=1012)
            except Exception:
                pass
            return
        self.pty = self.session.pty

        # Prefetch SSH connection config (return immediately if validation fails)
        ssh_config: dict | None = None
        if self.terminal_type == "ssh" and self.ssh_connection_id:
            from backend.ssh.connection_manager import SSHConnectionManager
            conn = SSHConnectionManager.get_connection(self.ssh_connection_id)
            if not conn:
                logger.error(f"[SPAWN SSH] SSH 连接不存在: {self.ssh_connection_id}")
                message = "SSH 連線不存在" if self.locale == "zh-TW" else "SSH 连接不存在"
                await self._send(f"\r\n\033[31m❌ {message}: {self.ssh_connection_id}\033[0m\r\n")
                return
            ssh_config = conn.to_dict()
            SSHConnectionManager.update_last_connected(self.ssh_connection_id)

        # pty spawn is deferred until resize events settle, starting with the final
        # cols/rows → the shell prompt renders at the correct width from the start.
        # debounce reason: early frontend fit first triggers sendResize with a transient small
        # cols (xterm css not fully laid out yet), then settles to the real width. Using the
        # first resize directly would make PowerShell PSReadLine draw the prompt at ~8 cols → "PS D:\Cz" truncation.
        self._pending_spawn: bool = not self.pty.is_alive()
        self._pending_ssh_config: dict | None = ssh_config if self._pending_spawn else None
        self._pending_replay: bytes | str | None = None
        self._spawn_dims: tuple[int, int] | None = None
        self._spawn_task: asyncio.Task | None = None
        if not self._pending_spawn:
            # pty already alive: reconnect / first open of an agent-created terminal.
            # Prefer the frontend-serialized screen_content (reconnect case); otherwise fall
            # back to the session-accumulated _raw (first open of agent terminal → show history).
            screen_replay = self.pty.get_screen_content()
            if screen_replay:
                self._pending_replay = screen_replay
            else:
                snap = self.session.snapshot(strip=False)
                raw_text = snap.get("output", "") if isinstance(snap, dict) else ""
                self._pending_replay = raw_text if raw_text else "__REDRAW__"
            # Attach the callback immediately so subsequent pty output is forwarded in real time
            self.pty.add_output_callback(self._on_pty_output)
            self.session.ensure_read_loop()

        # Activate this session (agent tools use the active session's PTY)
        self.session_manager.set_active_session(self.session_id)

        try:
            while True:
                # Receive text directly and pass through to the PTY
                data = await self.ws.receive_text()
                self._msg_count += 1
                self._bytes_received += len(data.encode("utf-8"))

                # Check whether this is a screen content response
                screen_match = _SCREEN_CONTENT_PATTERN.fullmatch(data)
                if screen_match:
                    from urllib.parse import unquote
                    content = unquote(screen_match.group(1))
                    self.pty.set_screen_content(content)
                    logger.debug(f"[SCREEN_CONTENT] 收到屏幕内容, 长度={len(content)}")
                    continue

                # Check whether this is an activate message
                if _ACTIVATE_PATTERN.fullmatch(data):
                    self.session_manager.set_active_session(self.session_id)
                    logger.debug(f"[ACTIVATE] 激活会话: {self.session_id}")
                    continue

                # Check whether this is a resize event
                match = _RESIZE_PATTERN.fullmatch(data)
                if match:
                    rows, cols = int(match.group(1)), int(match.group(2))
                    logger.debug(f"[RESIZE] rows={rows}, cols={cols}")
                    # Ignore abnormal transient small sizes (frontend transition state)
                    if cols < 20 or rows < 5:
                        logger.debug(f"[RESIZE] 忽略异常 size cols={cols} rows={rows}")
                        continue
                    if self._pending_spawn:
                        if self.session_manager.is_shutting_down():
                            logger.info(f"[SHUTDOWN] Skip delayed spawn for {self.session_id}")
                            return
                        # debounce: each resize resets the spawn timer; spawn with the final value once settled
                        self._spawn_dims = (cols, rows)
                        if self._spawn_task and not self._spawn_task.done():
                            self._spawn_task.cancel()
                        self._spawn_task = asyncio.create_task(self._spawn_after_settle(0.25))
                    else:
                        self.pty.resize(cols, rows)
                        # First resize arrived = xterm finished fit; now replay/redraw
                        if self._pending_replay is not None:
                            pending = self._pending_replay
                            self._pending_replay = None
                            if pending == "__REDRAW__":
                                # No screen snapshot; nudge the shell to redraw the prompt
                                self.pty.write(b"\r")
                            elif isinstance(pending, str):
                                await self._send(pending)
                else:
                    # Normal input; pass through to the PTY
                    if self._pending_spawn:
                        # pty not started yet (resize not settled); drop input to avoid NPE
                        logger.warning(f"[INPUT] pty 未启动,丢弃输入 len={len(data)}")
                        continue
                    logger.debug(f"[INPUT] len={len(data)} data={_truncate(data)}")
                    if _XTERM_TERM_QUERY_INPUT.fullmatch(data):
                        logger.debug("[INPUT] 忽略 xterm 终端能力查询")
                        continue
                    self.pty.write(data.encode("utf-8"))

        except WebSocketDisconnect:
            logger.info(f"[DISCONNECT] 客户端断开, session_id={self.session_id}, 统计: msgs={self._msg_count}, "
                        f"rx={self._bytes_received}B, tx={self._bytes_sent}B, "
                        f"duration={time.time() - self._start_time:.1f}s")
        except Exception as exc:
            logger.exception(f"[ERROR] 异常: {exc}")
        finally:
            # WS disconnect does not close the session; keep the pty + read loop alive (held by the session).
            # The session is reclaimed when the user explicitly deletes the tab (DELETE /api/sessions/{id}) or by TTL.
            self._closed = True
            spawn_task = self._spawn_task
            if spawn_task and not spawn_task.done():
                spawn_task.cancel()
                await asyncio.gather(spawn_task, return_exceptions=True)
            self._pending_spawn = False
            if self.pty:
                self.pty.remove_output_callback(self._on_pty_output)
            pending_sends = list(self._send_tasks)
            for task in pending_sends:
                task.cancel()
            if pending_sends:
                await asyncio.gather(*pending_sends, return_exceptions=True)
            logger.debug(f"[CLEANUP] WS 断开但 session {self.session_id} 保活")

    async def _spawn_after_settle(self, delay: float) -> None:
        """Start the pty with the final cols/rows after resize events settle. Each new
        resize cancels and recreates this task, so only the last one reaches spawn, avoiding early transient small cols.
        """
        try:
            await asyncio.sleep(delay)
        except asyncio.CancelledError:
            return
        if (
            self._closed
            or self.session_manager.is_shutting_down()
            or self.session_manager.get_session(self.session_id) is not self.session
        ):
            self._pending_spawn = False
            logger.info(f"[SPAWN] Cancelled stale delayed spawn for {self.session_id}")
            return
        if not self._pending_spawn or self._spawn_dims is None:
            return
        cols, rows = self._spawn_dims
        self._pending_spawn = False
        try:
            self.pty.spawn(cols=cols, rows=rows, ssh_config=self._pending_ssh_config)
            logger.info(f"[SPAWN] pty 启动 cols={cols} rows={rows} pid={getattr(self.pty, '_pid', 'N/A')}")
        except Exception as e:
            logger.exception(f"[SPAWN] 启动失败: {e}")
            message = "终端启动失败"
            detail = str(e)
            if self.locale == "zh-TW":
                message = "終端機啟動失敗"
                if detail == "SSH 认证失败：用户名或密码错误":
                    detail = "SSH 驗證失敗：使用者名稱或密碼錯誤"
                elif detail.startswith("SSH 连接失败："):
                    detail = "SSH 連線失敗：" + detail.removeprefix("SSH 连接失败：")
            await self._send(f"\r\n\033[31m❌ {message}: {detail}\033[0m\r\n")
            return
        self.pty.add_output_callback(self._on_pty_output)
        self.session.ensure_read_loop()

    def _on_pty_output(self, data: bytes) -> None:
        """PTY output callback: send directly to the WebSocket."""
        if self._closed:
            return
        text = data.decode(errors="replace")
        self._bytes_sent += len(data)
        # logger.debug(f"[OUTPUT] len={len(data)} data={_truncate(text)}")
        task = asyncio.create_task(self._send(text))
        self._send_tasks.add(task)
        task.add_done_callback(self._send_tasks.discard)

    async def _send(self, text: str) -> None:
        if self._closed:
            return
        text = _sanitize_pty_output(text)
        try:
            await self.ws.send_text(text)
        except Exception as e:
            if not self._closed:
                logger.warning(f"[SEND_FAIL] 发送失败: {e}")
