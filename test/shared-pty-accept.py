#!/usr/bin/env python3
"""Real HTTP/WS Rust sidecar acceptance; requires Node and Python 3 (stdlib only).
Run: python3 test/shared-pty-accept.py backend-rust/target/debug/winkterm-rust
All shell and API actions use disposable loopback fixture accounts only."""
import asyncio, base64, json, os, re, secrets, socket, subprocess, sys, tempfile, time, urllib.error, urllib.request
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT/"backend-rust"/"tests"))
from ws_live import upgrade, recv_frame, send_frame
from urllib.parse import urlsplit

class FixtureSocket:
    """Use the existing test transport; never contact a non-loopback endpoint."""
    def __init__(self,url,origin):self.url,self.origin=url,origin
    async def __aenter__(self):
        u=urlsplit(self.url)
        assert u.scheme=="ws" and u.hostname=="127.0.0.1"
        status,self.sock=upgrade(u.port,None,path=u.path+"?"+u.query,origin=self.origin)
        assert status==101
        return self
    async def __aexit__(self,*_):self.sock.close()
    async def send(self,s):send_frame(self.sock,1,s.encode())
    async def recv(self):
        deadline=time.monotonic()+20
        while True:
            opcode,data=await asyncio.to_thread(recv_frame,self.sock,deadline)
            if opcode in (1,2):return data
            if opcode==9:send_frame(self.sock,10,data)
            if opcode==8:raise EOFError("terminal closed")

KEY=secrets.token_hex(32)
OTHER=secrets.token_hex(32)
OPS={"actions":["cwd","system","utc"],"confirmed":True}
def call(base,path,method="GET",body=None,key=KEY):
    headers={"Content-Type":"application/json"}
    if key:headers["X-Access-Key"]=key
    req=urllib.request.Request(base+path,method=method,headers=headers,data=json.dumps(body).encode() if body is not None else None)
    try:
        with urllib.request.urlopen(req,timeout=4) as r:
            b=r.read();return r.status,json.loads(b) if b else None
    except urllib.error.HTTPError as e:return e.code,None
def ticket(base,tab):
    s,v=call(base,"/api/auth/ws-ticket","POST",{"session_id":tab,"terminal_type":"local","connection_id":None})
    assert s==200,s
    return base.replace("http:","ws:")+"/ws/terminal/"+tab+"?ticket="+v["ticket"]
def open_mail(base,tab):
    s,v=call(base,"/api/shared-pty/open","POST",{"target":{"type":"local","session_id":tab}})
    assert s==200,s
    return v
def route(box,op=""):return "/api/shared-pty/"+box["id"]+op
def offer(base,box,key=KEY,body=OPS):return call(base,route(box,"/offer"),"POST",body,key)[0]
def take(base,box):return call(base,route(box,"/take"),"POST",{"token":box["token"]},None)[0]
def marker(kind,nonce):return "\x1b]777;winkterm-shared;"+kind+";"+nonce
async def read_until(ws,predicate):
    async def go():
        out=""
        while True:
            r=await ws.recv();out=(out+(r.decode("utf-8","replace") if isinstance(r,bytes) else r))[-131072:]
            if predicate(out):return out
    try:return await asyncio.wait_for(go(),20)
    except asyncio.TimeoutError:raise AssertionError("PTY did not reach expected state; confidential frame withheld") from None
async def helper(ws,base,box):
    n=secrets.token_hex(16)
    cmd=subprocess.check_output(["node","--input-type=module","-e","import {helperCommand} from './frontend/src/lib/sharedHelper.mjs';console.log(helperCommand(process.argv[1],process.argv[2],'0'.repeat(64),process.argv[3]))",base,box["id"],n],cwd=ROOT,text=True).rstrip("\n")
    assert box["token"] not in cmd
    assert len(cmd.encode("ascii"))<=768 and "\n" not in cmd
    with urllib.request.urlopen(base+"/api/shared-pty/bootstrap",timeout=4) as r:
        assert r.headers["Cache-Control"]=="no-store"
        assert r.headers["X-Content-Type-Options"]=="nosniff"
        assert r.read(16385)==(ROOT/"backend-rust/src/shared_pty_helper.py").read_bytes()
    await ws.send(cmd+"\r")
    await read_until(ws,lambda s:marker("prompt",n)+"\x07" in s and s.rstrip().endswith("WinkTerm one-time token (hidden):"))
    await ws.send(box["token"]+"\r")
    ready=await read_until(ws,lambda s:marker("ready",n)+"\x07" in s)
    assert box["token"] not in ready
    return n
async def run(base,tmp):
    cwd=Path(tmp)/"user-chosen-working-directory";cwd.mkdir()
    async with FixtureSocket(ticket(base,"accept-a"),origin=base) as a:
        await a.send("cd '"+str(cwd)+"'; printf '\\nACCEPT_PTY_READY\\n'\r")
        await read_until(a,lambda s:"\r\nACCEPT_PTY_READY\r\n" in s)
        box=open_mail(base,"accept-a")
        assert offer(base,box,key=OTHER)!=200
        assert call(base,"/api/shared-pty/open","POST",{"target":{"type":"local","session_id":"accept-a"}},OTHER)[0]!=200
        assert offer(base,box,body={"actions":["cwd","cwd"],"confirmed":True})!=200
        n=await helper(a,base,box)
        assert offer(base,box,body={"actions":["cwd"],"confirmed":False})!=200
        await asyncio.sleep(1.3)
        assert offer(base,box)==200
        got=await read_until(a,lambda s:marker("done",n)+"\x07" in s)
        m=re.search(re.escape(marker("result",n))+r";([A-Za-z0-9+/=]+)\x07",got)
        assert m,"Missing bounded result"
        result=base64.b64decode(m[1],validate=True).decode("utf-8")
        assert str(cwd) in result and "$ pwd" in got and str(cwd) in got
        assert "$ uname" in got and "$ date" in got and box["token"] not in got
        assert take(base,box)!=200
        print("PASS: authenticated PTY, actual user cwd, confirmed batch, owner separation and replay refusal",flush=True)
        box=open_mail(base,"accept-a");n=await helper(a,base,box)
        await a.send("x")
        got=await read_until(a,lambda s:marker("done",n)+"\x07" in s)
        assert marker("result",n) not in got
        assert call(base,route(box),"DELETE")[0]==204 and take(base,box)!=200
        print("PASS: keyboard takeover aborts helper; revocation rejects polling",flush=True)
        box=open_mail(base,"accept-a");n=await helper(a,base,box)
        assert call(base,"/api/sessions/accept-a","DELETE")[0] in (200,204)
        assert offer(base,box)!=200 and take(base,box)!=200
        print("PASS: original closed PTY actor cannot receive a stale offer",flush=True)
async def main():
    binary=str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory(prefix="winkterm-shared-accept-") as tmp:
        with socket.socket() as s:s.bind(("127.0.0.1",0));port=s.getsockname()[1]
        base="http://127.0.0.1:"+str(port)
        env={k:v for k,v in os.environ.items() if not k.startswith("WINKTERM_") and k not in ("OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEX_HOME","CURSOR_API_KEY")}
        env.update(HOME=tmp,SHELL="/bin/bash",PS1="ACCEPT_SHELL> ",WINKTERM_BIND="127.0.0.1:"+str(port),WINKTERM_ALLOWED_ORIGINS=base,WINKTERM_DB_PATH=str(Path(tmp)/"db.sqlite"),WINKTERM_RBAC_USERS_JSON=json.dumps([{"id":"fixture-owner","role":"admin","token":KEY},{"id":"fixture-other","role":"admin","token":OTHER}]))
        proc=subprocess.Popen([binary],cwd=tmp,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            deadline=time.monotonic()+20
            while time.monotonic()<deadline:
                try:
                    if call(base,"/health")[0]==200:break
                except OSError:pass
                assert proc.poll() is None,"Sidecar exited"
                await asyncio.sleep(.1)
            else:raise AssertionError("Sidecar not ready")
            await run(base,tmp)
        finally:
            proc.terminate()
            try:proc.wait(3)
            except subprocess.TimeoutExpired:proc.kill();proc.wait()
if __name__=="__main__":asyncio.run(main())
