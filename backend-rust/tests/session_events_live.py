"""Real disposable Rust session events test; owner-filtered, no credentials in query."""
import http.client as http_client
import json, os, secrets, socket, subprocess, sys, tempfile, time
from pathlib import Path
from ws_live import http, issue, upgrade

def status(port, path, token=None, extra=None):
    conn = http_client.HTTPConnection("127.0.0.1", port, timeout=4)
    headers=dict(extra or {})
    if token: headers["X-Access-Key"]=token
    conn.request("GET", path, headers=headers)
    response = conn.getresponse(); code = response.status; response.close(); conn.close(); return code

def stream(port, token):
    conn = http_client.HTTPConnection("127.0.0.1", port, timeout=6)
    conn.request("GET", "/api/session-events", headers={"X-Access-Key": token, "Accept":"text/event-stream"})
    res = conn.getresponse()
    if res.status != 200:
        code = res.status; res.close(); conn.close()
        raise AssertionError(f"Session feed status {code}")
    assert res.getheader("Content-Type").startswith("text/event-stream")
    assert res.getheader("Cache-Control") == "no-store"
    return conn, res

def event(response):
    name = None; data = []
    for _ in range(8):
        line = response.readline(65536)
        if not line: return None
        if line in (b"\n", b"\r\n"):
            if name: return name, json.loads(b"\n".join(data))
            data.clear(); continue
        if line.startswith(b"event: "): name=line[7:].strip().decode()
        elif line.startswith(b"data: "): data.append(line[6:].rstrip(b"\r\n"))
    raise AssertionError("Unbounded or malformed event")

def snapshot(response, expected):
    for _ in range(6):
        item=event(response)
        assert item is not None, "Stream disconnected before snapshot"
        name,data=item
        if name!="snapshot": continue
        rows=data["sessions"]
        assert all(set(row)=={"id","session_id","type","user_visible"} for row in rows), "Unexpected secret/session metadata"
        assert {row["id"] for row in rows}==expected
        return
    raise AssertionError("Missing snapshot")

def main(binary):
    tokens=[secrets.token_hex(32) for _ in range(4)]
    admin, keeper, op, viewer = tokens
    with tempfile.TemporaryDirectory(prefix="winkterm-sessions-events-") as tmp:
        root=Path(tmp)
        with socket.socket() as probe:
            probe.bind(("127.0.0.1",0));port=probe.getsockname()[1]
        env={k:v for k,v in os.environ.items() if not k.startswith("WINKTERM_")}
        env.update(HOME=tmp,SHELL="/bin/sh",WINKTERM_BIND=f"127.0.0.1:{port}",
            WINKTERM_DB_PATH=str(root/"test.sqlite3"),WINKTERM_RBAC_USERS_JSON=json.dumps([
             {"id":"admin","role":"admin","token":admin},{"id":"keeper","role":"admin","token":keeper},
             {"id":"operator","role":"operator","token":op},{"id":"viewer","role":"viewer","token":viewer}]))
        proc=subprocess.Popen([binary],env=env,cwd=root,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        opened=[]
        try:
            for _ in range(100):
                if proc.poll() is not None: raise RuntimeError("Fixture exited")
                try:
                    if http(port,"/health")["engine"]=="rust":break
                except OSError:pass
                time.sleep(.1)
            else: raise RuntimeError("Readiness timeout")
            # Baseline must fail here with 404, not wrong fixture setup.
            assert status(port,"/api/session-events")==401
            assert status(port,"/api/session-events?key="+admin)==401
            assert status(port,"/api/session-events",viewer)==403
            assert status(port,"/api/session-events",extra={"Authorization":"Bearer "+admin})==401
            assert status(port,"/api/session-events?key="+admin,admin)==400
            assert status(port,"/api/session-events",admin,{"Origin":"https://untrusted.invalid"})==403
            assert status(port,"/api/session-events","invalid-key")==401
            c,r=stream(port,admin);opened.append(c);snapshot(r,set())
            c2,r2=stream(port,admin);opened.append(c2);snapshot(r2,set())
            assert status(port,"/api/session-events",admin)==429
            r2.close();c2.close()
            # Socket closure can be noticed at the next heartbeat; do not
            # require an instantaneous OS-level disconnect.
            for _ in range(15):
                try:
                    c2,r2=stream(port,admin)
                    break
                except AssertionError:
                    time.sleep(.5)
            else:raise AssertionError("Closed feed did not reclaim capacity")
            opened.append(c2);snapshot(r2,set())
            co,ro=stream(port,op);opened.append(co);snapshot(ro,set())
            sid="events"
            state,term=upgrade(port,issue(port,admin,sid),session=sid);assert state==101
            try:
                snapshot(r,{sid});snapshot(r2,{sid})
                # Operator cannot see an admin-local terminal.
                assert event(ro)[0]=="heartbeat"
                assert http(port,"/api/sessions",op)["sessions"]==[]
            finally:
                term.close()
                assert http(port,"/api/sessions/"+sid,admin,method="DELETE")["ok"]
            snapshot(r,set());snapshot(r2,set())
            assert http(port,"/api/admin/accounts/admin/revoke",keeper,payload={},method="POST")
            # A heartbeat generated before revocation may have been buffered;
            # no new roster is allowed and the stream must promptly close.
            for _ in range(3):
                ended=event(r)
                if ended is None: break
                assert ended[0]=="heartbeat", "Revoked stream still emits inventory"
            else: raise AssertionError("Revoked stream did not close")
            assert status(port,"/api/session-events",admin)==401
            print("PASS: session feed auth, owner visibility, live creation/close, capacity and revocation")
        finally:
            for c in opened:c.close()
            proc.terminate()
            try:proc.wait(timeout=5)
            except subprocess.TimeoutExpired:proc.kill();proc.wait()

if __name__=="__main__":main(str(Path(sys.argv[1]).resolve()))
