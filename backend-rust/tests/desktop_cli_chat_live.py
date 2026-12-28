#!/usr/bin/env python3
"""Actual desktop-ready sidecar; only trusted fake CLI, empty HOME, synthetic credentials.
Run: python3 tests/desktop_cli_chat_live.py /absolute/path/to/winkterm-rust
"""
import http.client
import json
import os
from pathlib import Path
import secrets
import select
import shutil
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlsplit

PRIVATE = 'fixture-private-must-not-leak'
TID, UID = 'fixture-thread', 'fixture-turn'
def emit(value): print(json.dumps(value), flush=True)

def fake():
    base = Path(__file__).resolve().parent
    def record(event):
        with (base/'events').open('a') as f: f.write(json.dumps(event)+'\n')
    args = sys.argv[1:]
    record({'argv':args})
    if args==['--version']:
        print('codex-cli 0.180.0')
        return
    if args==['login','status']:
        print('Logged in using ChatGPT')
        return
    assert args==['app-server','--listen','stdio://','--disable','hooks','-c','analytics.enabled=false','-c','model_provider="openai"','-c','cli_auth_credentials_store="file"'], args
    record({'mock_home':os.environ['CODEX_HOME']})
    assert all(not os.environ.get(k) for k in ('OPENAI_API_KEY','ANTHROPIC_API_KEY','SSH_AUTH_SOCK','WINKTERM_WEB_ACCESS_KEY'))
    assert Path(os.environ['CODEX_HOME']).name=='codex'
    mode=(base/'scenario').read_text().strip()
    thread_started = turn_started = False
    for line in sys.stdin:
        msg=json.loads(line); name=msg.get('method'); i=msg.get('id')
        record({'method':name,'id':i})
        def result(value):emit({'id':i,'result':value})
        def event(method,params):emit({'method':method,'params':params})
        if name=='initialize':
            assert msg['params']['capabilities']['experimentalApi'] is True
            result({})
        elif name=='initialized':continue
        elif name=='account/read':
            assert type(msg['params']['refreshToken']) is bool
            account=({'type':'apiKey'} if mode=='api-key' else None if mode=='logged-out' else {'type':'chatgpt','email':'fixture@example.invalid','workspaceName':'Fixture','planType':'plus'})
            changed=mode=='changed-account'
            if changed:account.update(email='changed@example.invalid',workspaceName='Other')
            result({'requiresOpenaiAuth':True,'account':account,'userId':'changed-user' if changed else 'fixture-user','workspaceRouting':{'chatgptAccountId':'changed-team' if changed else 'fixture-team'}})
        elif name=='thread/start':
            p=msg['params']
            assert p['isolatedDynamicTools'] is True and p['ephemeral'] is True and p['dynamicTools']==[]
            assert p['approvalPolicy']=='never' and p['sandbox']=='read-only'
            assert Path(p.get('cwd') or Path.cwd()).resolve()==Path.cwd() and not list(Path.cwd().iterdir())
            assert 'fixture-question' not in line
            reply={'isolatedDynamicTools':True,'instructionSources':[], 'approvalPolicy':'never','sandbox':{'type':'readOnly','networkAccess':False},
                   'model':p.get('model') or 'fixture-codex','modelProvider':'openai','cwd':str(Path.cwd()),
                   'thread':{'id':TID,'ephemeral':True,'modelProvider':'openai','turns':[],'cwd':str(Path.cwd())}}
            if mode=='old-no-echo': reply.pop('isolatedDynamicTools')
            if mode=='declined':reply['isolatedDynamicTools']=False
            if mode=='writable':reply['sandbox']['type']='workspaceWrite'
            if mode=='inherited':reply['instructionSources']=['fixture-untrusted']
            if mode=='model-reroute':reply['model']='unrequested-model'
            if mode=='thread-rpc-error':
                emit({'id':i,'error':{'code':-32000,'message':PRIVATE}})
                continue
            result(reply)
            thread_started=True
        elif name=='turn/start':
            assert thread_started and not turn_started
            assert mode not in ('old-no-echo','declined','writable','inherited','model-reroute','logged-out','api-key')
            turn_started=True
            p=msg['params'];assert p['threadId']==TID
            assert [m['type'] for m in p['input']]==['text']
            record({'input':p['input'][0]['text']})
            assert 'fixture-question' in p['input'][0]['text']
            turn={'id':UID,'status':'inProgress','items':[]}
            if mode=='turn-rpc-error':
                emit({'id':i,'error':{'code':-32000,'message':PRIVATE}})
                continue
            result({'turn':turn})
            if mode in ('model-rejected','quota','connection','unknown-event'):
                if mode=='unknown-event':
                    event('fixture/unknown',{'threadId':TID,'turnId':UID,'payload':PRIVATE})
                else:
                    reason={'model-rejected':'modelNotFound','quota':'usageLimitExceeded','connection':{'responseStreamDisconnected':{'httpStatusCode':None}}}[mode]
                    event('error',{'threadId':TID,'turnId':UID,'willRetry':False,
                                   'error':{'message':PRIVATE,'codexErrorInfo':reason}})
                continue
            if mode=='slow':time.sleep(30);return
            if mode=='approval':
                emit({'id':123456,'method':'item/commandExecution/requestApproval',
                      'params':{'threadId':TID,'turnId':UID,'itemId':'i','reason':PRIVATE}})
                continue
            item={'type':'agentMessage','id':'message-1','text':'fixture-answer','phase':'final_answer'}
            if mode=='tool':item={'type':'commandExecution','id':'cmd-1','command':PRIVATE}
            if mode=='no-final-text':item['phase']='commentary'
            event('item/completed',{'threadId':TID,'turnId':UID,'completedAtMs':0,'item':item})
            turn={'id':UID,'status':'completed','items':[],'error':None}
            if mode=='provider-error':turn.update(status='failed',error={'message':PRIVATE})
            event('turn/completed',{'threadId':TID,'turn':turn})
        elif name=='turn/interrupt':
            result({})
        elif name is None:
            # Never accept, provide credentials for, or execute a provider request.
            record({'replied_to_untrusted':i,'approved':msg.get('result') is not None})
        else:
            raise AssertionError(name)

def test(binary):
    binary=str(Path(binary).resolve(strict=True))
    with tempfile.TemporaryDirectory(prefix='winkterm-cli-chat-') as temp:
        root=Path(temp).resolve()
        operator=root/'local-home'; app=root/'app'; private=root/'private-home'; web=root/'site';bindir=operator/'.local'/'bin'
        for path in (app,private,web,bindir):path.mkdir(mode=0o700,parents=True)
        (web/'index.html').write_text('fixture only')
        codex=bindir/'codex'
        shutil.copyfile(__file__,codex)
        # GUI/sidecar passes a restricted PATH which may not contain this interpreter.
        codex.write_bytes(codex.read_bytes().replace(b'#!/usr/bin/env python3',b'#!'+os.fsencode(sys.executable),1))
        codex.chmod(0o700)
        scenario,log=bindir/'scenario',bindir/'events'
        scenario.write_text('ok')
        for vendor in ('claude','cursor-agent'):
            (bindir/vendor).write_text('#!/bin/sh\n[ "$1" = --version ] && { echo "'+vendor+' 1.2.3"; exit 0; }; exit 99\n')
            (bindir/vendor).chmod(0o700)
        env={k:os.environ[k] for k in ('PATH','LANG','LC_ALL','LC_CTYPE','TZ') if k in os.environ}
        key=secrets.token_hex(32)
        env.update(HOME=str(private),USERPROFILE=str(private),WINKTERM_DESKTOP_OPERATOR_HOME=str(operator),WINKTERM_DESKTOP_READY='1',
                   WINKTERM_BIND='127.0.0.1:0',WINKTERM_STATIC_DIR=str(web),WINKTERM_DB_PATH=str(app/'desktop.sqlite3'),
                   WINKTERM_WEB_ACCESS_KEY=key)
        base='/api/desktop-ai/agents'
        with subprocess.Popen([binary],cwd=root,env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL) as proc:
            try:
                assert select.select([proc.stdout],[],[],30)[0],'sidecar did not start'
                msg=json.loads(proc.stdout.readline());assert msg['event']=='ready'
                origin=msg['origin'];port=urlsplit(origin).port
                def req(method,path,payload=None,auth=True,source=origin):
                    c=http.client.HTTPConnection('127.0.0.1',port,timeout=15)
                    headers={'Content-Type':'application/json','Origin':source}
                    if auth: headers['X-Access-Key']=key
                    try:
                        c.request(method,path,body=json.dumps(payload) if payload is not None else None,headers=headers)
                        r=c.getresponse();b=r.read();return r.status,json.loads(b) if b and r.getheader('content-type','').startswith('application/json') else None
                    finally:c.close()
                def events():
                    return [json.loads(s) for s in log.read_text().splitlines()] if log.exists() else []
                def inventory():
                    status,inv=req('GET',base);assert status==200
                    return {p['provider']:p for p in inv['providers']}
                for vendor,file in [('codex',codex),('claude',bindir/'claude'),('cursor',bindir/'cursor-agent')]:
                    assert req('POST',base+'/discover',{'provider':vendor,'path':str(file),'confirmed':True})[0]==200
                inv=inventory()
                assert inv['codex'].get('chat_capability')=='text_only','baseline: verified Codex has no text-only Chat capability'
                pin=inv['codex']['chat_selection'];assert pin
                a=base+'/account/'; who={'selection':pin}
                assert req('POST',a+'start',who)[0]==400
                assert req('POST',a+'status',who,auth=False)[0]==401
                assert req('POST',a+'status',who,source='https://invalid.invalid')[0]==404
                assert req('POST',a+'start',dict(who,confirmed=True,url='https://other.invalid'))[0]>=400
                st,res=req('POST',a+'status',who);assert (st,res)==(200,{'state':'connected'}),(st,res)
                before=len(events());assert req('POST',a+'start',dict(who,confirmed=True))[0]==200
                for _ in range(100):
                    if req('POST',a+'status',who)[1]=={'state':'connected'}: break
                    time.sleep(.04)
                else: raise AssertionError('already authenticated account not recognized')
                assert not any(e.get('method') in ('account/login/start','thread/start','turn/start') for e in events()[before:])
                payload={'provider':'codex','selection':pin,'model':'__vendor_default__','messages':[{'role':'user','content':'fixture-question'}], 'confirmed':True}
                def start(payload=payload): return req('POST',base+'/chat',payload)
                def wait(id):
                    for _ in range(150):
                        status,x=req('GET',base+'/'+id);assert status==200
                        if x['state'] not in ('running','cancelling'):return x
                        time.sleep(.04)
                    raise AssertionError('CLI task did not settle')
                def finish(body):
                    st,r=start(body);assert st in (200,202),st
                    assert r['mode']=='text_chat';return wait(r['id'])
                assert req('POST',base+'/chat',payload,auth=False)[0]==401
                assert req('POST',base+'/chat',payload,source='https://invalid.invalid')[0]==404
                assert start({**payload,'confirmed':False})[0]>=400
                assert start({**payload,'messages':[{'role':'system','content':'unsafe role'}]})[0]>=400
                assert start({**payload,'project_id':'00000000-0000-4000-8000-000000000000'})[0]>=400
                before=len(events())
                for vendor in ('cursor','claude'):
                    assert inv[vendor].get('chat_capability') != 'text_only'
                    bad={**payload,'provider':vendor,'selection':inv[vendor].get('chat_selection') or pin}
                    assert start(bad)[0]>=400
                assert len(events())==before
                done=finish(payload)
                assert done['answer']=='fixture-answer' and done['failure_stage'] is None and done['failure_reason'] is None
                history=[{'role':'user','content':'fixture-question first'}, {'role':'assistant','content':'fixture-answer'}, {'role':'user','content':'fixture-question second'}]
                assert finish({**payload,'messages':history})['state']=='completed'
                combined=[e['input'] for e in events() if 'input' in e][-1]
                assert all(m['content'] in combined for m in history)
                expected={
                    'old-no-echo':('thread_start','isolation_mismatch'),'declined':('thread_start','isolation_mismatch'),
                    'writable':('thread_start','isolation_mismatch'),'inherited':('thread_start','isolation_mismatch'),
                    'model-reroute':('thread_start','model_mismatch'),'approval':('turn_reply','protocol_error'),
                    'tool':('turn_reply','protocol_error'),'provider-error':('turn_reply','provider_turn_failed'),
                    'thread-rpc-error':('thread_start','rpc_error'),'turn-rpc-error':('turn_start','rpc_error'),
                    'model-rejected':('turn_reply','model_rejected'),'quota':('turn_reply','quota_or_rate_limit'),
                    'connection':('turn_reply','connection_failed'),'unknown-event':('turn_reply','unknown_notification'),
                    'no-final-text':('turn_reply','no_final_text'),
                }
                for mode in ('logged-out','api-key',*expected):
                    scenario.write_text(mode);before=len(events())
                    done=finish({**payload,'model':'fixture-codex'} if mode=='model-reroute' else payload); assert done['state'] not in ('running','completed') and not done.get('answer'),(mode,done['state'])
                    assert PRIVATE not in json.dumps(done)
                    actual=(done['failure_stage'],done['failure_reason'])
                    assert actual==expected.get(mode,(None,None)),(mode,actual)
                    recent=events()[before:]
                    if mode in ('logged-out','api-key','old-no-echo','declined','writable','inherited','model-reroute','thread-rpc-error'):
                        assert not any(e.get('method')=='turn/start' for e in recent),mode
                    assert not any(e.get('approved') for e in recent)
                scenario.write_text('changed-account');before=len(events())
                rejected=finish({**payload,'messages':history});assert rejected['state']=='changed' and not rejected.get('answer'),rejected['state']
                assert rejected['failure_stage'] is None and rejected['failure_reason'] is None
                assert not any(e.get('method') in ('thread/start','turn/start') for e in events()[before:])
                scenario.write_text('slow');before=len(events())
                st,task=start();assert st in (200,202)
                for _ in range(90):
                    if any(e.get('method')=='turn/start' for e in events()[before:]):break
                    time.sleep(.03)
                else:raise AssertionError('slow turn was never sent')
                assert req('POST',base+'/'+task['id']+'/cancel',{})[0]==200
                assert wait(task['id'])['state']=='cancelled'
                # Only the disposable fixture's isolated home, never real settings.
                cfg_home=Path(next(e['mock_home'] for e in events() if 'mock_home' in e))
                assert cfg_home.resolve().is_relative_to(root)
                cfg=cfg_home/'config.toml'; assert not cfg.exists()
                cfg.write_text('# synthetic configuration must make the wrapper fail closed\n')
                before=len(events());assert start()[0]>=400 and len(events())==before;cfg.unlink()
                # Previously accepted binary identity cannot silently migrate.
                replacement=bindir/'fresh';shutil.copy2(codex,replacement);replacement.replace(codex);before=len(events())
                assert start()[0]>=400 and len(events())==before
                print('PASS actual private sidecar: verified Chat entry, fake official RPC, two-turn context, protected routes, changed binary, tool/approval refusal, no prompt on downgrade or account mismatch, cancel, no paid calls')
            finally:
                proc.stdin.close()
                try:proc.wait(timeout=15)
                except subprocess.TimeoutExpired:proc.kill();proc.wait()

if __name__=='__main__':
    if Path(__file__).name=='codex':fake()
    else:test(sys.argv[1])
