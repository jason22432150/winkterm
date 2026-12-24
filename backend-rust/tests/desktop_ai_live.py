"""Actual Linux/macOS sidecar + synthetic loopback model. No real accounts."""
import http.client
import http.server
import json
import os
from pathlib import Path
import secrets
import select
import subprocess
import sys
import tempfile
import threading
from urllib.parse import urlsplit

class MockModel(http.server.BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def reply(self, data, content_type):
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length",str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def do_GET(self):
        assert self.path=="/v1/models" and "Authorization" not in self.headers
        self.reply(b'{"data":[{"id":"fixture"}]}',"application/json")
    def do_POST(self):
        assert self.path=="/v1/chat/completions" and "Authorization" not in self.headers
        body=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert body["model"]=="fixture" and body["stream"] is True and "tools" not in body
        assert "Reply with OK only" in json.dumps(body["messages"])
        self.reply(b'data: {"choices":[{"index":0,"delta":{"content":"OK"},"finish_reason":null}]}\r\n\r\ndata: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}\r\n\r\ndata: [DONE]\r\n\r\n',"text/event-stream")

def test(binary):
    with tempfile.TemporaryDirectory(prefix="winkterm-desktop-ai-") as temp:
        root=Path(temp); web=root/"web"; web.mkdir(); (web/"index.html").write_text("<title>Desktop AI fixture</title>")
        model=http.server.ThreadingHTTPServer(("127.0.0.1",0),MockModel)
        thread=threading.Thread(target=model.serve_forever,daemon=True);thread.start()
        key=secrets.token_hex(32)
        env={n:v for n,v in os.environ.items() if not n.startswith("WINKTERM_") and not n.endswith("_API_KEY")}
        env.update(HOME=temp,USERPROFILE=temp,WINKTERM_DESKTOP_READY="1",WINKTERM_BIND="127.0.0.1:0",
                   WINKTERM_STATIC_DIR=str(web),WINKTERM_DB_PATH=str(root/"desktop.sqlite3"),WINKTERM_WEB_ACCESS_KEY=key)
        p=None
        def start():
            p=subprocess.Popen([binary],cwd=root,env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
            try:
                assert select.select([p.stdout],[],[],20)[0]
                msg=json.loads(p.stdout.readline(4097));assert msg["event"]=="ready"
                return p,urlsplit(msg["origin"]).port
            except BaseException:
                p.kill();p.wait();raise
        def stop(p):
            if not p.stdin.closed:p.stdin.close()
            try:assert p.wait(timeout=15)==0
            finally:
                if p.poll() is None:p.kill();p.wait()
        def req(method,path,payload=None,*,auth=True,origin=None,host=None):
            conn=http.client.HTTPConnection("127.0.0.1",port,timeout=20)
            headers={"Content-Type":"application/json"}
            if auth:headers["X-Access-Key"]=key
            if origin:headers["Origin"]=origin
            if host:headers["Host"]=host
            try:
                conn.request(method,path,None if payload is None else json.dumps(payload),headers)
                r=conn.getresponse();raw=r.read()
                return r.status,json.loads(raw) if raw and r.getheader("Content-Type","").startswith("application/json") else None
            finally:conn.close()
        try:
            p,port=start(); path="/api/desktop-ai/models"; origin=f"http://127.0.0.1:{port}"
            assert req("GET",path,auth=False)[0]==401
            assert req("GET",path,origin="https://invalid.invalid")[0]==404
            assert req("GET",path,host="foreign.invalid")[0]==404
            assert req("GET",path,origin=origin)==(200,{"revision":0,"profiles":[]})
            body={"revision":0,"provider":"openai","model":"fixture","base_url":f"http://127.0.0.1:{model.server_port}/v1","default":True,"secret_action":"remove","api_key":None}
            assert req("POST",path,{**body,"base_url":"http://invalid.invalid/v1"})[0]==400
            assert req("POST",path,body)[0]==200
            assert req("POST",path,body)[0]==400
            profiles=req("GET",path)[1]["profiles"];assert len(profiles)==1 and "credential_id" not in profiles[0]
            pid=profiles[0]["id"]
            assert req("POST",path+"/"+pid+"/discover")== (200,{"models":["fixture"]})
            inv=req("GET","/api/ai/models")[1];assert inv["enabled"] and inv["models"]==[{"provider":"openai","model":"fixture","is_default":True}]
            assert req("POST","/api/ai/models/probe",{"provider":"openai","model":"fixture"})[0]==200
            assert req("GET","/api/desktop-ai/agents",auth=False)[0]==401
            assert req("GET","/api/desktop-ai/agents")[0]==200
            assert req("POST","/api/desktop-ai/cloud/key-status",auth=False)[0]!=200
            stop(p);p,port=start()
            assert req("GET",path)[1]["profiles"][0]["id"]==pid
            assert req("DELETE",path+"/"+pid,{"revision":1})[0]==200
            assert req("GET","/api/ai/models")[1]["models"]==[]
            print("PASS: real desktop-sidecar auth, model state, provider discovery/probe, restart/delete, local/cloud gates")
        finally:
            if p and p.poll() is None:stop(p)
            model.shutdown();model.server_close();thread.join(timeout=3)
if __name__=="__main__": test(str(Path(sys.argv[1]).resolve()))
