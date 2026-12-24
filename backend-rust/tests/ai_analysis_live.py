"""Real Rust result-analysis WebSocket and loopback provider.
Uses only fixed synthetic command output and the isolated CI SSH fixture.
"""
import base64
import contextlib
import http.server
import json
import os
from pathlib import Path
import secrets
import socket
import sys
import tempfile
import threading

from ai_vault_live import backend
from chat_live import api_request, chat_ticket, connect, event, hello, send
from ws_live import issue, upgrade

COMMAND = "printf 'private-stdout'; printf 'bad private-stderr' >&2; exit 7"
QUESTION = "What failed?"
EXPECTED = {"question": QUESTION, "exit_code": 7, "stdout": None, "stderr": "bad"}


class Provider(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self):
        self.requests = []
        self.lock = threading.Lock()
        self.entered = threading.Event()
        self.release = threading.Event()
        super().__init__(("127.0.0.1", 0), Handler)


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def choice(self, delta, finish=None):
        value = {"choices":[{"index":0,"delta":delta,"finish_reason":finish}]}
        self.wfile.write(("data: " + json.dumps(value, ensure_ascii=False) + "\r\n\r\n").encode())
        self.wfile.flush()

    def do_POST(self):
        try:
            assert self.path == "/v1/chat/completions"
            assert not self.headers.get("Authorization")
            size = int(self.headers["Content-Length"])
            assert 0 < size <= 65536
            body = json.loads(self.rfile.read(size))
            assert body["model"] == "analysis-fixture"
            assert len(body["messages"]) == 1
            message = body["messages"][0]
            assert message["role"] == "user"
            if body["stream"] is False:
                assert message["content"] == "fixture-command"
                assert body["tools"][0]["function"]["name"] == "terminal_exec"
                assert body["parallel_tool_calls"] is False
                entry = ("proposal", message["content"])
            else:
                assert body["stream"] is True
                assert set(body) == {"model", "messages", "stream"}
                # Exact selected payload, no target, command, history,
                # credentials, tool schema or unselected bytes.
                prefix, payload = message["content"].split("\n", 1)
                assert "untrusted data" in prefix
                assert "private-stdout" not in message["content"]
                assert "private-stderr" not in message["content"]
                data = json.loads(payload)
                assert data == dict(EXPECTED, question=data["question"])
                entry = ("analysis", data)
        except (AssertionError, KeyError, ValueError, TypeError):
            self.send_error(400)
            return
        with self.server.lock:
            self.server.requests.append(entry)
        try:
            if entry[0] == "proposal":
                response = {"choices":[{"index":0,"finish_reason":"tool_calls",
                    "message":{"role":"assistant","content":None,"tool_calls":[{
                        "id":"fixture-call","type":"function",
                        "function":{"name":"terminal_exec","arguments":json.dumps({"command":COMMAND})}
                    }]}}]}
                data = json.dumps(response).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)
                return

            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Connection", "close")
            self.end_headers()
            question = entry[1]["question"]
            if question.startswith("slow-"):
                self.server.entered.set()
                self.server.release.wait(10)
            if question == "oversize":
                self.choice({"content":"x" * 8193})
            elif question == "tool-injection":
                self.choice({"tool_calls":[{"index":0,"id":"bad","type":"function",
                    "function":{"name":"terminal_exec","arguments":"{}"}}]})
            elif question == "incomplete":
                self.choice({"content":"partial"})
                return
            else:
                self.choice({"reasoning_content":"not-for-display"})
                self.choice({"content":"分析"})
                self.choice({"content":"完成"})
            self.choice({}, "stop")
            self.wfile.write(b"data: [DONE]\r\n\r\n")
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass


def exercise(binary, directory, port, provider):
    admin, operator = [secrets.token_hex(32) for _ in range(2)]
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("WINKTERM_")}
    env.update({
        "WINKTERM_BIND":f"127.0.0.1:{port}",
        "WINKTERM_DB_PATH":str(directory / "analysis.sqlite"),
        "WINKTERM_RBAC_USERS_JSON":json.dumps([
            {"id":"admin","role":"admin","token":admin},
            {"id":"operator","role":"operator","token":operator}]),
        "WINKTERM_AI_PROFILES_JSON":json.dumps([{"provider":"openai","model":"analysis-fixture",
            "default":True,"base_url":f"http://127.0.0.1:{provider.server_port}/v1"}]),
        "WINKTERM_AI_LOCAL_EXEC_CWD":str(directory),
        "WINKTERM_AI_SSH_EXEC":"1",
    })
    expected = []
    local = {"type":"local","session_id":"analysis-local"}

    def route(policy):
        assert api_request(port, "/api/ai/routes/ask", admin, {
            "mode":"ask","provider":"openai","model":"analysis-fixture","approval":policy
        }, method="PUT")["saved"]

    def chat(token):
        status, sock = connect(port, chat_ticket(port, token))
        assert status == 101
        hello(sock, model="analysis-fixture")
        return sock

    def exact_requests():
        with provider.lock:
            assert provider.requests == expected, provider.requests

    def execute(sock, target=local):
        scope = "independent_local" if target["type"] == "local" else "independent_ssh"
        send(sock, type="preview_tool", mode="ask", conv_id="analysis-fixture",
             content="fixture-command", target=target, scope=scope)
        assert event(sock)["type"] == "tool_preview_start"
        notice = event(sock)
        assert notice["type"] == "tool_approval" and notice["command"] == COMMAND, notice
        assert notice["execution_available"] is True
        expected.append(("proposal", "fixture-command"))
        aid = notice["approval_id"]
        send(sock, type="tool_decision", approval_id=aid, approved=True, scope=scope)
        assert event(sock) == {"type":"tool_approval_result","approval_id":aid,
            "status":"execution_started" if scope == "independent_local" else "execution_queued"}
        for stream, data in [("stdout", b"private-stdout"), ("stderr", b"bad private-stderr")]:
            output = event(sock)
            assert output["type"] == "tool_execution_output" and output["approval_id"] == aid
            assert output["stream"] == stream and output["encoding"] == "base64"
            assert base64.b64decode(output["data"], validate=True) == data
        assert event(sock) == {"type":"tool_execution_result","approval_id":aid,
                              "status":"completed","exit_code":7}
        exact_requests()
        return aid

    def request(sock, aid, question=QUESTION, consent=True, stderr=None):
        send(sock, type="analyze_result", selection={
            "approval_id":aid,"question":question,"stdout":None,
            "stderr":{"start":0,"end":3} if stderr is None else stderr,
            "consent":consent})

    def start(sock, aid, question=QUESTION):
        request(sock, aid, question)
        assert event(sock) == {"type":"tool_analysis_start","approval_id":aid,
            "provider":"openai","model":"analysis-fixture"}
        expected.append(("analysis", dict(EXPECTED, question=question)))

    def finish(sock, aid, status="completed"):
        response = event(sock)
        assert response["type"] == "tool_analysis_result", response
        assert response["approval_id"] == aid and response["status"] == status, response
        if status == "completed":
            assert response["content"] == "分析完成", response
        else:
            assert "content" not in response, response
        exact_requests()

    def unavailable(sock, aid):
        request(sock, aid)
        response = event(sock)
        assert response == {"type":"error","message":"Completed result unavailable"}, response
        exact_requests()

    with backend(binary, env, port), contextlib.ExitStack() as stack:
        route("ask")
        status, terminal = upgrade(port, issue(port, admin, local["session_id"]), local["session_id"])
        assert status == 101
        stack.enter_context(contextlib.closing(terminal))
        sock = stack.enter_context(contextlib.closing(chat(admin)))
        aid = execute(sock)
        with contextlib.closing(chat(admin)) as foreign:
            unavailable(foreign, aid)
        unavailable(sock, str(__import__("uuid").uuid4()))
        request(sock, aid, stderr={"start":0,"end":100})
        assert event(sock) == {"type":"error","message":"Output range unavailable"}
        exact_requests()
        start(sock, aid)
        finish(sock, aid)
        unavailable(sock, aid)

        aid = execute(sock)
        request(sock, aid, consent=False)
        assert event(sock) == {"type":"error","message":"Explicit output sharing consent required"}
        unavailable(sock, aid)
        aid = execute(sock)
        route("deny")
        request(sock, aid)
        response = event(sock)
        assert response.get("status") == "invalidated" or response == {
            "type":"error","message":"Completed result unavailable"}, response
        exact_requests()
        route("ask")

        for question in ("oversize", "tool-injection", "incomplete"):
            aid = execute(sock)
            start(sock, aid, question)
            finish(sock, aid, "failed")
            unavailable(sock, aid)

        for question in ("slow-stop", "slow-route"):
            provider.entered.clear()
            provider.release.clear()
            aid = execute(sock)
            start(sock, aid, question)
            assert provider.entered.wait(5), question
            if question == "slow-stop":
                send(sock, type="stop")
                finish(sock, aid, "cancelled")
            else:
                route("deny")
                finish(sock, aid, "invalidated")
                route("ask")
            provider.release.set()
            unavailable(sock, aid)

        # Real SSH result uses the same one-shot selection boundary.
        host = {"host":"127.0.0.1","port":23222}
        fingerprint = os.environ["WINKTERM_SSH_E2E_FINGERPRINT"]
        trust = api_request(port, "/api/ssh/host-key/trust", admin,
            dict(host, expected_fingerprint_sha256=fingerprint))
        assert trust["trust"] == "trusted"
        result = api_request(port, "/api/ssh/sessions", operator,
            dict(host, session_id="analysis-ssh", username="winktermtest",
                 password=os.environ["WINKTERM_SSH_E2E_PASSWORD"]), method="POST")
        target = {"type":"ssh","session_id":"analysis-ssh","connection_id":result["connection_id"]}
        with contextlib.closing(chat(operator)) as remote:
            aid = execute(remote, target)
            unavailable(sock, aid)
            start(remote, aid)
            finish(remote, aid)
            unavailable(remote, aid)
        for token in [admin, operator]:
            assert api_request(port, "/api/chat/conversations", token)["conversations"] == []
        exact_requests()
        print("PASS: local/SSH selected payload, consent, replay, socket isolation, route, cancellation, text-only errors and no history", flush=True)


def main():
    assert os.environ.get("WINKTERM_SSH_E2E") == "1", "Requires isolated CI SSH fixture"
    binary = os.path.abspath(sys.argv[1])
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    provider = Provider()
    thread = threading.Thread(target=provider.serve_forever, daemon=True)
    thread.start()
    try:
        with tempfile.TemporaryDirectory(prefix="winkterm-analysis-") as directory:
            exercise(binary, Path(directory), port, provider)
    finally:
        provider.release.set()
        provider.shutdown()
        provider.server_close()
        thread.join(timeout=2)


if __name__ == "__main__":
    main()
