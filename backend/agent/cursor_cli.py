"""Locate the Cursor agent CLI and parse its model catalog."""

from __future__ import annotations

import json
import logging
import os
import queue
import re
import shutil
import subprocess
import threading
import time
from pathlib import Path
from urllib.parse import urlsplit, urlunsplit

logger = logging.getLogger("agent.cursor")
CATALOG_TIMEOUT = 20
MAX_MODELS = 500
_MODEL_LINE = re.compile(r"^(\S+)\s+-\s+(.+?)\s*$")
STATUS_TIMEOUT = 15
LOGIN_TIMEOUT = 180
LOGIN_URL_WAIT = 20
LOGIN_URL_RE = re.compile(r"https://[^\s]+")
_login_lock = threading.Lock()
_login_proc: subprocess.Popen | None = None
_login_started_at = 0.0
_login_state = {"active": False, "auth_url": "", "state": "idle", "message": ""}
_login_stdout_queue: queue.Queue | None = None
_login_stdout_proc: subprocess.Popen | None = None
_login_stdout_text = ""


def find_cursor_cli() -> str | None:
    """Find `cursor-agent` or `agent`, including GUI-safe PATH entries."""
    directories = [
        *(d for d in os.get_exec_path() if os.path.isabs(d)),
        "/opt/homebrew/bin",
        "/usr/local/bin",
        str(Path.home() / ".local" / "bin"),
        str(Path.home() / ".cargo" / "bin"),
    ]
    if os.name == "nt":
        directories.append(str(Path(os.environ.get("APPDATA", "")) / "npm"))
    search = os.pathsep.join(directories)
    return shutil.which("cursor-agent", path=search) or shutil.which("agent", path=search)


def parse_cursor_models_output(text: str) -> list[dict]:
    """Parse `agent --list-models` text into `{id, name, provider}` rows."""
    models: list[dict] = []
    seen: set[str] = set()
    for raw in (text or "").splitlines():
        match = _MODEL_LINE.match(raw.strip())
        if not match:
            continue
        model_id, name = match.group(1), match.group(2).strip()
        if not model_id or model_id in seen:
            continue
        seen.add(model_id)
        models.append({"id": model_id, "name": name or model_id, "provider": "cursor"})
        if len(models) >= MAX_MODELS:
            break
    return models


def cursor_cli_version(binary: str) -> str:
    """Return the CLI version string, or empty if the command fails."""
    try:
        proc = subprocess.run(
            [binary, "--version"],
            capture_output=True,
            text=True,
            timeout=10,
        )
    except (OSError, subprocess.TimeoutExpired):
        return ""
    output = (proc.stdout or proc.stderr or "").strip()
    return output.splitlines()[0].strip() if output else ""


def list_cursor_cli_models(binary: str) -> list[dict]:
    """Run the CLI model catalog and parse the result."""
    proc = subprocess.run(
        [binary, "--list-models"],
        capture_output=True,
        text=True,
        timeout=CATALOG_TIMEOUT,
    )
    output = (proc.stdout or "") + ("\n" + proc.stderr if proc.stderr else "")
    if proc.returncode != 0 and not parse_cursor_models_output(output):
        raise RuntimeError((proc.stderr or proc.stdout or "Cursor CLI model catalog failed").strip())
    return parse_cursor_models_output(output)


def parse_cursor_status_json(text: str) -> dict:
    """Parse `agent status --format json` without returning credential values."""
    try:
        data = json.loads(text or "")
    except json.JSONDecodeError:
        return {
            "logged_in": False,
            "message": (text or "").strip() or "Cursor CLI status unavailable",
        }
    logged_in = bool(isinstance(data, dict) and data.get("isAuthenticated"))
    return {
        "logged_in": logged_in,
        "message": "Logged in with Cursor CLI" if logged_in else "Cursor CLI is not logged in",
    }


def cursor_cli_status(binary: str) -> dict:
    """Return whether the local Cursor CLI is logged in."""
    proc = subprocess.run(
        [binary, "status", "--format", "json"],
        capture_output=True,
        text=True,
        timeout=STATUS_TIMEOUT,
    )
    parsed = parse_cursor_status_json(proc.stdout or proc.stderr or "")
    if proc.returncode != 0 and not parsed["logged_in"]:
        parsed["message"] = (proc.stderr or proc.stdout or parsed["message"]).strip()
    return parsed


def extract_login_url(text: str) -> str:
    match = LOGIN_URL_RE.search(text or "")
    return match.group(0).rstrip(").,]") if match else ""


def redact_login_url(url: str) -> str:
    parts = urlsplit(url or "")
    return urlunsplit((parts.scheme, parts.netloc, parts.path, "", ""))


def cursor_cli_logout(binary: str) -> None:
    proc = subprocess.run(
        [binary, "logout"],
        capture_output=True,
        text=True,
        timeout=STATUS_TIMEOUT,
    )
    if proc.returncode != 0:
        raise RuntimeError((proc.stderr or proc.stdout or "Cursor CLI logout failed").strip())


def cursor_login_snapshot() -> dict:
    """Return a copy of the in-memory Cursor CLI login job state."""
    with _login_lock:
        return dict(_login_state)


def _stop_login_locked(state: str, message: str = "") -> None:
    """Kill the login process and mark the job inactive. Caller must hold `_login_lock`."""
    global _login_proc
    proc = _login_proc
    _login_proc = None
    if proc and proc.poll() is None:
        proc.kill()
    _login_state.update({"active": False, "state": state, "message": message})
    if state != "pending":
        _login_state["auth_url"] = _login_state.get("auth_url") or ""
    _reset_login_stdout_locked()
    logger.info("Cursor login state: %s", state)


def _reset_login_stdout_locked() -> None:
    """Drop the stdout pump state. Caller must hold `_login_lock`."""
    global _login_stdout_queue, _login_stdout_proc, _login_stdout_text
    _login_stdout_queue = None
    _login_stdout_proc = None
    _login_stdout_text = ""


def _ensure_stdout_pump(proc: subprocess.Popen) -> queue.Queue:
    """Start a daemon reader so login URL waits are not blocked by readline()."""
    global _login_stdout_queue, _login_stdout_proc, _login_stdout_text
    with _login_lock:
        if _login_stdout_proc is proc and _login_stdout_queue is not None:
            return _login_stdout_queue
        stdout_queue: queue.Queue = queue.Queue()
        _login_stdout_queue = stdout_queue
        _login_stdout_proc = proc
        _login_stdout_text = ""

    def pump() -> None:
        stdout = proc.stdout
        try:
            while True:
                line = stdout.readline() if stdout is not None else ""
                stdout_queue.put(line)
                if not line:
                    break
        except Exception:
            stdout_queue.put("")

    threading.Thread(target=pump, daemon=True).start()
    return stdout_queue


def _set_login_url(url: str) -> None:
    """Store a newly discovered login URL and log only the redacted form."""
    if not url:
        return
    with _login_lock:
        if _login_state.get("auth_url"):
            return
        _login_state["auth_url"] = url
    logger.info("Cursor login URL issued: %s", redact_login_url(url))


def _drain_login_stdout() -> str:
    """Consume queued CLI output and return any login URL found so far."""
    global _login_stdout_text
    stdout_queue = _login_stdout_queue
    if stdout_queue is None:
        return extract_login_url(_login_stdout_text)
    while True:
        try:
            line = stdout_queue.get_nowait()
        except queue.Empty:
            break
        if line:
            _login_stdout_text += line
    url = extract_login_url(_login_stdout_text)
    if url:
        _set_login_url(url)
    return url


def cancel_cursor_login() -> None:
    """Stop an in-flight Cursor CLI login job, if any."""
    with _login_lock:
        if _login_state["active"]:
            _stop_login_locked("cancelled", "Cursor CLI login cancelled")


def _read_login_url(proc: subprocess.Popen, timeout: float) -> str:
    """Wait up to `timeout` seconds for a login URL without blocking past the deadline."""
    global _login_stdout_text
    stdout_queue = _ensure_stdout_pump(proc)
    deadline = time.time() + timeout
    while time.time() < deadline:
        remaining = deadline - time.time()
        try:
            line = stdout_queue.get(timeout=max(remaining, 0.01))
        except queue.Empty:
            break
        if not line:
            if proc.poll() is not None:
                break
            time.sleep(0.05)
            continue
        _login_stdout_text += line
        url = extract_login_url(_login_stdout_text)
        if url:
            return url
        _drain_login_stdout()
        url = extract_login_url(_login_stdout_text)
        if url:
            return url
    return extract_login_url(_login_stdout_text)


def _login_logged_in(binary: str) -> bool:
    """Return CLI login state. Status command failures are treated as not logged in."""
    try:
        return bool(cursor_cli_status(binary).get("logged_in"))
    except (subprocess.TimeoutExpired, OSError) as exc:
        logger.warning("Cursor login error type: %s", type(exc).__name__)
        return False


def _login_job_is_current_locked(proc: subprocess.Popen) -> bool:
    """Return True if `proc` is still the active login process. Caller holds `_login_lock`."""
    return bool(_login_state["active"] and _login_proc is proc)


def _watch_login(binary: str, proc: subprocess.Popen) -> None:
    """Drain login stdout and poll CLI login until success, timeout, or process exit.

    Each watcher is bound to the Popen it started. After a blocking status call,
    stop only if that same process is still the current active job.
    """
    while True:
        with _login_lock:
            if not _login_job_is_current_locked(proc):
                return
        _drain_login_stdout()
        time.sleep(0.2)
        with _login_lock:
            if not _login_job_is_current_locked(proc):
                return
        _drain_login_stdout()
        with _login_lock:
            if not _login_job_is_current_locked(proc):
                return
            started = _login_started_at
        logged_in = _login_logged_in(binary)
        with _login_lock:
            if not _login_job_is_current_locked(proc):
                return
        if logged_in:
            _drain_login_stdout()
            with _login_lock:
                if _login_job_is_current_locked(proc):
                    _stop_login_locked("done", "Logged in with Cursor CLI")
            return
        if time.time() - started >= LOGIN_TIMEOUT:
            with _login_lock:
                if _login_job_is_current_locked(proc):
                    _stop_login_locked("error", "Cursor CLI login timed out")
                    logger.warning("Cursor login error type: timeout")
            return
        if proc.poll() is not None:
            with _login_lock:
                if not _login_job_is_current_locked(proc):
                    return
            _drain_login_stdout()
            logged_in = _login_logged_in(binary)
            with _login_lock:
                if not _login_job_is_current_locked(proc):
                    return
                if logged_in:
                    _stop_login_locked("done", "Logged in with Cursor CLI")
                else:
                    _stop_login_locked("error", "Cursor CLI login failed")
                    logger.warning("Cursor login error type: process_exit")
            return


def start_cursor_login(binary: str) -> dict:
    """Start `agent login` without opening a browser. Only one job may run."""
    status = cursor_cli_status(binary)
    if status.get("logged_in"):
        logger.info("Cursor login state: already_logged_in")
        return {"auth_url": "", "already_logged_in": True, "state": "done"}
    with _login_lock:
        if _login_state["active"]:
            return {
                "auth_url": _login_state["auth_url"],
                "already_logged_in": False,
                "state": _login_state["state"],
            }
        env = os.environ.copy()
        env["NO_OPEN_BROWSER"] = "1"
        proc = subprocess.Popen(
            [binary, "login"],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            env=env,
        )
        global _login_proc, _login_started_at
        _login_proc = proc
        _login_started_at = time.time()
        _login_state.update({"active": True, "auth_url": "", "state": "pending", "message": ""})
        _reset_login_stdout_locked()
        logger.info("Cursor login state: pending")
    url = _read_login_url(proc, timeout=LOGIN_URL_WAIT)
    with _login_lock:
        # Cancel/logout during the URL wait must keep `cancelled` and must not
        # rewrite a later login job that replaced this process.
        if not _login_job_is_current_locked(proc):
            return {
                "auth_url": _login_state["auth_url"],
                "already_logged_in": False,
                "state": _login_state["state"],
            }
        if url:
            already = bool(_login_state.get("auth_url"))
            _login_state["auth_url"] = url
            should_log = not already
        else:
            should_log = False
        if not url and proc.poll() is not None:
            _stop_login_locked("error", "Cursor CLI login failed")
            logger.warning("Cursor login error type: process_exit")
        if _login_state["active"]:
            threading.Thread(target=_watch_login, args=(binary, proc), daemon=True).start()
        snapshot = {
            "auth_url": _login_state["auth_url"],
            "already_logged_in": False,
            "state": _login_state["state"],
        }
    if url and should_log:
        logger.info("Cursor login URL issued: %s", redact_login_url(url))
    return snapshot
