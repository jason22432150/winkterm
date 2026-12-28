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
        env.update(HOME=str(private),USERPROFILE=str(private),WINKTERM_DESKTOP_OPERATOR_HOME=str(home),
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
            cursor_dir=home/"AppData"/"Local"/"cursor-agent"
            cursor_dir.mkdir(parents=True)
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
                    assert not events(one) and not events(two),"Discovery must not execute a CLI"
                    print("PASS: official Windows Codex path discovered without selecting or executing the CLI")
                    cursor_row=next(p for p in inv["providers"] if p["provider"]=="cursor")
                    assert cursor_row["native_terminal_available"] is True
                    assert cursor_row["available"] is False and cursor_row["chat_selection"] is None
                    assert cursor_row["run_supported"] is False
                    assert len(cursor_row["candidates"])==2 and Path(cursor_row["candidates"][0]).samefile(cursor)
                    assert Path(cursor_row["candidates"][1]).samefile(cursor_dir/"cursor-agent.cmd")
                    assert req("POST",BASE+"/discover",{"provider":"cursor","path":str(cursor),"confirmed":True})[0]>=400
                    print("PASS: Cursor launcher metadata found; isolated discover is disabled; native terminal presentation only")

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
                # Reselecting a different executable invalidates the old ID.
                (two.parent/"account-fixture-mode").write_text("logged-out")
                pin2=select(two);assert pin2!=pin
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
                proc.stdin.close()
                assert proc.wait(timeout=15)==0
                assert proc.stdout.read()==b"","Private stdout must contain only readiness"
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
