"""Loopback-only test of persistent managed model registry and live inference."""
import contextlib
import json
import os
from pathlib import Path
import secrets
import socket
import sys
import tempfile
import threading
import urllib.error

from ai_vault_live import accounts, backend, key_file, infer, offline, KEY_ID, KEYS
from chat_live import Provider, api_request, chat_ticket, connect, complete, event, hello, send, expect_http_error

PROFILES = "/api/ai/profiles"


def exercise(binary, directory, port, provider, provider_key, alternate, alternate_key):
    admin, viewer = secrets.token_hex(32), secrets.token_hex(32)
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("WINKTERM_")}
    env.update({
        "WINKTERM_BIND": f"127.0.0.1:{port}",
        "WINKTERM_DB_PATH": str(directory / "managed.sqlite3"),
        "WINKTERM_VAULT_KEY_FILE": key_file(directory / "master.key"),
        "WINKTERM_AI_MANAGED": "1",
        "WINKTERM_VAULT_BACKUP_KEY_FILE": key_file(directory / "archive.key"),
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
        old_revision = inventory["reviewer_revision"]
    with backend(binary, env, port):
        assert api_request(port, "/api/ai/models", viewer)["reviewer_revision"] != old_revision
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
    exercise_routing(binary, directory, port, env, admin, profile, replace, provider, alternate, alternate_key)


def exercise_routing(binary, directory, port, env, admin, profile, replace, provider, alternate, alternate_key):
    alt_id = "22222222-2222-4222-8222-222222222222"
    primary = {**profile, "default": False}
    secondary = {
        "provider": "openai", "model": "fixture-alt", "default": True,
        "base_url": f"http://127.0.0.1:{alternate.server_port}/v1",
        "api_key_vault_id": alt_id,
    }
    routes = "/api/ai/routes/chat"
    route = {"mode": "chat", "provider": "openai", "model": "fixture", "approval": "deny"}

    def open_chat(token, expected_model):
        status, sock = connect(port, chat_ticket(port, token))
        assert status == 101
        try:
            assert event(sock) == {"type": "mode_changed", "mode": "chat"}
            assert event(sock) == {"type": "model_changed", "model": expected_model}
        except BaseException:
            sock.close()
            raise
        return contextlib.closing(sock)

    def switched(sock, model, prompt):
        send(sock, type="chat", conv_id=prompt, content=prompt)
        assert event(sock) == {"type": "model_changed", "model": model}
        assert event(sock) == {"type": "start", "conv_id": prompt}
        assert event(sock) == {"type": "thinking", "content": "思考"}
        assert event(sock) == {"type": "token", "content": "你好"}
        assert event(sock) == {"type": "usage", "conv_id": prompt,
                              "input_tokens": 2, "output_tokens": 3}
        assert event(sock) == {"type": "conversation_title", "conv_id": prompt, "title": prompt}
        assert event(sock) == {"type": "end", "content": "你好"}

    def current_route(token):
        return next(r for r in api_request(port, "/api/ai/models", token)["routes"]
                    if r["mode"] == "chat")

    with backend(binary, env, port):
        with open_chat(admin, "fixture") as sock:
            complete(sock, "routing-primary", "routing-primary")
            assert replace(3, [primary, secondary]) == {"success": True, "revision": 4}
            assert current_route(admin)["effective"]["model"] == "fixture-alt"
            send(sock, type="chat", conv_id="missing-alt", content="must-not-send")
            assert event(sock) == {"type": "model_changed", "model": "fixture-alt"}
            assert event(sock) == {"type": "error", "message": "AI credential unavailable"}
            assert api_request(port, KEYS + "/" + alt_id, admin,
                               {"api_key": alternate_key}, method="PUT") == {"success": True}
            complete(sock, "routing-secondary", "routing-secondary")
            assert api_request(port, routes, admin, route, method="PUT")["saved"]
            switched(sock, "fixture", "routing-override")
            # Removing a routed model must not silently select the default.
            assert replace(4, [secondary]) == {"success": True, "revision": 5}
            assert current_route(admin)["status"] == "unavailable"
            assert current_route(admin)["effective"] is None
            send(sock, type="chat", conv_id="removed-route", content="must-not-send")
            assert event(sock) == {"type": "error", "message": "Configured AI route model unavailable"}
            assert api_request(port, routes, admin, method="DELETE")["success"]
            switched(sock, "fixture-alt", "routing-reset")
            assert replace(5, [primary, secondary]) == {"success": True, "revision": 6}
            assert api_request(port, routes, admin, route, method="PUT")["saved"]
            switched(sock, "fixture", "routing-before-backup")
        registry = api_request(port, PROFILES, admin)
        assert registry == {"revision": 6, "profiles": [primary, secondary]}
        keys = api_request(port, KEYS, admin)
        assert {k["id"]: k["status"] for k in keys["keys"]} == {KEY_ID: "stored", alt_id: "stored"}

    with backend(binary, env, port):
        assert api_request(port, PROFILES, admin) == registry
        assert current_route(admin)["configured"] == route
        with open_chat(admin, "fixture") as sock:
            complete(sock, "routing-restart", "routing-restart")

    # Real offline backup commands preserve registry, route, and encrypted keys.
    raw = str(directory / "managed-backup.sqlite3")
    sealed = str(directory / "managed-backup.wkb")
    offline(binary, env, "vault-backup", "--output", raw, count=2)
    offline(binary, env, "vault-backup-encrypted", "--output", sealed, count=2)
    for archive, suffix, label in ((raw, "", "raw"), (sealed, "-encrypted", "sealed")):
        source = {**env, "WINKTERM_DB_PATH": archive}
        offline(binary, source, "vault-verify" + suffix, count=2)
        destination = str(directory / ("managed-restored-" + label + ".sqlite3"))
        offline(binary, source, "vault-restore" + suffix, "--output", destination,
                "--confirm-offline", count=2)
        restored = {**env, "WINKTERM_DB_PATH": destination}
        offline(binary, restored, fail=True)
        fresh = secrets.token_hex(32)
        restored["WINKTERM_RBAC_USERS_JSON"] = accounts("recovery-admin", fresh)
        offline(binary, restored, "vault-recovery-activate", "--confirm-fresh-admin-reset-trust")
        with backend(binary, restored, port):
            expect_http_error(401, lambda: api_request(port, PROFILES, admin))
            assert api_request(port, PROFILES, fresh) == registry
            assert api_request(port, KEYS, fresh) == keys
            assert current_route(fresh)["configured"] == route
            with open_chat(fresh, "fixture") as sock:
                complete(sock, "recovery-" + label, "recovery-" + label)
                assert api_request(port, routes, fresh, method="DELETE")["success"]
                switched(sock, "fixture-alt", "recovery-alt-" + label)
        offline(binary, restored, "vault-verify", count=2)

    replacement = key_file(directory / "managed-new.key")
    offline(binary, {**env, "WINKTERM_VAULT_NEW_KEY_FILE": replacement},
            "vault-rotate", "--confirm-offline", count=2)
    offline(binary, env, "vault-verify", fail=True)
    rotated = {**env, "WINKTERM_VAULT_KEY_FILE": replacement}
    offline(binary, rotated, "vault-verify", count=2)
    with backend(binary, rotated, port):
        assert api_request(port, PROFILES, admin) == registry
        assert api_request(port, KEYS, admin) == keys
        with open_chat(admin, "fixture") as sock:
            complete(sock, "routing-rotated", "routing-rotated")
            assert api_request(port, routes, admin, method="DELETE")["success"]
            switched(sock, "fixture-alt", "routing-rotated-alt")

    with provider.mutex:
        assert provider.requests == [
            "managed-initial", "managed-restarted", "managed-reenabled",
            "routing-primary", "routing-override", "routing-before-backup",
            "routing-restart", "recovery-raw", "recovery-sealed", "routing-rotated",
        ]
    with alternate.mutex:
        assert alternate.requests == [
            "routing-secondary", "routing-reset", "recovery-alt-raw",
            "recovery-alt-sealed", "routing-rotated-alt",
        ]
    print("PASS: managed default and explicit route, no fallback, raw/sealed recovery and rotation", flush=True)

    # Keep the new endpoint functional, with its own valid credential, so a
    # stale request cannot pass merely because the replacement provider fails.
    replacement_key = secrets.token_hex(32)
    replacement_provider = Provider(replacement_key)
    replacement_thread = threading.Thread(target=replacement_provider.serve_forever, daemon=True)
    replacement_thread.start()
    try:
        with backend(binary, rotated, port):
            review_route = {"mode":"reviewer","provider":"openai","model":"fixture","approval":"read_only"}
            api_request(port, "/api/ai/routes/reviewer", admin, review_route, method="PUT")
            old = api_request(port, "/api/ai/models", admin)["reviewer_revision"]
            changed = {**primary, "base_url":f"http://127.0.0.1:{replacement_provider.server_port}/v1",
                       "api_key_vault_id":"33333333-3333-4333-8333-333333333333"}
            # Keep the explicit Chat route unchanged while replacing its profile.
            assert api_request(port, routes, admin, route, method="PUT")["saved"]
            conversation_path = "/api/chat/conversations/routing-rotated"
            before_title = api_request(port, conversation_path, admin)
            title_result = []

            def delayed_title():
                try:
                    api_request(port, conversation_path + "/suggest-title", admin, {"consent": True})
                    title_result.append("unexpected success")
                except urllib.error.HTTPError as error:
                    title_result.append(error.code)
                except Exception as error:
                    title_result.append(type(error).__name__)

            title_thread = threading.Thread(target=delayed_title, daemon=True)
            title_thread.start()
            try:
                assert provider.title_started.wait(timeout=5), "Provider did not receive title request"
                assert replace(6, [changed, secondary]) == {"success":True,"revision":7}
                assert current_route(admin)["configured"] == route
                title_thread.join(timeout=6)
                assert not title_thread.is_alive(), "Registry change did not cancel title inference"
                assert title_result == [502], title_result
                assert api_request(port, conversation_path, admin) == before_title
            finally:
                provider.release_title.set()
                title_thread.join(timeout=5)
            print("PASS: in-flight title rejects changed registry with unchanged Chat route", flush=True)
            assert api_request(port, KEYS + "/" + changed["api_key_vault_id"], admin,
                               {"api_key":replacement_key}, method="PUT") == {"success":True}
            new = api_request(port, "/api/ai/models", admin)["reviewer_revision"]
            assert old != new
            stale = {"provider":"openai","model":"fixture","revision":old,"question":"Review this",
                     "material":"fixture review material","consent":True}
            expect_http_error(502, lambda: api_request(port, "/api/ai/reviewer", admin, stale))
            with replacement_provider.mutex:
                assert replacement_provider.requests == []
            assert api_request(port, "/api/ai/reviewer", admin, dict(stale, revision=new)) == {"content":"Review complete"}
            with replacement_provider.mutex:
                assert replacement_provider.requests == ["review-fixture"]
        with backend(binary, rotated, port):
            expect_http_error(502, lambda: api_request(port, "/api/ai/reviewer", admin, dict(stale, revision=new)))
            with replacement_provider.mutex:
                assert replacement_provider.requests == ["review-fixture"]
    finally:
        replacement_provider.shutdown()
        replacement_provider.server_close()
        replacement_thread.join(timeout=2)
    with provider.mutex:
        assert "review-fixture" not in provider.requests
    with alternate.mutex:
        assert "review-fixture" not in alternate.requests
    print("PASS: reviewer consent invalidated by same-name endpoint change and restart", flush=True)


def main():
    binary = os.path.abspath(sys.argv[1])
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    provider_key = secrets.token_hex(32)
    provider = Provider(provider_key)
    alternate_key = secrets.token_hex(32)
    alternate = Provider(alternate_key, "fixture-alt")
    threads = [threading.Thread(target=p.serve_forever, daemon=True) for p in (provider, alternate)]
    for thread in threads:
        thread.start()
    try:
        with tempfile.TemporaryDirectory(prefix="winkterm-managed-ai-") as directory:
            exercise(binary, Path(directory), port, provider, provider_key, alternate, alternate_key)
    finally:
        for p in (provider, alternate):
            p.shutdown()
            p.server_close()
        for thread in threads:
            thread.join(timeout=2)


if __name__ == "__main__":
    main()
