"""Loopback-only test of persistent managed model registry and live inference."""
import json
import os
from pathlib import Path
import secrets
import socket
import sys
import tempfile
import threading

from ai_vault_live import backend, key_file, infer, offline, KEY_ID, KEYS
from chat_live import Provider, api_request, expect_http_error

PROFILES = "/api/ai/profiles"


def exercise(binary, directory, port, provider, provider_key):
    admin, viewer = secrets.token_hex(32), secrets.token_hex(32)
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("WINKTERM_")}
    env.update({
        "WINKTERM_BIND": f"127.0.0.1:{port}",
        "WINKTERM_DB_PATH": str(directory / "managed.sqlite3"),
        "WINKTERM_VAULT_KEY_FILE": key_file(directory / "master.key"),
        "WINKTERM_AI_MANAGED": "1",
        "WINKTERM_RBAC_USERS_JSON": json.dumps([
            {"id": "admin", "role": "admin", "token": admin},
            {"id": "viewer", "role": "viewer", "token": viewer},
        ]),
    })
    profile = {"provider": "openai", "model": "fixture", "default": True,
               "base_url": f"http://127.0.0.1:{provider.server_port}/v1",
               "api_key_vault_id": KEY_ID}

    def replace(revision, profiles):
        return api_request(port, PROFILES, admin, {"revision": revision, "profiles": profiles}, method="PUT")

    with backend(binary, env, port):
        assert api_request(port, PROFILES, admin) == {"revision": 0, "profiles": []}
        assert api_request(port, "/api/ai/models", viewer)["enabled"] is False
        expect_http_error(403, lambda: api_request(port, PROFILES, viewer))
        expect_http_error(403, lambda: api_request(port, PROFILES, viewer,
                          {"revision": 0, "profiles": [profile]}, method="PUT"))
        expect_http_error(400, lambda: replace(0, [{**profile, "api_key": "must-not-save"}]))
        expect_http_error(400, lambda: replace(0, [{**profile, "base_url": "ftp://localhost/v1"}]))
        expect_http_error(400, lambda: replace(0, [{**profile, "default": False}]))
        assert replace(0, [profile]) == {"success": True, "revision": 1}
        expect_http_error(409, lambda: replace(0, []))
        assert api_request(port, PROFILES, admin) == {"revision": 1, "profiles": [profile]}
        assert api_request(port, KEYS + "/" + KEY_ID, admin,
                           {"api_key": provider_key}, method="PUT") == {"success": True}
        expect_http_error(409, lambda: replace(1, [{**profile, "base_url": profile["base_url"] + "/changed"}]))
        infer(port, admin, "managed-initial")
        inventory = api_request(port, "/api/ai/models", viewer)
        assert "base_url" not in json.dumps(inventory)
        assert inventory["models"] == [{"provider":"openai","model":"fixture","is_default":True}]
    with backend(binary, env, port):
        assert api_request(port, PROFILES, admin)["revision"] == 1
        infer(port, admin, "managed-restarted")
        assert replace(1, []) == {"success": True, "revision": 2}
        assert api_request(port, "/api/ai/models", viewer)["enabled"] is False
        assert api_request(port, KEYS, admin)["keys"][0]["status"] == "orphaned"
        assert replace(2, [profile]) == {"success": True, "revision": 3}
        infer(port, admin, "managed-reenabled")
    offline(binary, {**env, "WINKTERM_AI_MODEL": "fixture"}, fail=True)
    offline(binary, env, "vault-verify", count=1)
    with provider.mutex:
        assert provider.requests == ["managed-initial", "managed-restarted", "managed-reenabled"]
    print("PASS: managed registry revisions, live inference, persistence, disable and key binding", flush=True)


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
        with tempfile.TemporaryDirectory(prefix="winkterm-managed-ai-") as directory:
            exercise(binary, Path(directory), port, provider, provider_key)
    finally:
        provider.shutdown()
        provider.server_close()
        thread.join(timeout=2)


if __name__ == "__main__":
    main()
