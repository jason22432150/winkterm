"""Real-binary loopback static export regression, no production credentials."""
import json, os, secrets, socket, subprocess, sys, tempfile, time
from pathlib import Path
import urllib.request, urllib.error

def get(port, path, method="GET", token=None):
    request = urllib.request.Request(f"http://127.0.0.1:{port}{path}", method=method,
        headers=({"X-Access-Key": token} if token else {}))
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        with opener.open(request, timeout=3) as response:
            return response.status, response.headers, response.read()
    except urllib.error.HTTPError as response:
        return response.code, response.headers, response.read()

def main(binary, cli=None):
    with tempfile.TemporaryDirectory(prefix="winkterm-static-test-") as temp:
        root = Path(temp); static = root / "web"; static.mkdir()
        html = b"<!doctype html><title>WinkTerm fixture</title>"
        (static / "index.html").write_bytes(html)
        (static / "_next/static/chunks").mkdir(parents=True)
        js = b"console.log('fixture');"
        (static / "_next/static/chunks/app.js").write_bytes(js)
        (static / ".env").write_text("synthetic-do-not-serve")
        (static / "unrelated-secret.json").write_text("synthetic-do-not-serve")
        outside = root / "secret.js"; outside.write_text("synthetic-do-not-serve")
        if os.name != "nt": (static / "_next/static/chunks/link.js").symlink_to(outside)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0)); port = sock.getsockname()[1]
        token = secrets.token_hex(32)
        env = {key: val for key, val in os.environ.items() if not key.startswith("WINKTERM_")}
        env.update(WINKTERM_BIND=f"127.0.0.1:{port}", WINKTERM_WEB_ACCESS_KEY=token,
                   WINKTERM_DB_PATH=str(root / "db.sqlite"), WINKTERM_STATIC_DIR=str(static))
        proc = subprocess.Popen([binary], env=env, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            for _ in range(80):
                if proc.poll() is not None: raise RuntimeError("fixture backend failed to start")
                try:
                    if get(port, "/health")[0] == 200: break
                except OSError: pass
                time.sleep(0.1)
            else: raise RuntimeError("fixture readiness timeout")
            status, headers, body = get(port, "/")
            assert status == 200 and body == html, (status, body)
            assert headers.get_content_type() == "text/html"
            assert headers["X-Content-Type-Options"] == "nosniff"
            status, headers, body = get(port, "/_next/static/chunks/app.js")
            assert status == 200 and body == js
            assert headers.get_content_type() in {"application/javascript", "text/javascript"}
            assert get(port, "/", method="HEAD")[2] == b""
            for path in ("/api/not-implemented", "/ws/not-implemented", "/.env", "/unrelated-secret.json", "/db.sqlite",
                         "/_next/static/../../secret.js", "/_next/static/%2e%2e/secret.js",
                         "/_next/static/chunks/missing.js", "/_next/static/chunks/link.js"):
                status, _, body = get(port, path)
                assert status in {400, 404} and b"synthetic-do-not-serve" not in body, path
            assert get(port, "/api/sessions")[0] == 401
            status, _, body = get(port, "/api/sessions", token=token)
            assert status == 200 and json.loads(body) is not None
            if cli:
                env_cli = {key: val for key, val in os.environ.items() if not key.startswith("WINKTERM_")}
                env_cli.update(WINKTERM_BASE_URL=f"http://127.0.0.1:{port}", WINKTERM_ACCESS_KEY=token)
                def run_cli(*args):
                    result = subprocess.run([cli, *args], env=env_cli, cwd=root, capture_output=True, timeout=15)
                    assert result.returncode == 0, "Rust CLI rejected real test backend"
                    return json.loads(result.stdout)
                assert run_cli("health")["engine"] == "rust"
                assert run_cli("sessions", "list") == {"sessions": []}
                print("Rust CLI health/session list passed against real disposable daemon")
            print("Static web: root, immutable asset, HEAD, traversal, missing/API/auth boundaries passed")
        finally:
            proc.terminate()
            try: proc.wait(timeout=5)
            except subprocess.TimeoutExpired: proc.kill(); proc.wait()

if __name__ == "__main__":
    main(str(Path(sys.argv[1]).resolve()), str(Path(sys.argv[2]).resolve()) if len(sys.argv)>2 else None)
