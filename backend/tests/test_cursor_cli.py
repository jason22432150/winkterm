import io
import subprocess
import threading
import time

import pytest

from backend.agent import cursor_cli
from backend.agent.cursor_cli import (
    _read_login_url,
    cancel_cursor_login,
    cursor_login_snapshot,
    extract_login_url,
    find_cursor_cli,
    parse_cursor_models_output,
    parse_cursor_status_json,
    redact_login_url,
    start_cursor_login,
)


SAMPLE = """Available models

auto - Auto (current, default)
gpt-5.3-codex-low - Codex 5.3 Low
composer-2.5 - Composer 2.5
claude-opus-5-high - Claude Opus 5 1M
"""


def test_parse_cursor_models_output_reads_id_and_name():
    models = parse_cursor_models_output(SAMPLE)
    assert [m["id"] for m in models] == [
        "auto",
        "gpt-5.3-codex-low",
        "composer-2.5",
        "claude-opus-5-high",
    ]
    assert models[0]["name"] == "Auto (current, default)"
    assert models[2]["provider"] == "cursor"


def test_parse_cursor_models_output_skips_noise_and_duplicates():
    text = "Available models\n\nnot-a-model\nauto - Auto\nauto - Auto again\n"
    models = parse_cursor_models_output(text)
    assert models == [{"id": "auto", "name": "Auto", "provider": "cursor"}]


def test_find_cursor_cli_prefers_cursor_agent(monkeypatch):
    seen = []

    def fake_which(name, path=None):
        seen.append(name)
        if name == "cursor-agent":
            return "/opt/homebrew/bin/cursor-agent"
        return "/opt/homebrew/bin/agent"

    monkeypatch.setattr("backend.agent.cursor_cli.shutil.which", fake_which)
    assert find_cursor_cli() == "/opt/homebrew/bin/cursor-agent"
    assert seen[0] == "cursor-agent"


def test_parse_cursor_status_json_reads_authenticated_flag():
    parsed = parse_cursor_status_json(
        '{"isAuthenticated": true, "status": "authenticated", "hasAccessToken": true}'
    )
    assert parsed["logged_in"] is True
    assert "hasAccessToken" not in parsed
    assert parsed["message"] == "Logged in with Cursor CLI"


def test_parse_cursor_status_json_false_when_logged_out():
    parsed = parse_cursor_status_json('{"isAuthenticated": false}')
    assert parsed["logged_in"] is False
    assert parsed["message"] == "Cursor CLI is not logged in"


def test_extract_login_url_reads_https_link():
    text = (
        "Open a browser and navigate to this link:\n"
        "https://cursor.com/loginDeepControl?challenge=abc&uuid=xyz\n"
    )
    assert extract_login_url(text).startswith("https://cursor.com/loginDeepControl")


def test_redact_login_url_drops_query():
    url = "https://cursor.com/loginDeepControl?challenge=abc&uuid=xyz"
    assert redact_login_url(url) == "https://cursor.com/loginDeepControl"


class _FakeLoginStdout:
    def __init__(self, text: str):
        self._buf = io.StringIO(text)

    def readline(self):
        return self._buf.readline()


class _HangingStdout:
    """Simulate a CLI that never writes a newline."""

    def readline(self):
        time.sleep(30)
        return "still-waiting"


class _DelayedLoginStdout:
    def __init__(self, text: str, delay: float):
        self._text = text
        self._delay = delay
        self._sent = False

    def readline(self):
        if self._sent:
            time.sleep(30)
            return ""
        time.sleep(self._delay)
        self._sent = True
        return self._text


class _FakeLoginProc:
    def __init__(self, output: str):
        self.stdout = _FakeLoginStdout(output)
        self.returncode = None
        self.killed = False
        self.args = None
        self.env = None

    def poll(self):
        return self.returncode

    def kill(self):
        self.killed = True
        self.returncode = -9


@pytest.fixture
def reset_cursor_login():
    yield
    cancel_cursor_login()
    with cursor_cli._login_lock:
        cursor_cli._login_proc = None
        cursor_cli._login_state.update(
            {"active": False, "auth_url": "", "state": "idle", "message": ""}
        )
        cursor_cli._reset_login_stdout_locked()


def test_start_cursor_login_returns_already_logged_in(monkeypatch, reset_cursor_login):
    spawned = {"n": 0}

    def fake_popen(*args, **kwargs):
        spawned["n"] += 1
        raise AssertionError("login process should not start when already logged in")

    monkeypatch.setattr(
        "backend.agent.cursor_cli.cursor_cli_status",
        lambda binary: {"logged_in": True, "message": "Logged in with Cursor CLI"},
    )
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    result = start_cursor_login("/tmp/agent")
    assert result["already_logged_in"] is True
    assert result["state"] == "done"
    assert spawned["n"] == 0


def test_start_cursor_login_uses_no_open_browser_and_extracts_url(
    monkeypatch, reset_cursor_login, caplog
):
    captured = {}

    def fake_popen(args, **kwargs):
        captured["args"] = args
        captured["env"] = kwargs.get("env") or {}
        return _FakeLoginProc(
            "Open a browser and navigate to this link:\n"
            "https://cursor.com/loginDeepControl?challenge=abc&uuid=xyz\n"
        )

    monkeypatch.setattr(
        "backend.agent.cursor_cli.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    with caplog.at_level("INFO", logger="agent.cursor"):
        result = start_cursor_login("/tmp/agent")
    assert captured["args"] == ["/tmp/agent", "login"]
    assert captured["env"].get("NO_OPEN_BROWSER") == "1"
    assert result["already_logged_in"] is False
    assert result["state"] == "pending"
    assert result["auth_url"].startswith("https://cursor.com/loginDeepControl")
    assert "challenge=abc" not in caplog.text
    assert "https://cursor.com/loginDeepControl" in caplog.text
    snapshot = cursor_login_snapshot()
    assert snapshot["active"] is True
    assert snapshot["auth_url"] == result["auth_url"]


def test_start_cursor_login_does_not_spawn_second_process(monkeypatch, reset_cursor_login):
    spawned = {"n": 0}

    def fake_popen(args, **kwargs):
        spawned["n"] += 1
        return _FakeLoginProc(
            "https://cursor.com/loginDeepControl?challenge=abc\n"
        )

    monkeypatch.setattr(
        "backend.agent.cursor_cli.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    first = start_cursor_login("/tmp/agent")
    second = start_cursor_login("/tmp/agent")
    assert spawned["n"] == 1
    assert second["auth_url"] == first["auth_url"]
    assert second["state"] == "pending"


def test_cancel_cursor_login_kills_active_process(monkeypatch, reset_cursor_login):
    proc_holder = {}

    def fake_popen(args, **kwargs):
        proc = _FakeLoginProc("https://cursor.com/loginDeepControl?challenge=abc\n")
        proc_holder["proc"] = proc
        return proc

    monkeypatch.setattr(
        "backend.agent.cursor_cli.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    start_cursor_login("/tmp/agent")
    cancel_cursor_login()
    assert proc_holder["proc"].killed is True
    snapshot = cursor_login_snapshot()
    assert snapshot["active"] is False
    assert snapshot["state"] == "cancelled"


def test_read_login_url_times_out_when_stdout_never_yields_newline():
    proc = _FakeLoginProc("")
    proc.stdout = _HangingStdout()
    result = {"url": None}

    worker = threading.Thread(
        target=lambda: result.update(url=_read_login_url(proc, timeout=0.2)),
        daemon=True,
    )
    started = time.time()
    worker.start()
    worker.join(1.0)
    assert worker.is_alive() is False
    assert time.time() - started < 1.0
    assert result["url"] == ""


def test_start_cursor_login_updates_auth_url_when_cli_prints_late(
    monkeypatch, reset_cursor_login, caplog
):
    proc_holder = {}

    def fake_popen(args, **kwargs):
        proc = _FakeLoginProc("")
        proc.stdout = _DelayedLoginStdout(
            "https://cursor.com/loginDeepControl?challenge=late&uuid=xyz\n",
            delay=0.45,
        )
        proc_holder["proc"] = proc
        return proc

    monkeypatch.setattr(cursor_cli, "LOGIN_URL_WAIT", 0.15, raising=False)
    monkeypatch.setattr(
        "backend.agent.cursor_cli.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    with caplog.at_level("INFO", logger="agent.cursor"):
        started = time.time()
        result = start_cursor_login("/tmp/agent")
        assert time.time() - started < 0.4
        assert result["state"] == "pending"
        assert result["auth_url"] == ""
        deadline = time.time() + 2.0
        snapshot = cursor_login_snapshot()
        while time.time() < deadline and not snapshot.get("auth_url"):
            time.sleep(0.05)
            snapshot = cursor_login_snapshot()
    assert snapshot["auth_url"].startswith("https://cursor.com/loginDeepControl")
    assert "challenge=late" not in caplog.text
    assert "https://cursor.com/loginDeepControl" in caplog.text
    assert proc_holder["proc"].killed is False


def _wait_for_login_state(expected: str, timeout: float = 3.0) -> dict:
    deadline = time.time() + timeout
    snapshot = cursor_login_snapshot()
    while time.time() < deadline and snapshot.get("state") != expected:
        time.sleep(0.05)
        snapshot = cursor_login_snapshot()
    return snapshot


def test_watch_login_success_ends_process(monkeypatch, reset_cursor_login):
    proc_holder = {}
    logged_in = {"value": False}

    def fake_popen(args, **kwargs):
        proc = _FakeLoginProc("https://cursor.com/loginDeepControl?challenge=abc\n")
        proc_holder["proc"] = proc
        return proc

    monkeypatch.setattr(
        "backend.agent.cursor_cli.cursor_cli_status",
        lambda binary: {
            "logged_in": logged_in["value"],
            "message": "Logged in with Cursor CLI" if logged_in["value"] else "Cursor CLI is not logged in",
        },
    )
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    start_cursor_login("/tmp/agent")
    logged_in["value"] = True
    snapshot = _wait_for_login_state("done")
    assert snapshot["state"] == "done"
    assert snapshot["active"] is False
    assert proc_holder["proc"].killed is True


def test_watch_login_timeout_ends_process(monkeypatch, reset_cursor_login):
    proc_holder = {}

    def fake_popen(args, **kwargs):
        proc = _FakeLoginProc("https://cursor.com/loginDeepControl?challenge=abc\n")
        proc_holder["proc"] = proc
        return proc

    monkeypatch.setattr(cursor_cli, "LOGIN_TIMEOUT", 1)
    monkeypatch.setattr(
        "backend.agent.cursor_cli.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    start_cursor_login("/tmp/agent")
    snapshot = _wait_for_login_state("error", timeout=3.0)
    assert snapshot["state"] == "error"
    assert snapshot["active"] is False
    assert "timed out" in (snapshot.get("message") or "")
    assert proc_holder["proc"].killed is True


def test_watch_login_process_exit_ends_job(monkeypatch, reset_cursor_login):
    proc_holder = {}

    def fake_popen(args, **kwargs):
        proc = _FakeLoginProc("https://cursor.com/loginDeepControl?challenge=abc\n")
        proc_holder["proc"] = proc
        return proc

    monkeypatch.setattr(
        "backend.agent.cursor_cli.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    start_cursor_login("/tmp/agent")
    proc_holder["proc"].returncode = 1
    snapshot = _wait_for_login_state("error")
    assert snapshot["state"] == "error"
    assert snapshot["active"] is False


def test_watch_login_keeps_polling_after_status_timeout(monkeypatch, reset_cursor_login):
    proc_holder = {}
    calls = {"n": 0}

    def fake_popen(args, **kwargs):
        proc = _FakeLoginProc("https://cursor.com/loginDeepControl?challenge=abc\n")
        proc_holder["proc"] = proc
        return proc

    def fake_status(binary):
        calls["n"] += 1
        if calls["n"] == 1:
            return {"logged_in": False, "message": "Cursor CLI is not logged in"}
        if calls["n"] < 4:
            raise subprocess.TimeoutExpired(cmd=[binary, "status"], timeout=15)
        return {"logged_in": True, "message": "Logged in with Cursor CLI"}

    monkeypatch.setattr("backend.agent.cursor_cli.cursor_cli_status", fake_status)
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    start_cursor_login("/tmp/agent")
    snapshot = _wait_for_login_state("done")
    assert snapshot["state"] == "done"
    assert snapshot["active"] is False
    assert proc_holder["proc"].killed is True


def test_watch_login_status_oserror_still_times_out(monkeypatch, reset_cursor_login):
    proc_holder = {}
    calls = {"n": 0}

    def fake_popen(args, **kwargs):
        proc = _FakeLoginProc("https://cursor.com/loginDeepControl?challenge=abc\n")
        proc_holder["proc"] = proc
        return proc

    def fake_status(binary):
        calls["n"] += 1
        if calls["n"] == 1:
            return {"logged_in": False, "message": "Cursor CLI is not logged in"}
        raise OSError("status unavailable")

    monkeypatch.setattr(cursor_cli, "LOGIN_TIMEOUT", 1)
    monkeypatch.setattr("backend.agent.cursor_cli.cursor_cli_status", fake_status)
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    start_cursor_login("/tmp/agent")
    snapshot = _wait_for_login_state("error", timeout=3.0)
    assert snapshot["state"] == "error"
    assert snapshot["active"] is False
    assert "timed out" in (snapshot.get("message") or "")
    assert proc_holder["proc"].killed is True


def test_watch_login_process_exit_rechecks_logged_in(monkeypatch, reset_cursor_login):
    proc_holder = {}
    exited = {"value": False}
    reads_after_exit = {"n": 0}

    def fake_popen(args, **kwargs):
        proc = _FakeLoginProc("https://cursor.com/loginDeepControl?challenge=abc\n")
        proc_holder["proc"] = proc
        return proc

    def fake_status(binary):
        if not exited["value"]:
            return {"logged_in": False, "message": "Cursor CLI is not logged in"}
        reads_after_exit["n"] += 1
        if reads_after_exit["n"] == 1:
            return {"logged_in": False, "message": "Cursor CLI is not logged in"}
        return {"logged_in": True, "message": "Logged in with Cursor CLI"}

    monkeypatch.setattr("backend.agent.cursor_cli.cursor_cli_status", fake_status)
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    start_cursor_login("/tmp/agent")
    proc_holder["proc"].returncode = 0
    exited["value"] = True
    snapshot = _wait_for_login_state("done")
    assert snapshot["state"] == "done"
    assert snapshot["active"] is False
    assert reads_after_exit["n"] >= 2


def test_stale_watch_login_does_not_kill_later_job(monkeypatch, reset_cursor_login):
    """A watcher blocked in status must not stop a login started after cancel."""
    procs = []
    status_entered = threading.Event()
    status_release = threading.Event()
    calls = {"n": 0}

    def fake_popen(args, **kwargs):
        proc = _FakeLoginProc("https://cursor.com/loginDeepControl?challenge=abc\n")
        procs.append(proc)
        return proc

    def fake_status(binary):
        calls["n"] += 1
        # First call is start_cursor_login's already-logged-in check.
        if calls["n"] == 1:
            return {"logged_in": False, "message": "Cursor CLI is not logged in"}
        # Watcher's first poll blocks so cancel + a second login can race it.
        if calls["n"] == 2:
            status_entered.set()
            assert status_release.wait(5.0)
            return {"logged_in": True, "message": "Logged in with Cursor CLI"}
        return {"logged_in": False, "message": "Cursor CLI is not logged in"}

    monkeypatch.setattr("backend.agent.cursor_cli.cursor_cli_status", fake_status)
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)
    start_cursor_login("/tmp/agent")
    assert status_entered.wait(3.0)
    cancel_cursor_login()
    second = start_cursor_login("/tmp/agent")
    assert second["state"] == "pending"
    assert len(procs) == 2
    status_release.set()
    deadline = time.time() + 1.5
    snapshot = cursor_login_snapshot()
    while time.time() < deadline:
        snapshot = cursor_login_snapshot()
        if snapshot.get("state") != "pending" or procs[1].killed:
            break
        time.sleep(0.05)
    assert procs[1].killed is False
    assert snapshot["active"] is True
    assert snapshot["state"] == "pending"


class _BlockingUntilReleasedStdout:
    """Hold the login URL wait until the test cancels the job."""

    def __init__(self, started: threading.Event, release: threading.Event):
        self._started = started
        self._release = release
        self._sent = False

    def readline(self):
        if self._sent:
            time.sleep(30)
            return ""
        self._started.set()
        self._release.wait(5.0)
        self._sent = True
        return ""


def test_cancel_during_url_wait_keeps_cancelled_state(monkeypatch, reset_cursor_login):
    """Cancel during the URL wait must not be overwritten with process_exit error."""
    wait_started = threading.Event()
    wait_release = threading.Event()
    result = {}

    def fake_popen(args, **kwargs):
        proc = _FakeLoginProc("")
        proc.stdout = _BlockingUntilReleasedStdout(wait_started, wait_release)
        return proc

    monkeypatch.setattr(cursor_cli, "LOGIN_URL_WAIT", 2.0, raising=False)
    monkeypatch.setattr(
        "backend.agent.cursor_cli.cursor_cli_status",
        lambda binary: {"logged_in": False, "message": "Cursor CLI is not logged in"},
    )
    monkeypatch.setattr("backend.agent.cursor_cli.subprocess.Popen", fake_popen)

    worker = threading.Thread(
        target=lambda: result.update(start_cursor_login("/tmp/agent")),
        daemon=True,
    )
    worker.start()
    assert wait_started.wait(3.0)
    cancel_cursor_login()
    wait_release.set()
    worker.join(3.0)
    assert worker.is_alive() is False
    snapshot = cursor_login_snapshot()
    assert snapshot["state"] == "cancelled"
    assert snapshot["active"] is False
    assert result.get("state") == "cancelled"
