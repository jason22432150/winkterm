import asyncio
import json

import pytest

from backend.agent.cursor_acp import CursorAcpClient, CursorAcpError

# Real Cursor ACP payload sequence observed for winkterm ping in Task 1.
WINKTERM_PING_UPDATES = [
    {
        "sessionUpdate": "tool_call",
        "toolCallId": "call_ping_1",
        "title": "MCP: tool",
        "rawInput": {},
        "status": "pending",
    },
    {
        "sessionUpdate": "tool_call_update",
        "toolCallId": "call_ping_1",
        "title": "winkterm: ping",
        "rawInput": {
            "providerIdentifier": "winkterm",
            "toolName": "ping",
            "args": {"text": "gate-followup-ping"},
        },
    },
    {
        "sessionUpdate": "tool_call_update",
        "toolCallId": "call_ping_1",
        "status": "completed",
        "rawOutput": {"success": True},
    },
]

# Real Cursor ACP payload sequence observed for builtin Read File.
READ_FILE_UPDATES = [
    {
        "sessionUpdate": "tool_call",
        "toolCallId": "call_read_1",
        "title": "Read File",
        "rawInput": {},
        "status": "pending",
    },
    {
        "sessionUpdate": "tool_call_update",
        "toolCallId": "call_read_1",
        "title": "Read gate-wsdisable-edit.txt",
        "rawInput": {"path": "gate-wsdisable-edit.txt"},
    },
    {
        "sessionUpdate": "tool_call_update",
        "toolCallId": "call_read_1",
        "status": "completed",
        "rawOutput": {"contents": "ok"},
    },
]


class FakeStdin:
    def __init__(self, proc):
        self.proc = proc

    def write(self, data):
        if isinstance(data, bytes):
            data = data.decode()
        msg = json.loads(data)
        self.proc.inbox.append(msg)
        method = msg.get("method")
        req_id = msg.get("id")
        if self.proc.hang_requests:
            return
        if method == "initialize":
            self.proc.outbox.append({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "authMethods": [{"id": "cursor_login"}],
                    "agentCapabilities": {"mcpCapabilities": {"http": True, "sse": True}},
                },
            })
        elif method == "authenticate":
            if self.proc.fail_auth:
                self.proc.outbox.append({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {"code": -32000, "message": "auth failed"},
                })
            else:
                self.proc.outbox.append({"jsonrpc": "2.0", "id": req_id, "result": {}})
        elif method == "session/new":
            self.proc.outbox.append({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "sessionId": "s1",
                    "configOptions": [
                        {"id": "model", "options": [{"value": "composer-2.5[fast=true]"}]},
                    ],
                },
            })
        elif method in {"session/set_mode", "session/set_config_option"}:
            self.proc.outbox.append({"jsonrpc": "2.0", "id": req_id, "result": {}})
        elif method == "session/prompt":
            prompt_text = ""
            prompt = (msg.get("params") or {}).get("prompt") or []
            if prompt and isinstance(prompt[0], dict):
                prompt_text = str(prompt[0].get("text") or "")
            if prompt_text == "Call winkterm ping":
                updates = WINKTERM_PING_UPDATES
            elif prompt_text == "Read the gate file":
                updates = READ_FILE_UPDATES
            elif prompt_text == "Finish without updates":
                updates = []
            else:
                updates = None
            if updates is not None:
                for update in updates:
                    self.proc.outbox.append({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {"update": update},
                    })
            else:
                self.proc.outbox.append({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {"update": {"sessionUpdate": "agent_thought_chunk", "content": {"text": "think"}}},
                })
                self.proc.outbox.append({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"text": "OK"}}},
                })
            self.proc.outbox.append({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {"stopReason": "end_turn"},
            })
        elif method == "session/request_permission":
            pass

    async def drain(self):
        return None

    def close(self):
        return None

    async def wait_closed(self):
        return None


class FakeStdout:
    def __init__(self, proc, box_name="outbox"):
        self.proc = proc
        self.box_name = box_name

    async def readline(self):
        # Real StreamReader.readline waits for a line or EOF. Returning b""
        # on an idle outbox would make the ACP reader treat the pipe as closed.
        box = getattr(self.proc, self.box_name)
        while not box:
            if (
                self.proc.killed
                or self.proc.returncode is not None
                or (self.box_name == "outbox" and self.proc.stdout_eof)
                or (self.box_name == "errbox" and self.proc.stderr_eof)
            ):
                return b""
            if self.box_name == "outbox" and self.proc.overrun_stdout:
                raise asyncio.LimitOverrunError("separator is not found, and chunk exceed the limit", 65536)
            await asyncio.sleep(0)
        item = box.pop(0)
        if isinstance(item, bytes):
            return item
        return (json.dumps(item) + "\n").encode()


class FakeProc:
    def __init__(self, fail_auth=False):
        self.inbox = []
        self.outbox = []
        self.errbox = []
        self.fail_auth = fail_auth
        self.hang_requests = False
        self.stdout_eof = False
        self.stderr_eof = False
        self.overrun_stdout = False
        self.stdin = FakeStdin(self)
        self.stdout = FakeStdout(self, "outbox")
        self.stderr = FakeStdout(self, "errbox")
        self.returncode = None
        self.killed = False

    def kill(self):
        self.killed = True
        self.returncode = 0

    async def wait(self):
        # Yield so a cancelling close() caller can interrupt wait() before cleanup.
        await asyncio.sleep(0)
        return 0


@pytest.mark.asyncio
async def test_acp_authenticate_and_prompt(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        fake.argv = args
        fake.kwargs = kwargs
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    await client.authenticate()
    session = await client.new_session(mcp_servers=[])
    await client.set_mode(session["sessionId"], "ask")
    await client.set_model(session["sessionId"], "composer-2.5[fast=true]")
    events = []
    async for event in client.prompt(session["sessionId"], "Reply with exactly: OK"):
        events.append(event)
    await client.close()
    assert session["sessionId"] == "s1"
    assert {"type": "thinking", "content": "think"} in events
    assert {"type": "token", "content": "OK"} in events
    assert fake.argv[:5] == ("/tmp/agent", "--trust", "--workspace", "/tmp/ws", "acp")
    assert any(
        item.get("method") == "authenticate" and item.get("params", {}).get("methodId") == "cursor_login"
        for item in fake.inbox
    )
    assert fake.killed is True


@pytest.mark.asyncio
async def test_acp_authenticate_failure_raises(monkeypatch):
    fake = FakeProc(fail_auth=True)

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    with pytest.raises(CursorAcpError, match="auth failed"):
        await client.authenticate()
    await client.close()


@pytest.mark.asyncio
async def test_acp_cancel_sends_session_cancel(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    await client.authenticate()
    session = await client.new_session([])
    await client.cancel(session["sessionId"])
    await client.close()
    assert any(item.get("method") == "session/cancel" for item in fake.inbox)


@pytest.mark.asyncio
async def test_acp_permission_allows_mcp_and_rejects_builtin(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client._handle_client_request({
        "jsonrpc": "2.0",
        "id": 99,
        "method": "session/request_permission",
        "params": {"toolCall": {"title": "Edit File", "kind": "edit"}},
    })
    await client._handle_client_request({
        "jsonrpc": "2.0",
        "id": 100,
        "method": "session/request_permission",
        "params": {"toolCall": {"title": "winkterm: ping", "kind": "other"}},
    })
    replies = [item for item in fake.inbox if item.get("id") in {99, 100}]
    assert replies[0]["result"]["outcome"]["optionId"] == "reject-once"
    assert replies[1]["result"]["outcome"]["optionId"] == "allow-once"
    await client.close()


@pytest.mark.asyncio
async def test_acp_maps_real_winkterm_tool_sequence(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    await client.authenticate()
    session = await client.new_session([])
    events = []
    async for event in client.prompt(session["sessionId"], "Call winkterm ping"):
        events.append(event)
    await client.close()
    tool_events = [event for event in events if event.get("type") in {"tool_start", "tool_end"}]
    assert tool_events[0] == {"type": "tool_start", "tool": "ping", "args": {"text": "gate-followup-ping"}}
    assert tool_events[1]["type"] == "tool_end"
    assert tool_events[1]["tool"] == "ping"
    assert tool_events[0]["tool"] == tool_events[1]["tool"]
    assert not any(event.get("tool") in {"MCP: tool", "tool"} for event in tool_events)


@pytest.mark.asyncio
async def test_acp_maps_real_read_file_tool_sequence(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    await client.authenticate()
    session = await client.new_session([])
    events = []
    async for event in client.prompt(session["sessionId"], "Read the gate file"):
        events.append(event)
    await client.close()
    tool_events = [event for event in events if event.get("type") in {"tool_start", "tool_end"}]
    assert len(tool_events) == 2
    assert tool_events[0]["type"] == "tool_start"
    assert tool_events[1]["type"] == "tool_end"
    assert tool_events[0]["tool"] == tool_events[1]["tool"]
    assert tool_events[0]["tool"] == "Read File"
    assert tool_events[0]["args"] == {"path": "gate-wsdisable-edit.txt"}


@pytest.mark.asyncio
async def test_acp_spawn_raises_stdout_limit(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        fake.kwargs = kwargs
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.close()
    assert fake.kwargs.get("limit", 65536) > 65536


@pytest.mark.asyncio
async def test_acp_limit_overrun_raises(monkeypatch):
    fake = FakeProc()
    fake.hang_requests = True
    fake.overrun_stdout = True

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    with pytest.raises(CursorAcpError, match="stream limit"):
        await client.initialize()
    await client.close()


@pytest.mark.asyncio
async def test_acp_stdout_eof_fails_pending_request(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    fake.hang_requests = True
    pending = asyncio.create_task(client.authenticate())
    await asyncio.sleep(0)
    fake.stdout_eof = True
    with pytest.raises(CursorAcpError):
        await asyncio.wait_for(pending, timeout=2)
    await client.close()


@pytest.mark.asyncio
async def test_acp_drains_stderr(monkeypatch):
    fake = FakeProc()
    fake.errbox.append(b"acp stderr line\n")

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    for _ in range(50):
        if not fake.errbox:
            break
        await asyncio.sleep(0)
    await client.close()
    assert fake.errbox == []


@pytest.mark.asyncio
async def test_acp_request_timeout_raises_acp_error(monkeypatch):
    fake = FakeProc()
    fake.hang_requests = True

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    monkeypatch.setattr("backend.agent.cursor_acp.REQUEST_TIMEOUT", 0.05)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    with pytest.raises(CursorAcpError, match="timed out"):
        await client.initialize()
    await client.close()


@pytest.mark.asyncio
async def test_acp_close_awaits_reader_task(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    reader = client._reader_task
    await client.close()
    assert reader is not None
    assert reader.done()


@pytest.mark.asyncio
async def test_acp_close_propagates_caller_cancellation(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    await client.authenticate()
    fake.hang_requests = True
    pending = asyncio.create_task(client.authenticate())
    for _ in range(50):
        if any(item.get("method") == "authenticate" for item in fake.inbox[2:]):
            break
        await asyncio.sleep(0)

    wait_entered = asyncio.Event()
    finish_wait = asyncio.Event()

    async def hanging_wait():
        wait_entered.set()
        await finish_wait.wait()
        return 0

    fake.wait = hanging_wait

    close_task = asyncio.create_task(client.close())
    try:
        await asyncio.wait_for(wait_entered.wait(), timeout=2)
        close_task.cancel()
        finish_wait.set()
        with pytest.raises(asyncio.CancelledError):
            await asyncio.wait_for(close_task, timeout=2)
        assert close_task.cancelled()
        assert fake.killed is True
        assert client._stderr_task is None or client._stderr_task.done()
        with pytest.raises(CursorAcpError):
            await asyncio.wait_for(pending, timeout=1)
        with pytest.raises(CursorAcpError):
            await asyncio.wait_for(client.initialize(), timeout=2)
    finally:
        finish_wait.set()
        if not pending.done():
            pending.cancel()
            try:
                await asyncio.wait_for(pending, timeout=1)
            except (asyncio.CancelledError, asyncio.TimeoutError, CursorAcpError):
                pass
        if not close_task.done():
            close_task.cancel()
            try:
                await asyncio.wait_for(close_task, timeout=1)
            except (asyncio.CancelledError, asyncio.TimeoutError):
                pass
        if client._reader_task is not None and not client._reader_task.done():
            client._reader_task.cancel()
            try:
                await asyncio.wait_for(client._reader_task, timeout=1)
            except (asyncio.CancelledError, asyncio.TimeoutError):
                pass


@pytest.mark.asyncio
async def test_acp_prompt_cancel_stops_session_prompt_task(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    await client.authenticate()
    session = await client.new_session([])
    fake.hang_requests = True

    prompt_tasks = []
    original_request = client.request

    async def tracking_request(method, params, timeout=None):
        if method == "session/prompt":
            prompt_tasks.append(asyncio.current_task())
        return await original_request(method, params, timeout)

    client.request = tracking_request

    async def consume():
        async for _event in client.prompt(session["sessionId"], "Hang until cancelled"):
            pass

    consumer = asyncio.create_task(consume())
    try:
        for _ in range(50):
            if prompt_tasks:
                break
            await asyncio.sleep(0)
        assert prompt_tasks
        consumer.cancel()
        with pytest.raises(asyncio.CancelledError):
            await asyncio.wait_for(consumer, timeout=2)
        assert consumer.cancelled()
        prompt_task = prompt_tasks[0]
        assert prompt_task is not None
        assert prompt_task.done()
    finally:
        if not consumer.done():
            consumer.cancel()
            try:
                await asyncio.wait_for(consumer, timeout=1)
            except (asyncio.CancelledError, asyncio.TimeoutError):
                pass
        await client.close()


@pytest.mark.asyncio
async def test_acp_prompt_keeps_update_taken_during_getter_cancel(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    await client.initialize()
    await client.authenticate()
    session = await client.new_session([])

    real_wait = asyncio.wait
    injected = {"done": False}

    async def wait_then_let_getter_take_update(aws, return_when=asyncio.ALL_COMPLETED):
        done, pending = await real_wait(aws, return_when=return_when)
        # After wait() reports prompt complete, let getter consume the last update
        # before prompt() cancels or inspects the getter.
        if pending and not injected["done"]:
            injected["done"] = True
            await client._updates.put({
                "sessionUpdate": "agent_message_chunk",
                "content": {"text": "LAST"},
            })
            await asyncio.sleep(0)
        return done, pending

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.wait", wait_then_let_getter_take_update)
    events = []
    async for event in client.prompt(session["sessionId"], "Finish without updates"):
        events.append(event)
    await client.close()
    assert {"type": "token", "content": "LAST"} in events


@pytest.mark.asyncio
async def test_acp_close_survives_reader_decode_failure(monkeypatch):
    fake = FakeProc()

    async def fake_spawn(*args, **kwargs):
        return fake

    monkeypatch.setattr("backend.agent.cursor_acp.asyncio.create_subprocess_exec", fake_spawn)
    client = CursorAcpClient()
    await client.start("/tmp/agent", "/tmp/ws")
    fake.outbox.append(b"\xff\xfe not-utf8\n")
    reader = client._reader_task
    for _ in range(50):
        if reader is not None and reader.done():
            break
        await asyncio.sleep(0)
    await client.close()
    assert reader is not None
    assert reader.done()



