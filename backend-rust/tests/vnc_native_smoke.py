"""Native Rust VNC route smoke: no SSH server, external host or real secrets.
Run on Linux/macOS/Windows. Positive VNC transport remains Linux E2E only.
"""
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request

from ai_vault_live import backend
from ws_live import ORIGIN, upgrade


def run(binary, root):
    with socket.socket() as reserve:
        reserve.bind(("127.0.0.1", 0))
        port = reserve.getsockname()[1]
    admin, operator, viewer = [secrets.token_hex(32) for _ in range(3)]
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("WINKTERM_")}
    database_dir = root
    if os.name == "nt":
        # Match the already verified native PTY fixture: production startup
        # validates the SQLite parent ACL even when the vault is disabled.
        # Use the real private-directory initializer, never weaken that ACL.
        database_dir = root / "private"
        subprocess.run([binary, "vault-init-private-dir", "--output", str(database_dir)],
                       env=env, check=True, timeout=20)
    env.update({
        "WINKTERM_BIND": f"127.0.0.1:{port}",
        "WINKTERM_DB_PATH": str(database_dir / "native-vnc.sqlite3"),
        "WINKTERM_ALLOWED_ORIGINS": ORIGIN,
        "WINKTERM_RBAC_USERS_JSON": json.dumps([
            {"id": "admin", "role": "admin", "token": admin},
            {"id": "operator", "role": "operator", "token": operator},
            {"id": "viewer", "role": "viewer", "token": viewer},
        ]),
    })
    # No vault is configured: no saved credential or outbound SSH dial can
    # be performed. Use an ordinary UUID, not a real credential.
    credential = "11111111-1111-4111-8111-111111111111"
    path = f"/ws/vnc/native-smoke?ticket=invalid&credential_id={credential}&port=5900"

    def socket_status(expected, target=path, origin=ORIGIN):
        status, sock = upgrade(port, "invalid", path=target, origin=origin)
        if sock is not None:
            sock.close()
        assert status == expected, "Unexpected native VNC upgrade status"

    def ticket_status(expected, token=None):
        headers = {"Content-Type": "application/json", "Origin": ORIGIN}
        if token:
            headers["X-Access-Key"] = token
        request = urllib.request.Request(
            f"http://127.0.0.1:{port}/api/auth/vnc-ticket",
            data=json.dumps({"session_id": "native-smoke", "credential_id": credential,
                             "port": 5900}).encode("utf-8"),
            headers=headers, method="POST")
        try:
            with urllib.request.urlopen(request, timeout=5) as response:
                status = response.status
        except urllib.error.HTTPError as error:
            status = error.code
            error.close()
        assert status == expected, "Unexpected native VNC ticket status"

    print("Native VNC smoke: default-disabled startup", flush=True)
    with backend(binary, env, port):
        socket_status(404)
    env["WINKTERM_VNC_EXPERIMENTAL"] = "1"
    print("Native VNC smoke: opt-in startup and denied admission", flush=True)
    with backend(binary, env, port):
        socket_status(401)
        socket_status(403, origin="http://wrong.invalid")
        socket_status(400, target=path + "&key=legacy")
        ticket_status(401)
        ticket_status(403, viewer)
        ticket_status(403, operator)
        ticket_status(403, admin)
    print("PASS: native VNC opt-in route, Origin, invalid/legacy ticket and missing-vault denial", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="winkterm-vnc-native-") as directory:
        run(str(Path(sys.argv[1]).resolve()), Path(directory))
