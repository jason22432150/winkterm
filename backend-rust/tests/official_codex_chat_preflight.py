"""Offline 0.180.0 protocol check, no credentials and never sends a turn."""
import json, os, select, subprocess, sys, tempfile, time
from urllib.parse import urlsplit, parse_qs
from pathlib import Path

def check(binary):
    with tempfile.TemporaryDirectory(prefix="winkterm-real-noauth-") as work:
        root=Path(work);subdirs=[root/x for x in ("home","codex","tmp","workspace")]
        for p in subdirs:p.mkdir(mode=0o700)
        env=dict(PATH="/usr/bin:/bin",HOME=str(subdirs[0]),CODEX_HOME=str(subdirs[1]),TMPDIR=str(subdirs[2]),HTTP_PROXY="http://127.0.0.1:9",HTTPS_PROXY="http://127.0.0.1:9",ALL_PROXY="http://127.0.0.1:9",NO_PROXY="127.0.0.1")
        result=subprocess.run([binary,"--version"],env=env,cwd=subdirs[3],capture_output=True,timeout=8)
        assert result.stdout.strip()==b"codex-cli 0.180.0"
        with subprocess.Popen([binary,"app-server","--listen","stdio://","--disable","hooks","-c","analytics.enabled=false","-c",'model_provider="openai"'],cwd=subdirs[3],env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,bufsize=0) as proc:
            def send(method,params,ident=None):
                data=dict(method=method,params=params)
                if ident is not None:data['id']=ident
                proc.stdin.write((json.dumps(data)+'\n').encode());proc.stdin.flush()
            def response(i):
                deadline=time.monotonic()+20
                while True:
                    assert select.select([proc.stdout],[],[],max(0,deadline-time.monotonic()))[0], 'timeout'
                    line=proc.stdout.readline()
                    assert line, 'early exit'
                    a=json.loads(line)
                    if a.get('id')==i:
                        assert 'error' not in a, (a.get('error') or {}).get('message','')[:160]
                        return a['result']
            try:
                send("initialize",{"clientInfo":{"name":"winkterm","version":"0.5.0"},"capabilities":{"experimentalApi":True}},1);response(1);send("initialized",{})
                send("account/read",{"refreshToken":False},2);account=response(2);assert account.get('account') is None
                print("PASS: official Codex reported no account in fresh isolated HOME.")
                # Exercise the actual sign-in protocol anonymously. Generate the official URL,
                # verify its shape in memory, and cancel immediately. No browser or authorization.
                send("account/read",{"refreshToken":True},5);refreshed=response(5)
                assert refreshed.get('requiresOpenaiAuth') is True and refreshed.get('account') is None
                send("account/login/start",{"type":"chatgpt"},6);login=response(6)
                assert login.get("type")=="chatgpt" and login.get("loginId")
                u=urlsplit(login["authUrl"]);assert (u.scheme,u.netloc,u.path)==("https","auth.openai.com","/oauth/authorize")
                q=parse_qs(u.query); cb=urlsplit(q["redirect_uri"][0])
                assert cb.hostname in ("localhost","127.0.0.1") and cb.scheme=="http" and cb.path=="/auth/callback"
                assert q["code_challenge_method"]==["S256"] and len(q["code_challenge"][0])==43
                send("account/login/cancel",{"loginId":login["loginId"]},7);assert response(7).get("status")=="canceled"
                print("PASS: actual signed-out account refresh, official loopback PKCE login URL and cancel; URL never opened or displayed.")
                # Probe the host-side isolation acknowledgment using no user message.
                send("thread/start",dict(ephemeral=True,isolatedDynamicTools=True,environments=[],selectedCapabilityRoots=[],useSearchMcp=False,allowProviderModelFallback=False,dynamicTools=[],baseInstructions="Respond with text only.",developerInstructions="Only answer the user's conversation.",modelProvider="openai",sandbox="read-only",approvalPolicy="never"),3)
                r=response(3)
                assert r.get('isolatedDynamicTools') is True
                assert r.get('thread',{}).get('ephemeral') is True
                assert r.get('instructionSources')==[] and r.get('approvalPolicy')=='never' and r['sandbox']['type']=='readOnly'
                assert r['sandbox'].get('networkAccess') is False
                assert r.get('modelProvider') == 'openai' and r['thread'].get('modelProvider') == 'openai'
                assert r['thread'].get('turns') == [] and r['thread'].get('projectId') is None
                assert r['thread'].get('environments') in (None, [])
                print("PASS: real official Codex 0.180.0 acknowledged no inherited instructions, built-in tools or MCP; no turn/start, no signed-in user, no model query.")
            finally:
                proc.stdin.close()
                try:proc.wait(timeout=3)
                except subprocess.TimeoutExpired:proc.kill();proc.wait(timeout=5)
if __name__=='__main__':check(str(Path(sys.argv[1]).resolve()))
