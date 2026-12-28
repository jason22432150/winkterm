// Real production static export, first-run login, original xterm UI and scoped tickets.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, rm, mkdir, writeFile } from "node:fs/promises";
import { randomBytes } from "node:crypto";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createServer } from "node:net";
import { createServer as createHttpServer } from "node:http";
import puppeteer from "puppeteer-core";
const binary=resolve(process.argv[2]), web=resolve(process.argv[3]);
const root=await mkdtemp(join(tmpdir(),"winkterm-static-browser-"));
const key=randomBytes(32).toString("hex");
const desktop=process.argv.includes("--desktop");
let port=0;
if(!desktop){
  const reservation=createServer();
  await new Promise((ok,fail)=>{reservation.once("error",fail);reservation.listen(0,"127.0.0.1",ok)});
  port=reservation.address().port;
  await new Promise(ok=>reservation.close(ok));
}
let origin="http://127.0.0.1:"+port;
const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith("WINKTERM_")));
Object.assign(env,{HOME:root,SHELL:"/bin/sh",WINKTERM_STATIC_DIR:web,WINKTERM_BIND:"127.0.0.1:"+port,
  WINKTERM_ALLOWED_ORIGINS:origin,WINKTERM_DB_PATH:join(root,"db.sqlite"),WINKTERM_WEB_ACCESS_KEY:key});
if(desktop)env.WINKTERM_DESKTOP_READY="1";
let mockModelServer, modelRequests=0, mockBase="", cliPath="", projectPath="";
if(desktop){
  const operator=join(root,"operator"), appData=join(root,"app-data");
  cliPath=join(operator,".local","bin","codex");projectPath=join(root,"chosen-project");
  await mkdir(join(operator,".local","bin"),{recursive:true});await mkdir(appData);await mkdir(projectPath);
  env.WINKTERM_DESKTOP_OPERATOR_HOME=operator;env.WINKTERM_DB_PATH=join(appData,"db.sqlite");
  await writeFile(cliPath,`#!/bin/sh
if [ "$1" = "--version" ]; then printf 'codex-cli 0.174.0\\n'; exit 0; fi
if [ "$1 $2 $3" = "app-server --listen stdio://" ]; then
 IFS= read -r a || exit 1; case "$a" in *'"method":"initialize"'*) ;; *) exit 1;; esac
 printf '%s\\n' '{"id":1,"result":{}}'
 IFS= read -r a || exit 1; case "$a" in *'"method":"initialized"'*) ;; *) exit 1;; esac
 IFS= read -r a || exit 1; case "$a" in *'"method":"model/list"'*) ;; *) exit 1;; esac
 printf '%s\\n' '{"id":2,"result":{"data":[{"model":"fixture-codex"}]}}'
 exit 0
fi
exit 1
`,{mode:0o700});
  mockModelServer=createHttpServer((req,res)=>{
    if(req.method!=="GET"||req.url!=="/v1/models"||req.headers.authorization){res.writeHead(400);res.end();return;}
    modelRequests++;res.writeHead(200,{"Content-Type":"application/json"});res.end(JSON.stringify({data:[{id:"native-confirm-fixture"},{id:"second-fixture"}]}));
  });
  await new Promise((ok,fail)=>{mockModelServer.once("error",fail);mockModelServer.listen(0,"127.0.0.1",ok)});
  mockBase="http://127.0.0.1:"+mockModelServer.address().port+"/v1";
}
const child=spawn(binary,[],{cwd:root,env,stdio:desktop?["pipe","pipe","ignore"]:"ignore"});
let browser;
try {
  if(desktop){
    const record=await new Promise((ok,fail)=>{
      let buffer="";
      const timeout=setTimeout(()=>fail(new Error("Desktop readiness timeout")),15000);
      child.stdout.on("data",chunk=>{
        buffer+=chunk.toString("utf8");
        if(buffer.length>4096){clearTimeout(timeout);fail(new Error("Oversized readiness frame"));return;}
        const end=buffer.indexOf("\n");
        if(end>=0){
          clearTimeout(timeout);
          try{ok(JSON.parse(buffer.slice(0,end)));}catch{fail(new Error("Invalid readiness frame"));}
        }
      });
      child.once("exit",()=>{clearTimeout(timeout);fail(new Error("Desktop sidecar exited"));});
    });
    assert.equal(record.event,"ready");
    const bound=new URL(record.origin);
    assert.ok(bound.protocol==="http:"&&bound.hostname==="127.0.0.1"&&Number(bound.port)>0&&bound.origin===record.origin);
    origin=bound.origin;
  }
  let ready=false;
  for(let i=0;i<100;i++){
    try {const r=await fetch(origin+"/health");if(r.ok&&(await r.json()).engine==="rust"){ready=true;break;}}catch{}
    if(child.exitCode!==null)throw new Error("Rust fixture failed to start");
    await new Promise(r=>setTimeout(r,100));
  }
  assert.ok(ready,"Rust readiness");
  browser=await puppeteer.launch({executablePath:process.env.CHROME_PATH||"/usr/bin/chromium",
    headless:true,args:["--no-sandbox","--disable-dev-shm-usage"],defaultViewport:{width:1500,height:900}});
  const page=await browser.newPage();page.setDefaultTimeout(20000);
  // Reproduce the native WKWebView failure: JS confirm calls are silently
  // refused. Real app-rendered dialogs must still work.
  await page.evaluateOnNewDocument(()=>{ window.confirm=()=>false; window.prompt=()=>null;
    localStorage.setItem("winkterm-access-key","obsolete-key-must-not-survive"); });
  const requests=[];
  page.on("request",request=>{const u=new URL(request.url());if(u.protocol==="http:"||u.protocol==="https:")requests.push({origin:u.origin,path:u.pathname,method:request.method()})});
  const sockets=[]; const cdp=await page.createCDPSession();
  await cdp.send("Network.enable");
  cdp.on("Network.webSocketCreated",({url})=>{
    const u=new URL(url);if(u.pathname.startsWith("/ws/terminal/"))sockets.push({host:u.host,ticket:u.searchParams.has("ticket"),key:u.searchParams.has("key")});
  });
  await page.goto(origin,{waitUntil:"domcontentloaded"});
  const login=await page.waitForSelector('input[type="password"]',{visible:true});
  assert.equal(await page.evaluate(()=>localStorage.getItem("winkterm-access-key")),null);
  await login.type(key); await login.press("Enter");
  await page.waitForSelector(".language-selector-overlay",{visible:true});
  const english=await page.waitForFunction(()=>[...document.querySelectorAll(".language-selector-option")].find(b=>b.textContent.includes("English")));
  await english.asElement().click();
  await page.waitForSelector(".terminal-container .xterm",{visible:true});
  const cookies=await page.cookies();
  const sessionCookie=cookies.find(c=>c.name.startsWith("winkterm_session_"));
  assert.ok(sessionCookie?.httpOnly && sessionCookie.sameSite==="Strict","Actual HttpOnly cookie");
  assert.equal(await page.evaluate(()=>document.cookie.includes("winkterm_session_")),false);
  const noStorageSecret=await page.evaluate(secret=>!JSON.stringify(localStorage).includes(secret)&&!JSON.stringify(sessionStorage).includes(secret),key);
  assert.ok(noStorageSecret,"No original access key in browser storage");
  const blocked=await page.evaluate(()=>{
    const script=document.createElement("script");script.textContent="window.__untrustedInlineRan=true";document.body.append(script);
    const btn=document.createElement("button");btn.setAttribute("onclick","window.__untrustedEventRan=true");document.body.append(btn);btn.click();btn.remove();script.remove();
    return !window.__untrustedInlineRan&&!window.__untrustedEventRan;
  });
  assert.ok(blocked,"Content security policy blocks unapproved inline script and handler");
  for(let i=0;!sockets.length&&i<100;i++)await new Promise(r=>setTimeout(r,100));
  assert.ok(sockets.length>0,"Rust terminal connected");
  assert.ok(sockets.every(s=>s.host===new URL(origin).host&&s.ticket&&!s.key),"Only scoped same-origin ticket");
  const term=await page.waitForSelector(".terminal-container .xterm .xterm-helper-textarea");
  await page.click(".terminal-container .xterm");await term.focus();
  await page.keyboard.type("printf '%s\\n' WINKTERM_STATIC_BROWSER_OK");await page.keyboard.press("Enter");
  await page.waitForFunction(()=>[...document.querySelectorAll(".terminal-container .xterm-rows > div")].some(r=>r.textContent.trim()==="WINKTERM_STATIC_BROWSER_OK"));
  // The original clipboard event is intercepted. Cancel must send nothing;
  // explicit confirmation replays via xterm into this same disposable PTY.
  const deliverPaste=async marker=>{
    await term.focus();
    await page.evaluate(marker=>{
      const target=document.querySelector(".terminal-container .xterm .xterm-helper-textarea");
      const data=new DataTransfer();
      data.setData("text/plain","printf '%s\\n' "+marker+"\n");
      target.dispatchEvent(new ClipboardEvent("paste",{clipboardData:data,bubbles:true,cancelable:true}));
    },marker);
    await page.waitForSelector(".wink-confirm-dialog[open]",{visible:true});
  };
  await deliverPaste("WINKTERM_CANCELLED_PASTE");
  assert.equal(await page.$eval(".wink-confirm-dialog .wink-confirm-cancel",e=>e===document.activeElement),true);
  await page.click(".wink-confirm-dialog .wink-confirm-cancel");
  await page.waitForSelector(".wink-confirm-dialog",{hidden:true});
  assert.ok(!(await page.$eval(".terminal-container .xterm",e=>e.textContent.includes("WINKTERM_CANCELLED_PASTE"))),"Cancelled paste never reached PTY");
  await deliverPaste("WINKTERM_APPROVED_PASTE");
  await page.click(".wink-confirm-dialog .wink-confirm-accept");
  await page.waitForFunction(()=>[...document.querySelectorAll(".terminal-container .xterm-rows > div")].some(r=>r.textContent.trim()==="WINKTERM_APPROVED_PASTE"));
  const sessions=await fetch(origin+"/api/sessions",{headers:{"X-Access-Key":key}});
  assert.equal(sessions.status,200);assert.ok((await sessions.json()).sessions?.length>0,"Server session inventory");
  if(desktop){
    // Real packaged Rust sidecar, exported UI and foreground PTY, no CLI launch.
    // The Windows command interpreter itself is covered by Windows CI fixtures.
    const source='[data-cli-chat-source]', mode='select[aria-label="Codex session mode"]';
    await page.waitForSelector(source,{visible:true});await page.select(source,'codex');
    await page.waitForSelector(mode,{visible:true});await page.select(mode,'native');
    const panel='.native-codex[aria-label="Native Codex terminal"]';
    await page.waitForSelector(panel+' code',{visible:true});
    assert.equal(await page.$eval(panel+' code',e=>e.textContent),'codex --sandbox read-only --ask-for-approval on-request');
    await page.waitForFunction(sel=>[...document.querySelectorAll(sel+' button')].some(b=>!b.disabled&&b.textContent==='Show this terminal here'),{},panel);
    const socketCount=sockets.length;
    const clickNativeButton=async label=>{
      const button=await page.waitForFunction((sel,name)=>[...document.querySelectorAll(sel+' button')].find(b=>!b.disabled&&b.textContent===name),{},panel,label);
      await button.asElement().click();
    };
    await clickNativeButton('Show this terminal here');
    await page.waitForSelector(panel+' .native-codex-host .xterm',{visible:true});
    assert.equal(await term.evaluate(el=>!!el.closest('.native-codex-host')),true);
    await term.focus();await page.keyboard.type("printf '%s\\n' WINKTERM_NATIVE_PROJECTION_OK");await page.keyboard.press("Enter");
    await page.waitForFunction(()=>[...document.querySelectorAll('.native-codex-host .xterm-rows > div')].some(r=>r.textContent.trim()==='WINKTERM_NATIVE_PROJECTION_OK'));
    await clickNativeButton('Return terminal to tab');
    assert.equal(await term.evaluate(el=>el.isConnected&&!el.closest('.native-codex-host')),true);
    assert.equal(sockets.length,socketCount);
    assert.ok(!requests.some(r=>/^\/api\/desktop-ai\/agents\/(chat|start|account\/start)$/.test(r.path)));
    await page.select(mode,'isolated');await page.select(source,'api');
    console.log('PASS: native Chat projected the live first PTY with working keyboard, restored the same socket, and sent no login or model request.');
  }
  // Opt-in live Rust inventory uses a single header-authenticated stream,
  // never a permanent URL key or the legacy Python polling endpoint.
  await page.click('.activity-item[title="Settings"]');
  const search=await page.waitForSelector('[type="search"][aria-label="Search settings"]',{visible:true});
  await search.type("scrollback");
  assert.equal(await page.$$eval("[data-settings-section]",nodes=>nodes.map(n=>n.dataset.settingsSection).join(",")),"appearance");
  await page.click('[data-settings-section="appearance"]');
  await page.waitForSelector("#rust-terminal-size",{visible:true});
  await page.waitForSelector('[aria-label="Clear settings search"]',{visible:true});
  await page.click('[aria-label="Clear settings search"]');
  await page.waitForFunction(()=>document.querySelector('[type="search"][aria-label="Search settings"]').value==="");
  assert.equal(await search.evaluate(e=>document.activeElement===e),true,"Clearing search restores keyboard focus");
  await page.waitForSelector('[data-settings-section="sessions"]',{visible:true});
  assert.equal(await page.$('[aria-label="Clear settings search"]'),null,"Clear action hidden when empty");
  await page.click('[data-settings-section="sessions"]');
  const inventory='[data-rust-session-inventory]';
  await page.waitForSelector(inventory,{visible:true});
  const eventResponse=page.waitForResponse(r=>r.url()===origin+"/api/session-events");
  await page.click(inventory+" [data-session-auto-refresh]");
  const live=await eventResponse;
  assert.equal(live.status(),200);
  assert.equal(new URL(live.url()).search,"");
  assert.ok(live.request().headers()["x-access-key"]);
  assert.ok(live.headers()["content-type"].startsWith("text/event-stream"));
  await page.waitForSelector(inventory+'[data-status="ready"]');
  const visible=await page.$$eval(inventory+" [data-session-id]",rows=>rows.map(r=>r.getAttribute("data-session-id")));
  assert.ok(visible.length>0,"Live Rust inventory rendered");
  await page.click(inventory+" [data-session-auto-refresh]");
  assert.equal(await page.$eval(inventory+" [data-session-auto-refresh]",el=>el.checked),false);
  if(desktop){
    const models="[data-desktop-models]";
    await page.click('[data-settings-section="models"]');
    await page.waitForSelector("[data-model-add]",{visible:true});
    assert.equal(await page.$(models+" form"),null);
    await page.click("[data-model-add]");
    await page.waitForSelector(models+" form",{visible:true});
    const fields=await page.$$(models+" form input[required]");
    assert.equal(fields.length,2);
    await fields[0].focus();await page.keyboard.down("Control");await page.keyboard.press("A");await page.keyboard.up("Control");await page.keyboard.press("Backspace");await fields[0].type(mockBase);
    assert.equal(await fields[0].evaluate(e=>e.value),mockBase,"Exact fixture endpoint");
    const discovers=()=>requests.filter(r=>r.path==="/api/desktop-ai/models/discover-draft"&&r.method==="POST").length;
    await page.click("[data-draft-model-discovery]");await page.waitForSelector(".wink-confirm-dialog[open]",{visible:true});
    assert.equal(discovers(),0);assert.equal(modelRequests,0);
    await page.click(".wink-confirm-dialog .wink-confirm-cancel");await page.waitForSelector(".wink-confirm-dialog",{hidden:true});
    assert.equal(discovers(),0);assert.equal(modelRequests,0);
    await page.click("[data-draft-model-discovery]");await page.waitForSelector(".wink-confirm-dialog[open]",{visible:true});
    const discoveryResponse=page.waitForResponse(r=>r.url()===origin+"/api/desktop-ai/models/discover-draft");
    await page.click(".wink-confirm-dialog .wink-confirm-accept");
    const discovered=await discoveryResponse;assert.equal(discovered.status(),200,"Draft discovery: "+JSON.stringify(await discovered.json()));
    await page.waitForFunction(()=>[...document.querySelectorAll("[data-model-id-select] option")].some(o=>o.textContent==="native-confirm-fixture"));
    assert.equal(discovers(),1);assert.equal(modelRequests,1);
    await page.select("[data-model-id-select]","model-0");
    assert.equal(await page.$eval("[data-model-id-select]",e=>e.selectedOptions[0].textContent),"native-confirm-fixture");
    const saves=()=>requests.filter(r=>r.path==="/api/desktop-ai/models"&&r.method==="POST").length;
    await page.click(models+" form button[type=submit]");
    await page.waitForSelector(".wink-confirm-dialog[open]",{visible:true});
    assert.ok((await page.$eval(".wink-confirm-dialog",e=>e.textContent)).includes("native-confirm-fixture"));
    assert.equal(saves(),0);
    await page.click(".wink-confirm-dialog .wink-confirm-cancel");
    await page.waitForSelector(".wink-confirm-dialog",{hidden:true});
    assert.equal(saves(),0);
    await page.click(models+" form button[type=submit]");
    await page.waitForSelector(".wink-confirm-dialog[open]",{visible:true});
    await page.click(".wink-confirm-dialog .wink-confirm-accept");
    await page.waitForFunction(sel=>document.querySelector(sel)?.textContent?.includes("native-confirm-fixture"),{},models+" .rust-ai-row strong");
    assert.equal(saves(),1);
    console.log("Real desktop model save: native JS confirmation unavailable, visible cancel/accept guarded actual registry write");
    console.log("Actual draft endpoint discovery: cancel sent no request, explicit accept returned two model IDs, selected without typing and saved");
    // Linux has no macOS OS dialog. Exercise real React path-pick cancel /
    // completion with a strictly test-only synthetic native return, while
    // the subsequent project registration and CLI catalogue use real APIs.
    await page.evaluate(({cliPath,projectPath})=>{
      const original=window.fetch.bind(window);let pickExec=0,pickProj=0;
      window.fetch=async (input,init)=>{
        const url=new URL(typeof input==="string"?input:input instanceof URL?input.href:input.url,location.origin);
        if(url.origin===location.origin&&url.pathname==="/api/desktop-ai/agents"&&(!init?.method||init.method==="GET")){
          const response=await original(input,init);const value=await response.json();return new Response(JSON.stringify({...value,native_picker:true}),{status:response.status,headers:{"Content-Type":"application/json"}});
        }
        if(url.origin===location.origin&&url.pathname==="/api/desktop-ai/agents/pick-path"&&init?.method==="POST"){
          const body=JSON.parse(init.body);if(!body.confirmed)throw Error("Picker without explicit action");
          const path=body.kind==="executable"?(++pickExec===1?null:cliPath):(++pickProj===1?null:projectPath);
          return new Response(JSON.stringify({path}),{status:200,headers:{"Content-Type":"application/json"}});
        }
        return original(input,init);
      };
    },{cliPath,projectPath});
    await page.click('[data-settings-section="local"]');
    await page.waitForFunction(path=>[...document.querySelectorAll("[data-cli-path-select] option")].some(o=>o.value===path),{},cliPath);
    await page.select("[data-cli-path-select]",cliPath);
    assert.equal(await page.$eval("[data-cli-path-input]",el=>el.value),cliPath);
    await page.click("[data-browse-executable]");
    await page.waitForFunction(()=>!document.querySelector("[data-browse-executable]").disabled);
    assert.equal(await page.$eval("[data-cli-path-input]",el=>el.value),cliPath,"Cancel preserves executable path");
    await page.click("[data-browse-executable]");
    await page.waitForFunction(()=>!document.querySelector("[data-browse-executable]").disabled);
    const verify=await page.waitForFunction(()=>[...document.querySelectorAll("button")].find(b=>b.textContent==="Verify installed CLI"));await verify.asElement().click();
    await page.waitForSelector(".wink-confirm-dialog[open]",{visible:true});
    const verifies=()=>requests.filter(r=>r.path==="/api/desktop-ai/agents/discover"&&r.method==="POST").length;
    assert.equal(verifies(),0);
    await page.click(".wink-confirm-dialog .wink-confirm-accept");
    await page.waitForFunction(()=>!document.querySelector("[data-load-cli-models]").disabled);
    assert.equal(verifies(),1);
    await page.click("[data-browse-project]");await page.waitForFunction(()=>!document.querySelector("[data-browse-project]").disabled);
    assert.equal(await page.$eval("[data-project-path-input]",el=>el.value),"");
    await page.click("[data-browse-project]");
    await page.waitForFunction(path=>document.querySelector("[data-project-path-input]").value===path,{},projectPath);
    const projectWrites=()=>requests.filter(r=>r.path==="/api/desktop-ai/agents/project"&&r.method==="POST").length;
    assert.equal(projectWrites(),0,"Native selection must not register a project");
    const approve=await page.waitForFunction(()=>[...document.querySelectorAll("button")].find(b=>b.textContent==="Approve selected folder"));await approve.asElement().click();
    await page.waitForSelector(".wink-confirm-dialog[open]",{visible:true});assert.equal(projectWrites(),0);
    await page.click(".wink-confirm-dialog .wink-confirm-accept");
    await page.waitForFunction(path=>[...document.querySelectorAll("[data-project-select] option")].some(o=>o.textContent===path),{},projectPath);
    assert.equal(projectWrites(),1);
    await page.select("[data-local-model-select]","default");
    assert.equal(await page.$eval("[data-local-model-select]",el=>el.value),"default");
    await page.click("[data-load-cli-models]");await page.waitForSelector(".wink-confirm-dialog[open]",{visible:true});
    await page.click(".wink-confirm-dialog .wink-confirm-accept");
    await page.waitForFunction(()=>[...document.querySelectorAll("[data-local-model-select] option")].some(o=>o.textContent.startsWith("fixture-codex")));
    await page.select("[data-local-model-select]","model-0");
    assert.ok((await page.$eval("[data-local-model-select]",el=>el.selectedOptions[0].textContent)).startsWith("fixture-codex"));
    console.log("Actual CLI path selection, verification, approved project, vendor model catalogue; simulated native chooser cancel/selection passed");
  }
  assert.ok(requests.every(r=>r.origin===origin),"No external HTTP requests");
  assert.ok(!requests.some(r=>/^\/api\/(settings(?:\/|$)|app\/update\/|ssh\/connections(?:\/|$)|sessions\/stream$|codex\/|agent(?:\/|$))/.test(r.path)),"No Python-only fallback");
  // Reload must restore only the server cookie, discard old browser storage
  // and preserve the authenticated xterm without silently reusing the key.
  await page.reload({waitUntil:"domcontentloaded"});
  await page.waitForSelector(".terminal-container .xterm",{visible:true});
  assert.equal(await page.evaluate(()=>localStorage.getItem("winkterm-access-key")),null);
  const signOut=await page.waitForFunction(()=>[...document.querySelectorAll("button")].find(b=>b.textContent.trim()==="Sign out"));
  await signOut.asElement().click();
  await page.waitForSelector('input[type="password"]',{visible:true});
  assert.ok(!(await page.cookies()).some(c=>c.name===sessionCookie.name));
  const replay=await fetch(origin+"/api/auth/status",{headers:{Cookie:sessionCookie.name+"="+sessionCookie.value}});
  assert.equal((await replay.json()).authenticated,false);
  console.log("Real browser: Rust sign-in, CSP, HttpOnly session, storage cleanup, xterm PTY, scoped WebSocket, live inventory, reload and logout passed");
} finally {
  if(browser)await browser.close();
  if(mockModelServer)await new Promise(ok=>mockModelServer.close(ok));
  if(desktop)child.stdin.end();else child.kill("SIGTERM");
  await new Promise((ok,fail)=>{
    if(child.exitCode!==null||child.signalCode!==null)return ok();
    const deadline=setTimeout(()=>{child.kill("SIGKILL");desktop?fail(new Error("Desktop cleanup timed out")):ok()},desktop?9000:3000);
    child.once("exit",()=>{clearTimeout(deadline);ok()});
  });
  if(desktop)assert.equal(child.exitCode,0,"Desktop child failed graceful shutdown");
  await rm(root,{recursive:true,force:true});
}
