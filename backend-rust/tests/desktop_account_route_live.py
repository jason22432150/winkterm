#!/usr/bin/env python3
"""Actual isolated desktop sidecar account routes with an offline native fake CLI.
Works with native Windows PE and Linux ELF fixture builds. No real provider.
"""
import http.client
import json
import os
from pathlib import Path
import queue
import secrets
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from urllib.parse import urlsplit

BASE="/api/desktop-ai/agents"

def test(binary, fixture, web):
    with tempfile.TemporaryDirectory(prefix="winkterm-account-route-") as t:
        root=Path(t).resolve()
        app=root/"app"; home=root/"home"
        if os.name=="nt":
            # This test starts a daemon directly rather than via the launcher.
            # Windows mkdir(mode=0o700) is not the protected DB ACL contract.
            subprocess.run([str(binary),"vault-init-private-dir","--output",str(app)],
                           check=True,timeout=20)
        else:
            app.mkdir(mode=0o700)
        home.mkdir(mode=0o700)
        private=root/"private"; private.mkdir(mode=0o700)
        key=secrets.token_hex(32)
        allowed={k for k in ("SystemRoot","WINDIR","PATH","TEMP","TMP","COMSPEC","LANG","LC_ALL","LC_CTYPE","TZ")}
        env={k:v for k,v in os.environ.items() if k.upper() in {x.upper() for x in allowed}}
        # Match the actual Windows launcher's Rust canonicalize spelling.
        # CMD rejects this verbatim prefix as a UNC working directory.
        private_env=(r"\\?"+"\\"+str(private)) if os.name=="nt" and not str(private).startswith(r"\\?") else str(private)
        env.update(HOME=private_env,USERPROFILE=private_env,WINKTERM_DESKTOP_OPERATOR_HOME=str(home),
            WINKTERM_DESKTOP_READY="1",WINKTERM_STATIC_DIR=str(web),
            WINKTERM_DB_PATH=str(app/"desktop.sqlite3"),WINKTERM_BIND="127.0.0.1:0",
            WINKTERM_WEB_ACCESS_KEY=key)
        paths=[]
        for i in range(2):
            # Mirror the official Windows desktop Codex installation inside
            # the synthetic operator home; the second CLI stays unlisted.
            dir=(home/"AppData"/"Local"/"Programs"/"OpenAI"/"Codex"/"bin"
                 if os.name=="nt" and i==0 else root/f"fixture-{i}")
            dir.mkdir(mode=0o700,parents=True)
            codex=dir/("codex.exe" if os.name=="nt" else "codex")
            shutil.copy2(fixture,codex)
            codex.chmod(0o700)
            (dir/"account-fixture-mode").write_text("connected")
            paths.append(codex)
        if os.name=="nt":
            cursor_dir=home/"Redirected Local AppData"/"cursor-agent"
            cursor_dir.mkdir(parents=True)
            app_data=home/"AppData"/"Roaming"
            app_data.mkdir()
            project=home/"WinkTerm-chat"
            project.mkdir()
            env.update(WINKTERM_DESKTOP_OPERATOR_LOCAL_APP_DATA=str(cursor_dir.parent),
                       WINKTERM_DESKTOP_OPERATOR_APP_DATA=str(app_data))
            cursor=cursor_dir/"agent.cmd"
            cursor.write_text("@echo off\r\nexit /b 91\r\n")
            (cursor_dir/"cursor-agent.cmd").write_text("@echo off\r\nexit /b 91\r\n")
            (cursor_dir/"agent.ps1").write_text("exit 91")
        with subprocess.Popen([str(binary)],cwd=root,env=env,stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE,stderr=subprocess.DEVNULL) as proc:
            try:
                result=queue.Queue(maxsize=1)
                threading.Thread(target=lambda:result.put(proc.stdout.readline(4097)),daemon=True).start()
                ready=json.loads(result.get(timeout=30))
                assert ready["event"]=="ready"
                origin=ready["origin"];port=urlsplit(origin).port
                def req(method,path,payload=None,*,auth=True,source=origin):
                    c=http.client.HTTPConnection("127.0.0.1",port,timeout=20)
                    headers={"Content-Type":"application/json","Origin":source}
                    if auth:headers["X-Access-Key"]=key
                    try:
                        c.request(method,path,body=json.dumps(payload) if payload is not None else None,headers=headers)
                        response=c.getresponse(); raw=response.read()
                        # Ensure no identity, diagnostics or secrets cross the HTTP boundary.
                        for canary in (key,"private-canary","changed-canary"):
                            assert canary.encode() not in raw
                        return response.status,json.loads(raw) if response.getheader("content-type","").startswith("application/json") and raw else None
                    finally:c.close()
                def account(action, selection, confirm=None, **kw):
                    p={"selection":selection}
                    if confirm is not None:p["confirmed"]=confirm
                    return req("POST",BASE+"/account/"+action,p,**kw)
                def select(codex):
                    status,_=req("POST",BASE+"/discover",{"provider":"codex","path":str(codex),"confirmed":True})
                    assert status==200,("discover",status)
                    status,inv=req("GET",BASE)
                    assert status==200
                    row=next(p for p in inv["providers"] if p["provider"]=="codex")
                    assert row["chat_capability"]=="text_only"
                    assert row["chat_selection"]
                    return row["chat_selection"]
                def events(codex):
                    path=codex.parent/"account-fixture-events"
                    if not path.exists():return []
                    return path.read_text().splitlines()
                def wait_state(selection, expected):
                    for _ in range(150):
                        status,body=account("status",selection)
                        assert status==200 and set(body)=={"state"},("status contract",status)
                        if body["state"]==expected:return
                        assert body["state"]=="waiting",("unexpected state",body["state"])
                        time.sleep(.1)
                    raise AssertionError("Timed out waiting for synthetic account state")
                def wait_read(codex, count):
                    for _ in range(100):
                        if events(codex).count("account/read")>=count:return
                        time.sleep(.1)
                    raise AssertionError("Native fixture did not reach account/read")
                one,two=paths
                if os.name=="nt":
                    status,inv=req("GET",BASE)
                    assert status==200
                    row=next(p for p in inv["providers"] if p["provider"]=="codex")
                    assert len(row["candidates"])==1 and Path(row["candidates"][0]).samefile(one), (
                        "official Windows Codex install not discovered",row["candidates"])
                    assert row["available"] is False and row["chat_selection"] is None
                    assert row["native_windows"] is True and not row["candidates"][0].startswith(r"\\?")
                    assert Path(row["native_codex_home"])==home/".codex"
                    assert Path(row["native_project"]).samefile(project)
                    assert not (home/".codex").exists(),"Do not create or read login material during guidance"
                    assert req("GET",BASE,auth=False)[0]>=400
                    assert not events(one) and not events(two),"Discovery must not execute a CLI"
                    print("PASS: official Windows Codex path discovered without selecting or executing the CLI")
                    cursor_row=next(p for p in inv["providers"] if p["provider"]=="cursor")
                    assert cursor_row["native_terminal_available"] is True
                    assert cursor_row["available"] is False and cursor_row["chat_selection"] is None
                    assert cursor_row["run_supported"] is False
                    assert len(cursor_row["candidates"])==2 and Path(cursor_row["candidates"][0]).samefile(cursor)
                    assert Path(cursor_row["candidates"][1]).samefile(cursor_dir/"cursor-agent.cmd")
                    profile=cursor_row["native_cursor_profile"]
                    assert set(profile)=={"home","app_data","local_app_data"}
                    assert Path(profile["home"]).samefile(home)
                    assert Path(profile["app_data"]).samefile(app_data)
                    assert Path(profile["local_app_data"]).samefile(cursor_dir.parent)
                    assert all(not p.startswith(r"\\?") for p in profile.values())
                    assert req("POST",BASE+"/discover",{"provider":"cursor","path":str(cursor),"confirmed":True})[0]>=400
                    print("PASS: Cursor launcher metadata found; isolated discover is disabled; native terminal presentation only")
                    # Actual packaged sidecar + ConPTY shell: the private
                    # directory is normalized; profile metadata is stripped.
                    from ws_live import issue, upgrade, send_frame, send_control, recv_frame
                    sid="native-cmd-cwd-fixture"
                    status,term=upgrade(port,issue(port,key,sid),session=sid,origin=origin)
                    assert status==101
                    try:
                        send_frame(term,1,b"set wt_cwd_suffix=ok\r")
                        payload=(f'if /i "%CD%"=="{private}" '
                                 'if not defined WINKTERM_DESKTOP_OPERATOR_HOME '
                                 'if not defined WINKTERM_DESKTOP_OPERATOR_APP_DATA '
                                 'if not defined WINKTERM_DESKTOP_OPERATOR_LOCAL_APP_DATA '
                                 'if not defined APPDATA if not defined LOCALAPPDATA '
                                 f'if /i "%USERPROFILE%"=="{private_env}" '
                                 'echo winkterm-cwd-%wt_cwd_suffix%\r')
                        send_frame(term,1,payload.encode())
                        data=bytearray(); deadline=time.monotonic()+15
                        while b"winkterm-cwd-ok" not in data:
                            opcode,frame=recv_frame(term,deadline)
                            assert opcode!=8
                            if opcode==9:send_control(term,10,frame)
                            elif opcode==1:
                                data.extend(frame);assert len(data)<1024*1024
                        print("PASS: real Windows CMD runs in normalized private home; operator metadata not inherited by PTY")
                    finally:
                        term.close()

                pin=select(one)
                assert account("status",pin,auth=False)[0]>=400
                assert account("status",pin,source="https://fixture.invalid")[0]>=400
                assert account("start",pin)[0]>=400
                assert account("cancel",pin)[0]>=400
                assert account("status",str(uuid.uuid4()))[0]>=400
                assert account("status",pin)==(200,{"state":"connected"})
                wait_read(one,1)
                status,body=account("start",pin,True)
                assert status==200 and body["state"] in ("waiting","connected")
                wait_state(pin,"connected");wait_read(one,2)
                assert "unexpected" not in events(one)
                if os.name=="nt":
                    # Exact verified selection and account-bound Windows catalog;
                    # only metadata on the same restricted native app-server.
                    catalog_path=BASE+"/model-catalog"
                    query={"provider":"codex","confirmed":True,"selection":pin}
                    assert req("POST",catalog_path,query,auth=False)[0]>=400
                    assert req("POST",catalog_path,{**query,"confirmed":False})[0]>=400
                    assert req("POST",catalog_path,{"provider":"codex","confirmed":True})[0]>=400
                    assert req("POST",catalog_path,{**query,"selection":str(uuid.uuid4())})[0]==409
                    fixture_mode=one.parent/"account-fixture-mode"
                    fixture_mode.write_text("catalog-hold")
                    job=queue.Queue(maxsize=1)
                    def fetch_catalog():
                        try:job.put(req("POST",catalog_path,query))
                        except Exception as e:job.put(e)
                    threading.Thread(target=fetch_catalog,daemon=True).start()
                    for _ in range(150):
                        if "model/list" in events(one):break
                        time.sleep(.1)
                    else:raise AssertionError("catalog did not reach metadata RPC")
                    # A simultaneous auth start, re-verify, or chat cannot
                    # open another process over the same isolated account.
                    assert account("start",pin,True)[0]==409
                    assert req("POST",BASE+"/discover",{"provider":"codex","path":str(one),"confirmed":True})[0]==409
                    chat_request={"provider":"codex","selection":pin,"model":"fixture-one",
                                  "messages":[{"role":"user","content":"offline gate fixture"}],"confirmed":True}
                    assert req("POST",BASE+"/chat",chat_request)[0]==409
                    (one.parent/"catalog-fixture-release").write_text("release")
                    expected={"models":["fixture-one","fixture-two"],"default_model":"fixture-one","source":"vendor_catalog"}
                    assert job.get(timeout=20)==(200,expected)
                    # No stale or missing account, arbitrary metadata, or raw
                    # provider diagnostic is allowed to become a model choice.
                    empty={"models":[],"default_model":None,"source":"unavailable"}
                    for mode in ("catalog-logged-out","catalog-changed"):
                        fixture_mode.write_text(mode)
                        n=events(one).count("model/list")
                        assert req("POST",catalog_path,query)[0]==409
                        assert events(one).count("model/list")==n
                    fixture_mode.write_text("catalog-error")
                    assert req("POST",catalog_path,query)==(200,empty)
                    fixture_mode.write_text("catalog-changed-after-read")
                    assert req("POST",catalog_path,query)[0]==409
                    assert "unexpected" not in events(one) and "login-start" not in events(one)
                    assert events(one).count("catalog/read")==5
                    fixture_mode.write_text("connected")
                    print("PASS: verified native Windows model metadata, account binding, redaction, request/operation gate and contained cleanup; no model turns")
                # Reselecting a different executable invalidates the old ID.
                (two.parent/"account-fixture-mode").write_text("logged-out")
                pin2=select(two);assert pin2!=pin
                if os.name=="nt":assert req("POST",catalog_path,query)[0]==409
                assert account("status",pin)[0]>=400
                assert account("start",pin,True)[0]>=400
                assert account("status",pin2)==(200,{"state":"not_connected"})
                wait_read(two,1)
                # Cancel a real Job/process-group owned in-flight account/read.
                # No login URL is emitted, so no real browser can ever open.
                (two.parent/"account-fixture-mode").write_text("delay")
                status,body=account("start",pin2,True)
                assert status==200 and body["state"]=="waiting"
                wait_read(two,2)
                assert account("cancel",pin2,True)==(200,{"state":"cancelled"})
                wait_state(pin2,"cancelled")
                # A new explicit verify is blocked until previous process
                # cleanup has completed, and can then be retried.
                for _ in range(100):
                    status,_=req("POST",BASE+"/discover",{"provider":"codex","path":str(two),"confirmed":True})
                    if status==200:break
                    assert status==409
                    time.sleep(.1)
                else:raise AssertionError("Cancelled account operation never released its lease")
                assert not any(x in events(two) for x in ("unexpected","late"))
                # Exercise a real sidecar login route, but simulate the native parent's
                # private pipe response rather than launching any real browser.
                (two.parent/"account-fixture-mode").write_text("broker-login")
                pin3=select(two)
                assert account("start",pin3,True)==(200,{"state":"waiting"})
                requests=queue.Queue(maxsize=1)
                threading.Thread(target=lambda:requests.put(proc.stdout.readline(9001)),daemon=True).start()
                frame=json.loads(requests.get(timeout=20))
                assert set(frame)=={"event","id","url"} and frame["event"]=="browser-open"
                uuid.UUID(frame["id"])
                expected="https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback&response_type=code&code_challenge_method=S256&code_challenge=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx&state=synthetic-state&client_id=test"
                assert frame["url"]==expected
                # No successful completion before a genuine matching acknowledgement.
                assert "post-login-read" not in events(two)
                wrong={"event":"browser-result","id":str(uuid.uuid4()),"opened":True}
                proc.stdin.write((json.dumps(wrong)+"\n").encode());proc.stdin.flush()
                time.sleep(.1)
                assert "post-login-read" not in events(two)
                ack={"event":"browser-result","id":frame["id"],"opened":True}
                proc.stdin.write((json.dumps(ack)+"\n").encode());proc.stdin.flush()
                wait_state(pin3,"connected")
                assert events(two).count("post-login-read")==1
                assert not any(x in events(two) for x in ("unexpected","late"))
                print("PASS: validated synthetic OAuth passed only through private parent pipe; correlated ack required; no browser/provider opened")
                proc.stdin.close()
                assert proc.wait(timeout=15)==0
                assert proc.stdout.read()==b"","Private stdout must contain only readiness and the consumed browser request"
                print("PASS: actual desktop account route: exact local auth, confirmation, redaction, already connected, stale selection, logged-out state, in-flight cancellation and lease release; no real browser/provider")
            finally:
                if proc.poll() is None:
                    proc.stdin.close()
                    try:proc.wait(timeout=15)
                    except subprocess.TimeoutExpired:proc.kill();proc.wait(timeout=5)

if __name__=="__main__":
    if len(sys.argv)!=4:
        raise SystemExit("Usage: desktop_account_route_live.py <sidecar> <native-fixture> <static-export>")
    test(*(Path(arg).resolve(strict=True) for arg in sys.argv[1:]))
