"""Production static UI through real Chromium, with synthetic desktop HTTP boundary.
Run: python tests/browser/cli_chat.py out. No agent account or external requests.
"""
import json, os, sys, threading, time, uuid
from pathlib import Path
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from playwright.sync_api import sync_playwright, expect

def run(web):
    rows = [dict(provider=p, available=True, chat_selection=str(uuid.uuid4()),
                 chat_capability=v, vendor_aliases=[], recent_models=[], names=[p], path="/fixture/"+p, run_supported=False, mode="read_only") for p,v in
            [('codex','text_only'),('cursor','no_tool_boundary'),('claude','official_cli_only')]]
    tasks, started, stopped, fetched = {}, [], [], []
    account = {'state':'not_connected', 'starts':0, 'cancels':0, 'checks':0}
    catalog = dict(source='vendor_catalog', models=['fixture-model','fixture-alt'], default_model='fixture-model')
    class Server(SimpleHTTPRequestHandler):
        def __init__(self,*a,**kw):super().__init__(*a,directory=str(web),**kw)
        def log_message(self,*a):pass
        def reply(self,data,code=200):
            b=json.dumps(data).encode();self.send_response(code);self.send_header("Content-Type","application/json")
            self.send_header("Content-Length",str(len(b)));self.end_headers();self.wfile.write(b)
        def api(self):
            p=self.path
            if p=="/health":return self.reply(dict(engine="rust",status="ok"))
            if p=="/api/auth/status":return self.reply(dict(authenticated=True,configured=True,local=True,role="admin",session_id="winkterm-session-id-"+"0"*32))
            if p=="/api/auth/ws-ticket":return self.reply(dict(ticket=str(uuid.uuid4()),expires_in_seconds=30))
            if p=="/api/chat/conversations":return self.reply(dict(conversations=[]))
            if p=="/api/desktop-ai/models":return self.reply(dict(revision=0,profiles=[]))
            if p=="/api/ai/models":return self.reply(dict(enabled=True,models=[],routes=[dict(mode="chat",implemented=True,configured=None,effective=None,status="unconfigured")]))
            if p.startswith('/api/desktop-ai/agents'):
                if self.headers.get('X-Access-Key')!='winkterm-session-id-'+'0'*32:return self.reply({},401)
                v=json.loads(self.rfile.read(int(self.headers.get('Content-Length',0))) or b'{}')
                if p.endswith('/agents'):return self.reply(dict(providers=rows,projects=[],tasks=[]))
                if '/account/' in p:
                    if v['selection']!=rows[0]['chat_selection']:return self.reply({'state':'changed'})
                    if p.endswith('/start'):
                        assert v['confirmed'] is True
                        account['starts']+=1
                        account['state']='waiting'
                    elif p.endswith('/cancel'):
                        assert v['confirmed'] is True
                        account['cancels']+=1
                        account['state']='cancelled'
                    elif p.endswith('/status'):
                        account['checks']+=1
                    else: return self.reply({},404)
                    return self.reply({'state':account['state']})
                if p.endswith('/model-catalog'):
                    assert v['provider']=='codex' and v['confirmed'] is True and v['selection']==rows[0]['chat_selection']
                    fetched.append(v)
                    if len(fetched)==2:time.sleep(1) # Exercise loading guard on refresh.
                    if len(fetched)==3:return self.reply({'detail':'fixture-private-catalog-conflict'},409)
                    return self.reply(catalog)
                if p.endswith('/chat'):
                    assert v['selection']==rows[0]['chat_selection'] and v['provider']=='codex' and v['confirmed']
                    started.append(v);i=str(uuid.uuid4());reply=v['messages'][-1]['content']
                    if reply=='logout':account['state']='not_connected'
                    tasks[i]=dict(id=i,state='running' if reply.startswith('slow') else 'login_required' if reply=='logout' else 'completed',answer='<b>plain reply</b>',mode='text_chat')
                    failures={
                        'isolation mismatch':('thread_start','isolation_mismatch'),
                        'model rejected':('turn_start','model_rejected'),
                        'unknown failure':('fixture-private-stage','fixture-private-reason'),
                    }
                    if reply in failures:
                        stage,reason=failures[reply]
                        tasks[i].update(state='failed',answer='fixture-private-answer',failure_stage=stage,failure_reason=reason)
                    if reply=='cleanup failure':tasks[i].update(state='cleanup_failed',answer='fixture-private-answer')
                    if reply=='slow launch':time.sleep(.65)
                    return self.reply(dict(id=i,state='running',mode='text_chat'))
                parts=p.split('/');i=parts[-2] if p.endswith('/cancel') else parts[-1]
                if i in tasks:
                    if p.endswith('/cancel'):stopped.append(i);tasks[i]['state']='cancelled'
                    return self.reply(tasks[i])
            return self.reply({},404)
        def do_GET(self):
            if self.path.startswith(('/api','/health','/ws')):return self.api()
            return super().do_GET()
        def do_POST(self):return self.api()
    srv=ThreadingHTTPServer(('127.0.0.1',0),Server)
    threading.Thread(target=srv.serve_forever,daemon=True).start();origin='http://127.0.0.1:'+str(srv.server_port)
    try:
        with sync_playwright() as pw:
            browser=pw.chromium.launch(executable_path=os.environ.get('CHROME_PATH','/usr/bin/chromium'),args=['--no-sandbox','--disable-dev-shm-usage'])
            page=browser.new_page(viewport={'width':int(os.getenv('VIEWPORT_WIDTH','1300')),'height':int(os.getenv('VIEWPORT_HEIGHT','850'))})
            page.route('**/*',lambda r:r.continue_() if r.request.url.startswith((origin+'/','data:','blob:')) else r.abort())
            page.add_init_script("localStorage.setItem('winkterm-language','en');localStorage.setItem('winkterm-theme','dark');")
            sockets=[]; keys=[]; initial_ticket=[]
            def hold_first_terminal_ticket(route):
                payload=route.request.post_data_json
                if payload.get("terminal_type")=="local" and not initial_ticket:
                    initial_ticket.append(route)
                else:
                    route.continue_()
            page.route("**/api/auth/ws-ticket",hold_first_terminal_ticket)
            def terminal_socket(ws):
                sockets.append(ws);ws.on_message(lambda data:keys.append(data))
            page.route_web_socket("**/ws/terminal/**",terminal_socket)
            page.goto(origin); sources=page.locator('[data-cli-chat-source]:visible');expect(sources).to_be_visible()
            # Regression: if the first terminal connects while Settings hides its
            # geometry, reopening Terminal must refresh eligibility without a new socket.
            expect(page.locator('[data-terminal-id="tab-1"] .xterm')).to_be_visible()
            deadline=time.monotonic()+3
            while not initial_ticket and time.monotonic()<deadline:
                page.wait_for_timeout(25)
            assert initial_ticket
            page.locator('.activity-item[title="Settings"]').click()
            expect(page.locator('.terminal-layer')).to_be_hidden()
            initial_ticket[0].continue_()
            deadline=time.monotonic()+3
            while not keys and time.monotonic()<deadline:
                page.wait_for_timeout(25)
            assert keys and len(sockets)==1
            sources.select_option('codex')
            held_mode=page.get_by_label('Codex session mode')
            held_mode.select_option('native')
            held_mount=page.get_by_role('region',name='Native Codex terminal').get_by_role('button',name='Show this terminal here')
            expect(held_mount).to_be_disabled()
            page.locator('.activity-item[title="Terminal"]').click()
            expect(held_mount).to_be_enabled(timeout=3000)
            assert len(sockets)==1
            held_mode.select_option('isolated')
            # Actual xterm/React entry point and socket with synthetic PTY data; never start a CLI.
            sources.select_option('codex')
            mode=page.get_by_label('Codex session mode')
            expect(mode).to_have_value('isolated')
            mode.select_option('native')
            native=page.get_by_role('region',name='Native Codex terminal')
            # A verified executable can be used even when it is not on the user's PATH.
            expect(native.locator('code')).to_have_text("'/fixture/codex' --sandbox read-only --ask-for-approval on-request")
            page.context.grant_permissions(['clipboard-read','clipboard-write'],origin=origin)
            native.get_by_role('button',name='Copy launch command').click()
            assert page.evaluate('navigator.clipboard.readText()')==native.locator('code').inner_text()
            mount=native.get_by_role('button',name='Show this terminal here')
            expect(mount).to_be_enabled(timeout=15000)
            term=page.locator('.terminal-container .xterm:visible').first
            term.evaluate("el=>{window.fixtureTerm=el;window.fixtureHome=el.parentElement}")
            ns=len(sockets);assert ns>0
            mount.click()
            assert page.evaluate("document.querySelector('.native-codex-host > .xterm')===window.fixtureTerm")
            field=native.locator('.xterm-helper-textarea')
            field.press('x');field.press('Control+c')
            page.wait_for_timeout(100)
            assert 'x' in keys and '\x03' in keys and len(sockets)==ns
            assert not any('codex' in v for v in keys if isinstance(v,str))
            native.get_by_role('button',name='Return terminal to tab').click()
            assert page.evaluate("window.fixtureTerm.parentElement===window.fixtureHome")
            assert not started and not fetched and account['starts']==0
            # Cold Windows inventory has metadata candidates but no isolated binary selection.
            original=dict(rows[0]); home=r"C:\Users\fixture"; project=home+r"\WinkTerm-chat"
            exe=home+r"\AppData\Local\Programs\OpenAI\Codex\bin\codex.exe"
            rows[0].update(available=False,path=None,native_windows=True,native_codex_home=home+r"\.codex",
                           native_project=project,candidates=[exe])
            page.evaluate("window.dispatchEvent(new Event('winkterm:cli-verified'))")
            expect(mode).to_have_value("isolated")
            mode.select_option("native")
            workspace=native.get_by_label("Existing local project folder")
            expect(workspace).to_have_value(project)
            preview='set "CODEX_HOME='+home+r'\.codex" && "'+exe+'" --sandbox read-only --ask-for-approval on-request -C '
            expect(native.locator('code')).to_have_text(preview+'"'+project+'"')
            workspace.fill(r'D:\work area\test')
            expect(native.locator('code')).to_have_text(preview+r'"D:\work area\test"')
            workspace.fill(r'D:\bad%PATH%')
            expect(native.get_by_role('button',name='Copy launch command')).to_have_count(0)
            assert not started and not fetched and not any('codex' in v for v in keys if isinstance(v,str))
            rows[0].clear();rows[0].update(original)
            page.evaluate("window.dispatchEvent(new Event('winkterm:cli-verified'))")
            mode.select_option('isolated');sources.select_option('api')
            # Follow the Chat deep link through the real app; selecting and searching must not send model requests.
            page.get_by_role('button',name='Choose Chat model…').click()
            expect(page.locator('#rust-route-chat')).to_be_focused()
            search=page.get_by_role('searchbox',name='Search settings')
            search.fill('CoDeX')
            expect(page.locator('[data-settings-section]')).to_have_count(1)
            page.locator('[data-settings-section="local"]').click()
            expect(page.locator('[data-cli-path-input]')).to_be_visible()  # no native picker in this fixture
            search.fill('absent-fixture')
            expect(page.get_by_text('No matching settings.')).to_be_visible()
            clear_search=page.get_by_role('button',name='Clear settings search')
            expect(clear_search).to_be_visible()
            clear_search.click()
            expect(search).to_have_value('')
            expect(search).to_be_focused()
            expect(clear_search).to_have_count(0)
            expect(page.locator('[data-settings-section]')).to_have_count(8)
            page.locator('[data-settings-section="models"]').click()
            expect(page.locator('[data-desktop-models] form')).to_have_count(0)
            page.locator('[data-model-add]').click()
            expect(page.get_by_role('heading',name='Add model')).to_be_focused()
            expect(page.locator('[data-desktop-models] button[type=submit]')).to_be_disabled()
            page.locator('[data-model-custom-id]').fill("fixture-model")
            expect(page.locator('[data-desktop-models] button[type=submit]')).to_be_enabled()
            page.locator('[data-desktop-models] form').get_by_role('button',name='Cancel').click()
            expect(page.locator('[data-desktop-models] form')).to_have_count(0)
            # Keep settings mounted and usable across the layout breakpoint.
            initial_size=page.viewport_size
            page.locator('[data-settings-section="general"]').click()
            page.locator('#rust-pref-theme').select_option('light')
            page.locator('[data-settings-section="models"]').click()
            page.locator('[data-model-add]').click()
            page.locator('[data-model-custom-id]').fill('draft-to-preserve')
            page.set_viewport_size({'width':390,'height':844})
            compact=page.locator('.side-panel-overlay .rust-settings-pane')
            expect(compact.locator('[data-model-custom-id]')).to_have_value('draft-to-preserve')
            for category in ['local','cloud','routes','keys','general']:
                page.locator(f'[data-settings-section="{category}"]').click()
                expect(page.locator(f'[data-settings-section="{category}"]')).to_have_attribute('aria-current','page')
                assert compact.evaluate('e=>e.scrollWidth <= e.clientWidth+1')
            page.locator('#rust-pref-theme').select_option('dark')
            page.set_viewport_size(initial_size)
            expect(page.locator('.settings-desktop-host .rust-settings-pane')).to_be_visible()
            assert not started and not fetched and account['starts']==0
            assert not started and not fetched
            sources.select_option('cursor');expect(page.get_by_text('This CLI cannot guarantee',exact=False)).to_be_visible()
            # Windows Cursor launcher metadata is not an isolated auth or agent task.
            cursor_path=r"C:\Users\fixture\AppData\Local\cursor-agent\agent.cmd"
            profile=r"C:\Users\fixture";local=profile+r"\AppData\Local";roaming=profile+r"\AppData\Roaming"
            rows[1].update(available=False,native_terminal_available=True,candidates=[cursor_path],chat_capability='unsupported_platform',
                           native_cursor_profile=dict(home=profile,local_app_data=local,app_data=roaming))
            page.evaluate("window.dispatchEvent(new Event('winkterm:cli-verified'))")
            cursor=page.get_by_role('region',name='Native Cursor terminal')
            expect(cursor).to_be_visible()
            expect(cursor.locator('code')).to_have_text('"%ComSpec%" /d /v:off /s /c "set "HOME='+profile+'" && set "USERPROFILE='+profile+'" && set "APPDATA='+roaming+'" && set "LOCALAPPDATA='+local+'" && "'+cursor_path+'""')
            cursor.get_by_role('button',name='Copy launch command').click()
            assert page.evaluate('navigator.clipboard.readText()')==cursor.locator('code').inner_text()
            assert not started and not fetched and account['starts']==0
            assert not any('agent.cmd' in v for v in keys if isinstance(v,str))
            sources.select_option('claude');expect(page.get_by_text('Use the official interactive',exact=False)).to_be_visible()
            sources.select_option('codex');field=page.get_by_role('textbox',name='CLI message')
            chat=page.locator('.cli-chat [data-codex-account]')
            expect(chat.get_by_text('Not connected',exact=True)).to_be_visible()
            assert account['starts']==0 and not started and not fetched
            # A verified CLI is not equivalent to a connected account.
            expect(field).to_be_disabled()
            chat.get_by_role('button',name='Sign in with ChatGPT',exact=True).click()
            expect(chat.get_by_text('Waiting for browser authorization',exact=True)).to_be_visible()
            assert account['starts']==1 and not started and not fetched
            chat.get_by_role('button',name='Cancel sign-in',exact=True).click()
            expect(chat.get_by_text('Sign-in cancelled',exact=True)).to_be_visible()
            assert account['cancels']==1 and not started
            page.get_by_role('button',name='Account setup',exact=True).click()
            local=page.locator('[data-desktop-ai-workspace] [data-codex-account]')
            expect(local).to_be_visible()
            # POSIX advanced command must be absent on a Windows-like unsupported project adapter.
            assert not page.get_by_text("Show isolated manual login",exact=True).count()
            expect(local.get_by_text('Sign-in cancelled',exact=True)).to_be_visible()
            local.get_by_role('button',name='Sign in with ChatGPT',exact=True).click()
            expect(local.get_by_text('Waiting for browser authorization',exact=True)).to_be_visible()
            account['state']='connected'
            expect(chat.get_by_text('Connected to Codex',exact=True)).to_be_visible(timeout=10000)
            expect(field).to_be_enabled()
            model=page.get_by_label('CLI model')
            default=model.locator('option[value="__vendor_default__"]')
            expect(default).to_have_text('CLI default (unknown until model list is loaded)')
            expect(model).to_have_value('__vendor_default__')
            assert not started and not fetched
            page.get_by_text('Get models',exact=True).click()
            expect(default).to_have_text('CLI default (fixture-model)')
            expect(page.get_by_text('The CLI default may not be available to your account.',exact=False)).to_be_visible()
            expect(model).to_have_value('__vendor_default__')
            model.select_option('fixture-alt')
            assert len(fetched)==1 and not started
            field.fill('first');page.get_by_role('button',name='Send',exact=True).click()
            expect(page.locator('.cli-chat-bubble p').last).to_have_text('<b>plain reply</b>')
            assert not page.locator('.cli-chat-bubble p b').count()
            assert started[-1]['model']=='fixture-alt'
            # A refresh must not silently replace a user-selected model, clear
            # existing chat, or send a model request, even when the vendor's
            # new catalog no longer lists the explicitly selected model.
            catalog.update(models=['fixture-model','fixture-new'], default_model='fixture-new')
            page.get_by_text('Get models',exact=True).click()
            expect(model).to_be_disabled()
            expect(field).to_be_disabled()
            expect(page.get_by_role('button',name='Send',exact=True)).to_be_disabled()
            expect(default).to_have_text('CLI default (fixture-new)')
            expect(model).to_be_enabled()
            expect(model).to_have_value('fixture-alt')
            expect(page.locator('.cli-chat-bubble')).to_have_count(2)
            assert len(fetched)==2 and len(started)==1
            field.fill('second');field.press('Enter');expect(page.locator('.cli-chat-bubble')).to_have_count(4)
            assert started[-1]['model']=='fixture-alt'
            assert [m['role'] for m in started[-1]['messages']]==['user','assistant','user']
            # The HTTP fixture returns safe enumerated failure codes. They
            # must be rendered as local UI messages, never raw provider text.
            for prompt,message in [
                ('isolation mismatch','Preparing an isolated conversation: the CLI did not confirm the required isolation. No message was sent.'),
                ('model rejected','Starting the request: the selected model was rejected. Choose another model manually. Nothing was retried.'),
            ]:
                previous=len(started)
                field.fill(prompt);field.press('Enter')
                expect(page.get_by_role('status').filter(has_text=message)).to_be_visible()
                expect(field).to_have_value(prompt)
                expect(model).to_have_value('fixture-alt')
                expect(page.locator('.cli-chat-bubble')).to_have_count(4)
                page.wait_for_timeout(650)
                assert len(started)==previous+1 and started[-1]['model']=='fixture-alt'
                assert not page.get_by_text('fixture-private-answer',exact=False).count()
            previous=len(started)
            field.fill('unknown failure');field.press('Enter')
            expect(field).to_have_value('unknown failure')
            expect(page.locator('.cli-chat .ai-messages [role="status"]')).to_have_text('CLI did not return a text reply. Check account, model and CLI version. Nothing was retried.')
            assert not page.get_by_text('fixture-private',exact=False).count()
            page.wait_for_timeout(650)
            assert len(started)==previous+1 and len(fetched)==2
            # A new model requires a human choice and a fresh manual send.
            model.select_option('fixture-new')
            expect(field).to_have_value('unknown failure')
            expect(page.locator('.cli-chat-bubble')).to_have_count(0)
            assert len(started)==previous+1 and len(fetched)==2
            field.fill('manual retry');field.press('Enter')
            expect(page.locator('.cli-chat-bubble p').last).to_have_text('<b>plain reply</b>')
            assert len(started)==previous+2 and started[-1]['model']=='fixture-new'
            # A stale catalog identity must discard vendor metadata and
            # refresh account status, but cannot replace the explicit choice.
            checks=account['checks'];previous=len(started)
            page.get_by_text('Get models',exact=True).click()
            expect(page.locator('.cli-chat .ai-messages [role="status"]')).to_have_text('Could not read the model list. Your selection has not changed.')
            expect(default).to_have_text('CLI default (unknown until model list is loaded)')
            expect(model).to_have_value('fixture-new')
            expect(model.locator('option[value="fixture-model"]')).to_have_count(0)
            expect(page.locator('.cli-chat-bubble')).to_have_count(2)
            deadline=time.monotonic()+3
            while account['checks']==checks and time.monotonic()<deadline:
                page.wait_for_timeout(25)
            assert account['checks']>checks and len(fetched)==3 and len(started)==previous
            assert not page.get_by_text('fixture-private-catalog-conflict',exact=False).count()
            # A synthetic Chat cleanup failure reports fixed restart
            # guidance. No automatic retry can follow.
            expect(field).to_be_enabled()
            field.fill('cleanup failure');field.press('Enter')
            expect(page.locator('.cli-chat .ai-messages [role="status"]')).to_have_text('The CLI process cleanup was not confirmed. Restart WinkTerm before using this CLI again. Nothing was retried.')
            expect(field).to_have_value('cleanup failure')
            page.wait_for_timeout(650)
            assert len(started)==previous+1 and len(fetched)==3
            # Changing executable identity also drops a previously completed conversation, without a provider request.
            rows[0]['chat_selection']=str(uuid.uuid4())
            page.evaluate("window.dispatchEvent(new Event('winkterm:cli-verified'))")
            expect(page.get_by_label('CLI model')).to_have_value('__vendor_default__')
            expect(page.locator('.cli-chat-bubble')).to_have_count(0)
            field.fill('logout');field.press('Enter');expect(page.get_by_role('status').filter(has_text='Sign in to this CLI')).to_be_visible()
            # Expiry on focus is detected and clears access; reauthorization is explicit.
            account['state']='expired';page.evaluate("window.dispatchEvent(new Event('focus'))")
            expect(chat.get_by_text('Sign-in expired',exact=True)).to_be_visible()
            expect(field).to_be_disabled()
            account['state']='connected';page.evaluate("window.dispatchEvent(new Event('focus'))")
            expect(field).to_be_enabled()
            field.fill('slow pending');field.press('Enter');expect(page.get_by_role('button',name='Stop',exact=True)).to_be_visible()
            page.get_by_role('button',name='Stop',exact=True).click();expect(page.get_by_role('status').filter(has_text='Stopped.')).to_be_visible()
            assert len(stopped)==1
            field.fill('slow launch');field.press('Enter');expect(page.get_by_role('button',name='Stop',exact=True)).to_be_visible()
            page.locator('.ai-header-close:visible').click();page.wait_for_timeout(1300)
            assert len(stopped)==2 and len(set(stopped))==2
            assert len(started)==10 and all('terminal' not in str(x).lower() for x in started)
            browser.close();print('PASS: native Codex mode: copy-only launch, same xterm, same socket, type, Ctrl+C, restore; isolated Chat; API disconnected; three CLI states; explicit catalog/default and retained historical selection; bounded failure-stage messages and manual retry; catalog identity conflict; cleanup restart guidance; 2-turn plain-text replies; executable identity isolation; login error; stop; close during delayed launch; zero external provider calls.')
    finally:srv.shutdown();srv.server_close()
if __name__=='__main__':run(Path(sys.argv[1]).resolve())
