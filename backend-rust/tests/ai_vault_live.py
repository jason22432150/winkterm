"""Real backend + offline maintenance + loopback-only mock provider.
All keys and databases are disposable. No actual SSH or paid model calls.
"""
import contextlib
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error

from chat_live import Provider, api_request, chat_ticket, connect, hello, complete, expect_http_error

KEY_ID = "11111111-1111-4111-8111-111111111111"
KEYS = "/api/ai/keys"
SSH = "/api/ssh/credentials"


def key_file(path):
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as f:
        f.write(secrets.token_bytes(32))
    return str(path)


def accounts(identity, token):
    return json.dumps([{"id": identity, "role": "admin", "token": token}])


@contextlib.contextmanager
def backend(binary, env, port):
    with subprocess.Popen([binary], env=env, stdin=subprocess.DEVNULL,
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as proc:
        try:
            deadline = time.monotonic() + 15
            while True:
                assert proc.poll() is None, "Vault backend exited before readiness"
                try:
                    assert api_request(port, "/health")["engine"] == "rust"
                    break
                except (OSError, urllib.error.URLError):
                    if time.monotonic() >= deadline:
                        raise
                    time.sleep(0.1)
            yield
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


def offline(binary, env, *args, count=None, fail=False):
    result = subprocess.run([binary, *args], env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            timeout=15)
    if fail:
        assert result.returncode != 0, "Unexpected success: " + (args[0] if args else "server")
    else:
        assert result.returncode == 0, "Maintenance failed: " + args[0]
        if count is not None:
            assert f": {count} credential(s)" in result.stdout.decode(), "Wrong verified credential count"


def infer(port, token, prompt):
    assert api_request(port, KEYS, token)["keys"] == [
        {"id": KEY_ID, "provider": "openai", "model": "fixture", "status": "stored"}
    ]
    status, sock = connect(port, chat_ticket(port, token))
    assert status == 101
    with contextlib.closing(sock):
        hello(sock)
        # Unique conversation IDs ensure the fixture checks exactly one turn.
        complete(sock, prompt, prompt)


def exercise(binary, directory, port, provider, provider_key):
    admin, recovered_admin, ssh_password = [secrets.token_hex(32) for _ in range(3)]
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("WINKTERM_")}
    env.update({
        "WINKTERM_BIND": f"127.0.0.1:{port}",
        "WINKTERM_DB_PATH": str(directory / "live.sqlite3"),
        "WINKTERM_VAULT_KEY_FILE": key_file(directory / "master.key"),
        "WINKTERM_VAULT_BACKUP_KEY_FILE": key_file(directory / "archive.key"),
        "WINKTERM_RBAC_USERS_JSON": accounts("original-admin", admin),
        "WINKTERM_AI_PROFILES_JSON": json.dumps([{
            "provider": "openai", "model": "fixture", "default": True,
            "base_url": f"http://127.0.0.1:{provider.server_port}/v1",
            "api_key_vault_id": KEY_ID,
        }]),
    })
    with backend(binary, env, port):
        assert api_request(port, KEYS + "/" + KEY_ID, admin,
                           {"api_key": provider_key}, method="PUT") == {"success": True}
        saved = api_request(port, SSH, admin, {
            "label": "Mixed vault fixture", "host": "127.0.0.1", "port": 22,
            "username": "fixture", "auth_type": "password", "password": ssh_password,
        })["credential"]
        assert ssh_password not in json.dumps(saved)
        infer(port, admin, "initial")
    offline(binary, env, "vault-verify", count=2)
    with backend(binary, env, port):
        infer(port, admin, "restart")
        assert saved["id"] in json.dumps(api_request(port, SSH, admin))
    print("PASS: actual process restart uses saved AI key and preserves SSH record", flush=True)

    plain = str(directory / "backup.sqlite3")
    archive = str(directory / "backup.wkb")
    offline(binary, env, "vault-backup", "--output", plain, count=2)
    offline(binary, env, "vault-backup-encrypted", "--output", archive, count=2)
    archive_bytes = Path(archive).read_bytes()
    assert provider_key.encode() not in archive_bytes
    assert ssh_password.encode() not in archive_bytes
    for source, encrypted, label in ((plain, False, "plain"), (archive, True, "sealed")):
        source_env = {**env, "WINKTERM_DB_PATH": source}
        suffix = "-encrypted" if encrypted else ""
        offline(binary, source_env, "vault-verify" + suffix, count=2)
        destination = str(directory / (label + "-restored.sqlite3"))
        offline(binary, source_env, "vault-restore" + suffix, "--output", destination,
                "--confirm-offline", count=2)
        restored = {**env, "WINKTERM_DB_PATH": destination}
        offline(binary, restored, "vault-verify", count=2)
        # The pending recovery marker must reject even correctly keyed startup.
        offline(binary, restored, fail=True)
        restored["WINKTERM_RBAC_USERS_JSON"] = accounts("recovery-admin", recovered_admin)
        offline(binary, restored, "vault-recovery-activate", "--confirm-fresh-admin-reset-trust")
        with backend(binary, restored, port):
            expect_http_error(401, lambda: api_request(port, KEYS, admin))
            infer(port, recovered_admin, "restored-" + label)
        offline(binary, restored, "vault-verify", count=2)
    print("PASS: both backup formats restore mixed vault; explicit activation enables AI inference", flush=True)

    new_key = key_file(directory / "replacement.key")
    offline(binary, {**env, "WINKTERM_VAULT_NEW_KEY_FILE": new_key},
            "vault-rotate", "--confirm-offline", count=2)
    offline(binary, env, "vault-verify", fail=True)
    offline(binary, env, fail=True)
    rotated = {**env, "WINKTERM_VAULT_KEY_FILE": new_key}
    offline(binary, rotated, "vault-verify", count=2)
    with backend(binary, rotated, port):
        infer(port, admin, "rotated")
        listed = json.dumps(api_request(port, SSH, admin))
        assert saved["id"] in listed and ssh_password not in listed
    assert Path(archive).read_bytes() == archive_bytes
    offline(binary, {**env, "WINKTERM_DB_PATH": archive},
            "vault-verify-encrypted", count=2)
    with provider.mutex:
        assert provider.requests == ["initial", "restart", "restored-plain", "restored-sealed", "rotated"]
    print("PASS: rotated mixed vault uses new key; old key rejected and original archive remains valid", flush=True)


def main():
    binary = os.path.abspath(sys.argv[1])
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    provider_key = secrets.token_hex(32)
    provider = Provider(provider_key)
    thread = threading.Thread(target=provider.serve_forever, daemon=True)
    thread.start()
    try:
        with tempfile.TemporaryDirectory(prefix="winkterm-ai-vault-ci-") as directory:
            exercise(binary, Path(directory), port, provider, provider_key)
    finally:
        provider.shutdown()
        provider.server_close()
        thread.join(timeout=2)


if __name__ == "__main__":
    main()
