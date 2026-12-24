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
        root=Path(temp).resolve()
        app=root/"app-data";app.mkdir()
        operator=root/"operator";operator.mkdir()
        # Model a real operator with an agent installed in their home. The
        # isolated CLI receives a separate HOME; these are empty fixtures.
        private_home=root/"runtime-home";private_home.mkdir()
        bin_dir=operator/".local"/"bin";bin_dir.mkdir(parents=True)
        credentials=operator/".cursor"/"fixture";credentials.mkdir(parents=True)
        projects=operator/"Projects";project=projects/"demo";project.mkdir(parents=True)
        alias=projects/"config-alias";alias.symlink_to(credentials,target_is_directory=True)
        foreign=root/"another-home";foreign_project=foreign/"project";foreign_project.mkdir(parents=True)
        (foreign/".cursor").mkdir()
        web=root/"web";web.mkdir();(web/"index.html").write_text("<title>Desktop AI fixture</title>")
        model=http.server.ThreadingHTTPServer(("127.0.0.1",0),MockModel)
        thread=threading.Thread(target=model.serve_forever,daemon=True);thread.start()
        key=secrets.token_hex(32)
        # No host account, token, SSH-agent socket or provider configuration.
        env={n:os.environ[n] for n in ("PATH","LANG","LC_ALL","LC_CTYPE","TZ") if n in os.environ}
        env.update(HOME=str(private_home),USERPROFILE=str(private_home),WINKTERM_DESKTOP_OPERATOR_HOME=str(operator),WINKTERM_DESKTOP_READY="1",WINKTERM_BIND="127.0.0.1:0",
                   WINKTERM_STATIC_DIR=str(web),WINKTERM_DB_PATH=str(app/"desktop.sqlite3"),WINKTERM_WEB_ACCESS_KEY=key)
        version_marker=root/"verified-version"
        codex=bin_dir/"codex"
        # Disposable mock on a fixed candidate path only. Implements the
        # actual version/list handshake and refuses a model flag when using default.
        import shlex
        codex.write_text("#!/bin/sh\n"+f"MARKER={shlex.quote(str(version_marker))}\n"+r"""
if [ "$1" = "--version" ]; then printf verified > "$MARKER"; printf 'codex-cli 0.174.0\n'; exit 0; fi
if [ "$1 $2 $3" = "app-server --listen stdio://" ]; then
  IFS= read -r a || exit 1
  case "$a" in *'"method":"initialize"'*) ;; *) exit 1;; esac
  printf '%s\n' '{"id":1,"result":{}}'
  IFS= read -r a || exit 1
  case "$a" in *'"method":"initialized"'*) ;; *) exit 1;; esac
  IFS= read -r a || exit 1
  case "$a" in *'"method":"model/list"'*) ;; *) exit 1;; esac
  printf '%s\n' '{"id":2,"result":{"data":[{"model":"fixture-codex"},{"model":"fixture-codex"},{"model":"hidden-test","hidden":true},{"model":"--unsafe"}]}}'
  exit 0
fi
for arg; do [ "$arg" = "--model" ] && exit 72; done
IFS= read -r line || :
printf '%s\n' '{"type":"thread.started","thread_id":"11111111-1111-1111-1111-111111111111"}' '{"type":"item.completed","item":{"type":"agent_message","text":"Default model fixture"}}' '{"type":"turn.completed"}'
""");codex.chmod(0o700)
        cursor=bin_dir/"agent"
        cursor.write_text(r"""#!/bin/sh
if [ "$1" = --version ]; then printf 'cursor 1.2.3\n'; else printf 'Available models:\n  fixture-cursor - Fixture display\n'; fi
""");cursor.chmod(0o700)
        claude=bin_dir/"claude";claude.write_text("#!/bin/sh\n");claude.chmod(0o600)
        # Wrong-target symlink and relative/nonexecutable paths should not
        # appear as usable CLI candidates.
        (bin_dir/"cursor-agent").symlink_to(codex)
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
            draft={"revision":0,"provider":"openai","base_url":f"http://127.0.0.1:{model.server_port}/v1","profile_id":None,"secret_action":"remove","api_key":None,"confirmed":True}
            assert req("POST",path+"/discover-draft",draft,auth=False)[0]==401
            assert req("POST",path+"/discover-draft",{**draft,"confirmed":False})[0]==400
            assert req("POST",path+"/discover-draft",{**draft,"base_url":"http://invalid.invalid/v1"})[0]==400
            assert req("POST",path+"/discover-draft",draft)==(200,{"models":["fixture"]})
            assert req("GET",path)[1]=={"revision":0,"profiles":[]}
            agents="/api/desktop-ai/agents"
            inventory=req("GET",agents)[1]
            by_provider={p["provider"]:p for p in inventory["providers"]}
            assert str(codex) in by_provider["codex"]["candidates"] and not by_provider["codex"]["available"]
            assert str(cursor) in by_provider["cursor"]["candidates"] and str(bin_dir/"cursor-agent") not in by_provider["cursor"]["candidates"]
            assert str(claude) not in by_provider["claude"]["candidates"] and by_provider["claude"]["vendor_aliases"]==["sonnet","opus","haiku"]
            assert not version_marker.exists(),"Discovery must not execute any CLI"
            assert req("POST",agents+"/discover",{"provider":"codex","path":str(codex),"confirmed":False})[0]==400
            assert req("POST",agents+"/discover",{"provider":"codex","path":str(codex),"confirmed":True})[0]==200
            assert version_marker.read_text()=="verified"
            assert req("POST",agents+"/model-catalog",{"provider":"codex","confirmed":False})[0]==400
            assert req("POST",agents+"/model-catalog",{"provider":"codex","confirmed":True},auth=False)[0]==401
            assert req("POST",agents+"/model-catalog",{"provider":"codex","confirmed":True})==(200,{"models":["fixture-codex"],"source":"vendor_catalog"})
            assert req("POST",agents+"/discover",{"provider":"cursor","path":str(cursor),"confirmed":True})[0]==200
            assert req("POST",agents+"/model-catalog",{"provider":"cursor","confirmed":True})==(200,{"models":["fixture-cursor"],"source":"vendor_catalog"})
            assert req("POST",agents+"/pick-path",{"kind":"project","provider":None,"confirmed":False})[0]==400
            assert req("POST",agents+"/pick-path",{"kind":"project","provider":None,"confirmed":True},auth=False)[0]==401
            if sys.platform!="darwin":assert req("POST",agents+"/pick-path",{"kind":"project","provider":None,"confirmed":True})[0]==501
            # Only the exact operator home is exempt from the ancestor
            # marker scan. Neither that directory nor private descendants,
            # symlink aliases or foreign config-bearing ancestors are projects.
            for rejected in (operator,root,credentials.parent,credentials,alias,app,foreign_project):
                assert req("POST",agents+"/project",{"path":str(rejected),"confirmed":True})[0]==400, rejected
            assert req("GET",agents)[1]["projects"]==[]
            assert req("POST",agents+"/project",{"path":str(project),"confirmed":False})[0]==400
            st,approved=req("POST",agents+"/project",{"path":str(project),"confirmed":True});assert st==200
            assert req("GET",agents)[1]["projects"][0]["path"]==str(project)
            start_payload={"provider":"codex","project_id":approved["id"],"model":"__vendor_default__","prompt":"fixture only","mode":"read_only","confirmed":True}
            assert req("POST",agents+"/start",{**start_payload,"confirmed":False})[0]==400
            marker=projects/".cursor";marker.mkdir()
            assert req("POST",agents+"/start",start_payload)[0]==409
            assert req("GET",agents)[1]["tasks"]==[]
            marker.rmdir()
            st,task=req("POST",agents+"/start",start_payload);assert st==200
            import time
            for _ in range(80):
                status=req("GET",agents+"/"+task["id"])[1]
                if status["state"]!="running":break
                time.sleep(.05)
            assert status["state"]=="completed" and status["can_resume"] and status["answer"]=="Default model fixture",status["state"]
            # A recorded successful session is not a reusable grant after
            # the directory changes. Recheck on resume as well as start.
            (project/".mcp.json").write_text("{}")
            assert req("POST",agents+"/"+task["id"]+"/resume",{"prompt":"fixture again","confirmed":True})[0]==409
            assert len(req("GET",agents)[1]["tasks"])==1
            print("PASS: normal project with .cursor sibling; private roots, aliases, foreign ancestors, missing consent and changed project on start/resume refused")
            print("PASS: exact CLI path discovery without execution, verification, catalog (Codex RPC + Cursor CLI), default omitted, project consent and unsaved model discovery")
            body={"revision":0,"provider":"openai","model":"fixture","base_url":f"http://127.0.0.1:{model.server_port}/v1","default":True,"secret_action":"remove","api_key":None}
            assert req("POST",path,{**body,"base_url":"http://invalid.invalid/v1"})[0]==400
            assert req("POST",path,body)[0]==200
            assert req("POST",path,body)[0]==400
            profiles=req("GET",path)[1]["profiles"];assert len(profiles)==1 and "credential_id" not in profiles[0]
            pid=profiles[0]["id"]
            assert req("POST",path+"/"+pid+"/discover")== (200,{"models":["fixture"]})
            assert req("POST",path+"/discover-draft",{**draft,"profile_id":pid,"revision":1,"base_url":draft["base_url"]+"/","secret_action":"retain"})==(200,{"models":["fixture"]})
            assert req("GET",path)[1]["revision"]==1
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
