"""Disposable real daemon test: browser cookie, CSRF, rotation, bearer and ticket revocation."""
import json, os, sys, tempfile, time, secrets, socket, subprocess
from pathlib import Path
from http.client import HTTPConnection
from ws_live import upgrade, recv_frame, send_control

def main(binary, web):
    with tempfile.TemporaryDirectory(prefix="winkterm-websession-") as temp:
        root=Path(temp)
        with socket.socket() as s:
            s.bind(("127.0.0.1",0));port=s.getsockname()[1]
        origin=f"http://127.0.0.1:{port}"
        # Simulate a trusted TLS terminating proxy preserving the HTTPS Host.
        tls="https://winkterm.example"
        master=secrets.token_hex(32); other=secrets.token_hex(32)
        env={k:v for k,v in os.environ.items() if not k.startswith("WINKTERM_")}
        env.update(HOME=temp,WINKTERM_DB_PATH=str(root/"db.sqlite"),WINKTERM_BIND=f"127.0.0.1:{port}",WINKTERM_ALLOWED_ORIGINS=f"{origin},{tls},https://localhost",WINKTERM_STATIC_DIR=str(Path(web).resolve()),WINKTERM_RBAC_USERS_JSON=json.dumps([{"id":"root","role":"admin","token":master},{"id":"operator","role":"operator","token":other}]))
        p=subprocess.Popen([binary],env=env,cwd=temp,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        def req(method,path,body=None,headers=None):
            c=HTTPConnection("127.0.0.1",port,timeout=5)
            try:
                c.request(method,path,None if body is None else json.dumps(body),{"Content-Type":"application/json",**(headers or {})})
                r=c.getresponse();return r.status,dict(r.getheaders()),r.read()
            finally:c.close()
        def login(key=master,mode="browser",site=origin,extra=None):
            st,h,b=req("POST","/api/auth/login",{"key":key},{"Origin":site,"X-Winkterm-Session":mode,**(extra or {})})
            assert st==200,(st,"login failed")
            data=json.loads(b)
            assert key not in b.decode() and h["cache-control"]=="no-store" and data["expires_in_seconds"]==1800
            return h,data
        try:
            for _ in range(80):
                try:
                    if req("GET","/health")[0]==200:break
                except OSError:time.sleep(.1)
            else:raise AssertionError("Fixture backend failed")
            h,data=login()
            cookie=h["set-cookie"].split(";")[0];marker=data["session_id"]
            assert "HttpOnly" in h["set-cookie"] and "SameSite=Strict" in h["set-cookie"] and "Max-Age=1800" in h["set-cookie"]
            assert data["session_token"] is None and master not in h["set-cookie"]
            auth={"Origin":origin,"Cookie":cookie,"X-Access-Key":marker}
            assert req("GET","/api/auth/status",headers={"Cookie":cookie})[0]==200
            assert json.loads(req("GET","/api/auth/status",headers={"Cookie":cookie})[2])["session_id"]==marker
            assert req("GET","/api/sessions",headers=auth)[0]==200
            assert req("GET","/api/chat/conversations",headers=auth)[0]==200
            assert req("GET","/api/sessions",headers={"X-Access-Key":marker})[0]==401
            assert req("GET","/api/sessions",headers={"X-Access-Key":cookie.split("=",1)[1]})[0]==403
            for bad in ({**auth,"Origin":"https://evil.invalid"},{**auth,"Origin":tls},{k:v for k,v in auth.items() if k!="Origin"},{**auth,"Sec-Fetch-Site":"cross-site"}):
                assert req("POST","/api/auth/logout",{},bad)[0] in (401,403)
            assert req("POST","/api/auth/login",{"key":master},{"Origin":"http://not-local.test","Host":"not-local.test","X-Winkterm-Session":"browser"})[0]==403
            tls_headers,tls_data=login(site=tls,extra={"Host":"winkterm.example"})
            assert tls_headers["set-cookie"].startswith("__Host-") and "; Secure" in tls_headers["set-cookie"] and tls_data["session_token"] is None
            # Rotation of a browser session invalidates previous marker/cookie.
            h2,data2=login(extra={"Cookie":cookie})
            assert req("GET","/api/sessions",headers=auth)[0]==401
            cookie2=h2["set-cookie"].split(";")[0];auth2={"Origin":origin,"Cookie":cookie2,"X-Access-Key":data2["session_id"]}
            assert req("GET","/api/sessions",headers={**auth2,"X-Access-Key":marker})[0]==401
            st,_,b=req("POST","/api/auth/ws-ticket",{"session_id":"web-session-test","terminal_type":"local"},auth2)
            assert st==200
            ticket=json.loads(b)["ticket"]
            code,ws=upgrade(port,ticket,session="web-session-test",origin=origin)
            assert code==101
            try:
                st,_,b=req("POST","/api/auth/ws-ticket",{"session_id":"unused-session","terminal_type":"local"},auth2)
                assert st==200;unused=json.loads(b)["ticket"]
                assert req("POST","/api/auth/logout",{},auth2)[0]==200
                assert req("GET","/api/sessions",headers=auth2)[0]==401
                code,unused_ws=upgrade(port,unused,session="unused-session",origin=origin)
                assert code in (401,403) and unused_ws is None
                # Existing transport must close rather than continue to authorize.
                limit=time.monotonic()+20
                while time.monotonic()<limit:
                    try:
                        opcode,data=recv_frame(ws,deadline=limit)
                        if opcode==8:break
                        if opcode==9:send_control(ws,10,data)
                    except (EOFError,ConnectionResetError):break
                else:raise AssertionError("Revoked socket did not close")
            finally:ws.close()
            _,bearer=login(mode="bearer",site="https://localhost")
            token=bearer["session_token"];assert token.startswith("winkterm-session-token-") and token!=master
            assert req("GET","/api/sessions",headers={"X-Access-Key":token})[0]==200
            assert req("POST","/api/auth/login",{"key":token},{"Origin":"https://localhost","X-Winkterm-Session":"bearer"})[0]==401
            assert req("GET","/api/sessions",headers={"X-Access-Key":master})[0]==200
            # Rotate the actual parent credential while both browser and bearer
            # sessions exist; their captured generation must not be revived.
            _,op=login(key=other,mode="bearer",site="https://localhost")
            assert req("POST","/api/admin/accounts/operator/rotate",{},{"X-Access-Key":token})[0]==200
            assert req("GET","/api/sessions",headers={"X-Access-Key":op["session_token"]})[0]==401
            assert req("POST","/api/auth/logout",{},{"X-Access-Key":token})[0]==200
            assert req("GET","/api/sessions",headers={"X-Access-Key":token})[0]==401
            csp=req("GET","/")[1]["content-security-policy"]
            assert "'unsafe-inline'" not in csp.split("script-src ",1)[1].split(";",1)[0] and "'unsafe-eval'" not in csp
            assert "script-src-attr 'none'" in csp and "object-src 'none'" in csp
            print("PASS: web session login, HTTPS attributes, CSRF, cookie and marker replay, live/unused WS revoke, bearer, RBAC credential rotation, CSP")
        finally:p.terminate();p.wait(timeout=10)

if __name__=="__main__":main(str(Path(sys.argv[1]).resolve()),sys.argv[2])
