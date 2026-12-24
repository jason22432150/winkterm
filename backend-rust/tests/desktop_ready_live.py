"""POSIX disposable native-shell sidecar contract: exact readiness, auth, EOF cleanup."""
import json, os, re, secrets, select, socket, subprocess, sys, tempfile, time
from pathlib import Path
from http.client import HTTPConnection
from urllib.parse import urlsplit
from ws_live import http, issue, upgrade, send_frame, send_control, recv_frame

def pid_present(pid):
    """Signal zero checks existence without sending a signal to the process.

    Permission denial does not prove absence. On Darwin confirm ESRCH using
    the process table too, so an unreaped zombie is not mistaken for cleanup.
    A recycled PID is conservatively treated as present, never killed.
    """
    assert pid > 1, "Invalid fixture shell PID"
    try:
        os.kill(pid, 0)
    except PermissionError:
        return True
    except ProcessLookupError:
        if sys.platform == "darwin":
            result = subprocess.run(
                ["/bin/ps", "-p", str(pid), "-o", "pid="],
                capture_output=True, text=True, timeout=2,
                env={**os.environ, "LC_ALL": "C"})
            if result.returncode == 0 and result.stdout.split() == [str(pid)] and not result.stderr.strip():
                return True
            assert result.returncode == 1 and not result.stdout.strip() and not result.stderr.strip(), "Cannot verify Darwin fixture process absence"
        return False
    return True


def test(binary):
    if os.name!="posix":raise SystemExit("Positive process/PID fixture requires POSIX")
    with tempfile.TemporaryDirectory(prefix="winkterm-desktop-sidecar-") as directory:
        root=Path(directory);web=root/"web";web.mkdir();(web/"index.html").write_text("<title>Desktop test</title>")
        key=secrets.token_hex(32)
        env={name:value for name,value in os.environ.items() if not name.startswith("WINKTERM_")}
        env.update(HOME=directory,SHELL="/bin/sh",WINKTERM_DESKTOP_READY="1",
            WINKTERM_BIND="127.0.0.1:0",WINKTERM_STATIC_DIR=str(web),
            WINKTERM_DB_PATH=str(root/"desktop.sqlite3"),WINKTERM_WEB_ACCESS_KEY=key,
            WINKTERM_ALLOWED_ORIGINS="https://untrusted.invalid")
        with open(root/"stderr.log","wb") as logs:
            proc=subprocess.Popen([binary],env=env,cwd=root,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=logs)
            term=None
            try:
                ready,_,_=select.select([proc.stdout],[],[],15)
                assert ready,"Sidecar did not emit readiness"
                line=proc.stdout.readline(4097)
                try:message=json.loads(line)
                except Exception:raise AssertionError("Sidecar stdout was not a readiness JSON line")
                assert set(message)=={"event","origin"} and message["event"]=="ready"
                origin=message["origin"];u=urlsplit(origin)
                assert u.scheme=="http" and u.hostname=="127.0.0.1" and u.port>0 and not u.path and not u.query
                assert key not in line.decode()
                port=u.port
                assert http(port,"/health")["engine"]=="rust"
                conn=HTTPConnection("127.0.0.1",port,timeout=5)
                conn.request("GET","/")
                response=conn.getresponse()
                assert response.status==200 and b"Desktop test" in response.read()
                policy=response.getheader("Content-Security-Policy")
                assert f"connect-src 'self' ws://127.0.0.1:{port}" in policy
                assert "frame-src 'none'" in policy and "form-action 'none'" in policy
                conn.close()
                assert http(port,"/api/auth/status",key)["authenticated"]
                sid="desktop-fixture"
                status,_=upgrade(port,issue(port,key,"hostile"),session="hostile",origin="https://untrusted.invalid")
                assert status==403,"Desktop accepted non-loopback web origin"
                status,term=upgrade(port,issue(port,key,sid),session=sid,origin=origin)
                assert status==101,"Dynamic exact same-origin terminal upgrade failed"
                payload=b"printf '%s%s%s\\n' 'PTY_' 'PID_' \"$$\"\r"
                send_frame(term,1,payload);recd=bytearray();deadline=time.monotonic()+15
                match=None
                while match is None:
                    opcode,data=recv_frame(term,deadline)
                    assert opcode!=8
                    if opcode==9:send_control(term,10,data)
                    elif opcode==1:
                        recd.extend(data);assert len(recd)<1024*1024
                        match=re.search(rb"PTY_PID_(\d+)",recd)
                shell_pid=int(match.group(1))
                assert pid_present(shell_pid),"Fixture shell PID missing before exit"
                assert sid in {row["id"] for row in http(port,"/api/sessions",key)["sessions"]}
                proc.stdin.close()
                assert proc.wait(timeout=10)==0,"Private stdin EOF did not cleanly exit backend"
                term.close();term=None
                for _ in range(40):
                    if not pid_present(shell_pid):break
                    time.sleep(.1)
                else:raise AssertionError("Desktop PTY shell remained after shutdown")
                assert not select.select([proc.stdout],[],[],0)[0] or proc.stdout.read()==b""
                print("PASS: desktop dynamic loopback readiness, origin/auth, private EOF and PTY child cleanup")
            finally:
                if term:term.close()
                if proc.poll() is None:
                    proc.terminate()
                    try:proc.wait(timeout=5)
                    except subprocess.TimeoutExpired:proc.kill();proc.wait()
        invalid=env.copy();invalid["WINKTERM_BIND"]="0.0.0.0:0";invalid["WINKTERM_DB_PATH"]=str(root/"must-not-create.sqlite")
        result=subprocess.run([binary],env=invalid,cwd=root,stdin=subprocess.DEVNULL,
                              capture_output=True,timeout=5)
        assert result.returncode!=0 and not (root/"must-not-create.sqlite").exists()
        print("PASS: desktop rejects non-loopback bind before touching isolated database")

if __name__=="__main__":test(str(Path(sys.argv[1]).resolve()))
