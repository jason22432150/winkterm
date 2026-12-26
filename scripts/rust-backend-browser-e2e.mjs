// Real static frontend/Chromium. Rust first-run uses the live Rust backend;
// Python/unknown/redirect cases use controlled loopback HTTP contracts,
// not a claim of running the full Python backend.
import assert from "node:assert/strict";
import http from "node:http";
import puppeteer from "puppeteer-core";

const web = "http://127.0.0.1:3000/";
const origin = new URL(web).origin;
const rust = "http://127.0.0.1:8001";
assert.ok(process.env.CHROME_PATH && process.env.E2E_ADMIN_TOKEN);
const legacy = /^\/api\/(settings(?:\/|$)|app\/update\/|ssh\/connections(?:\/|$)|sessions\/stream$|codex\/|models\/|agent(?:\/|$))/;
let stage = "initialization";
function step(name) { stage = name; console.log("Backend E2E: " + name); }
const servers = [];
async function contract(initialMode) {
  const state = {mode:initialMode, requests:[]};
  const server = http.createServer((req,res)=>{
    const url = new URL(req.url,"http://127.0.0.1");
    const path = url.pathname;
    res.setHeader("Access-Control-Allow-Origin",origin);
    res.setHeader("Access-Control-Allow-Headers","Content-Type,X-Access-Key");
    res.setHeader("Access-Control-Allow-Methods","GET,POST,OPTIONS");
    res.setHeader("Cache-Control","no-store");
    if(req.method==="OPTIONS"){res.writeHead(204);res.end();return;}
    state.requests.push({path,method:req.method,hasKey:Boolean(req.headers["x-access-key"]),queryKey:url.searchParams.has("key")});
    function json(body,status=200){res.writeHead(status,{"Content-Type":"application/json"});res.end(JSON.stringify(body));}
    if(path==="/health"){
      if(state.mode==="redirect"){res.writeHead(302,{Location:"/redirect-target"});res.end();return;}
      if(state.mode==="failed"){json({},503);return;}
      json(state.mode==="python"?{status:"ok",version:"fixture-1"}:
        {status:"ok",engine:state.mode==="rust-ticket-denied"?"rust":"future"});
    }else if(path==="/api/auth/status"){
      json({local:true,configured:true,authenticated:true});
    }else if(path==="/api/settings"){
      json({language:"en",theme:"dark"});
    }else if(path==="/api/app/update/check"){
      json({update_available:false});
    }else if(path==="/api/ssh/connections"){
      json({connections:[{id:"fixture-connection",title:"Legacy SSH fixture",host:"fixture.invalid",port:22,username:"fixture"}]});
    }else if(path==="/api/sessions/stream"){
      res.writeHead(200,{"Content-Type":"text/event-stream"});
      res.end('event: snapshot\ndata: {"sessions":[]}\n\n');
    }else if(path==="/api/settings/agents-md" || path==="/api/settings/memory-md"){
      json({content:""});
    }else if(path==="/api/codex/status"){
      json({logged_in:false});
    }else{
      json({},404);
    }
  });
  server.on("upgrade",(req,socket)=>{
    const u=new URL(req.url,"http://127.0.0.1");
    state.requests.push({path:u.pathname,method:"WS",hasKey:false,queryKey:u.searchParams.has("key")});
    socket.destroy();
  });
  await new Promise((resolve,reject)=>{server.once("error",reject);server.listen(0,"127.0.0.1",resolve);});
  servers.push(server);
  return {state,base:"http://127.0.0.1:"+server.address().port};
}
const browser = await puppeteer.launch({executablePath:process.env.CHROME_PATH,headless:true,
  args:["--no-sandbox","--disable-dev-shm-usage"],defaultViewport:{width:1500,height:1000}});
async function open(base, key, preferences=true) {
  const ctx=await browser.createBrowserContext();
  const page=await ctx.newPage();
  page.setDefaultTimeout(20000);
  // Seed once, not at every reload: origin-switch acceptance must observe
  // actual shared localStorage after the old key has been removed.
  const init=await page.evaluateOnNewDocument((backend,token,webOrigin,prefs)=>{
    if(location.origin!==webOrigin || sessionStorage.getItem("backend-test-seeded"))return;
    sessionStorage.setItem("backend-test-seeded","1");
    localStorage.setItem("winkterm-backend-url",backend);
    localStorage.setItem("winkterm-access-key",token);
    localStorage.setItem("winkterm-ai-visible","false");
    if(prefs){localStorage.setItem("winkterm-language","en");localStorage.setItem("winkterm-theme","dark");}
  },base,key,origin,preferences);
  const legacyCalls=[];
  const healthHeaders=[];
  const terminalSockets=[];
  const terminalRequestIds=new Set();
  let interrupts=0;
  let fixtureInputs=0;
  let pasteFrames=0;
  let bracketedPasteFrames=0;
  const cdp=await page.createCDPSession();
  await cdp.send("Network.enable");
  cdp.on("Network.webSocketCreated",({url,requestId})=>{
    const u=new URL(url);
    if(u.pathname.startsWith("/ws/terminal/")){
      terminalRequestIds.add(requestId);
      terminalSockets.push({host:u.host,key:u.searchParams.has("key"),ticket:u.searchParams.has("ticket")});
    }
  });
  cdp.on("Network.webSocketFrameSent",({requestId,response})=>{
    if(!terminalRequestIds.has(requestId)||response.opcode!==1)return;
    if(response.payloadData==="\x03")interrupts++;
    if(response.payloadData==="\r")fixtureInputs++;
    if(!response.payloadData.startsWith("\x1b[?9999;") && response.payloadData.includes("WINKTERM_PASTE_FIXTURE")){
      pasteFrames++;
      if(response.payloadData.startsWith("\x1b[200~")&&response.payloadData.endsWith("\x1b[201~"))bracketedPasteFrames++;
    }
  });
  page.on("request",req=>{
    const u=new URL(req.url());
    if(u.origin===base && legacy.test(u.pathname))legacyCalls.push(u.pathname);
    if(u.origin===base && u.pathname==="/health")healthHeaders.push(Boolean(req.headers()["x-access-key"]));
  });
  await page.goto(web,{waitUntil:"load"});
  await page.removeScriptToEvaluateOnNewDocument(init.identifier);
  return {ctx,page,legacyCalls,healthHeaders,terminalSockets,interruptCount:()=>interrupts,inputCount:()=>fixtureInputs,pasteCount:()=>pasteFrames,bracketedPasteCount:()=>bracketedPasteFrames};
}
async function workspace(page){await page.waitForSelector(".layout-container",{visible:true});}
async function blocked(page){
  await page.waitForFunction(()=>document.body.textContent.includes("Backend unavailable or unrecognized"));
  assert.equal(await page.$(".layout-container"),null);
}
async function retry(page){
  const el=await page.waitForFunction(()=>[...document.querySelectorAll("button")].find(b=>b.textContent.trim()==="Retry"));
  await el.asElement().click();
  await el.dispose();
}
async function assertPython(page, state){
  await workspace(page);
  await page.click('.activity-item[title="SSH / File Transfer"]');
  await page.waitForSelector(".ssh-panel",{visible:true});
  await page.waitForFunction(()=>document.querySelector(".ssh-panel")?.textContent.includes("Legacy SSH fixture"));
  assert.equal(await page.$('section[aria-label="Rust SSH 測試面板"]'),null);
  await page.click('.activity-item[title="Settings"]');
  await page.waitForSelector(".settings-panel:not(.rust-ai-settings)",{visible:true});
  assert.equal(await page.$(".rust-ai-settings"),null);
  assert.ok(state.requests.some(x=>x.path==="/api/ssh/connections"));
  assert.ok(state.requests.some(x=>x.path==="/api/app/update/check"));
}
try{
  step("real Rust legacy external agent API is not exposed");
  // The legacy agent protocol is not a Rust compatibility API. A web access
  // key must not activate a legacy handshake or allow implicit fallback.
  for(const path of ["/api/agent/handshake","/api/agent/skill.md","/api/agent/http.md",
    "/api/agent/install.md","/api/agent/terminals","/api/agent/ssh/connections",
    "/api/agent/events/recent","/ws/agent"]){
    for(const headers of [{},{"X-Access-Key":process.env.E2E_ADMIN_TOKEN}]){
      const response=await fetch(rust+path,{headers,redirect:"manual",signal:AbortSignal.timeout(5000)});
      assert.equal(response.status,404,"Unexpected legacy agent route: "+path);
      await response.arrayBuffer();
    }
  }
  step("real Rust first-run language preference");
  const first=await open(rust,process.env.E2E_ADMIN_TOKEN,false);
  await first.page.waitForSelector(".language-selector-overlay",{visible:true});
  const english=await first.page.waitForFunction(()=>[...document.querySelectorAll(".language-selector-option")].find(b=>b.textContent.includes("English")));
  await english.asElement().click();await english.dispose();
  await workspace(first.page);
  assert.equal(await first.page.evaluate(()=>localStorage.getItem("winkterm-language")),"en");
  assert.deepEqual(first.legacyCalls,[]);
  assert.ok(first.healthHeaders.length && first.healthHeaders.every(x=>!x));
  await first.page.waitForSelector(".terminal-container .xterm",{visible:true});
  for(let i=0;!first.terminalSockets.length && i<100;i++)await new Promise(r=>setTimeout(r,100));
  assert.ok(first.terminalSockets.length>0,"Real Rust terminal socket must be created");
  assert.ok(first.terminalSockets.every(s=>s.host===new URL(rust).host && s.ticket && !s.key));
  step("real Rust read-only terminal session inventory");
  await first.page.click('.activity-item[title="Settings"]');
  await first.page.click('[data-settings-section="sessions"]');
  const inventory = '[data-rust-session-inventory]';
  await first.page.waitForSelector(inventory, {visible:true});
  const sessionResponse = first.page.waitForResponse(r =>
    r.url() === rust + "/api/sessions" && r.request().method() === "GET");
  await first.page.click(inventory + " button");
  const snapshot = await sessionResponse;
  step("session inventory: verify response metadata");
  assert.equal(snapshot.status(), 200);
  assert.equal(snapshot.headers()["cache-control"], "no-store");
  assert.ok(snapshot.request().headers()["x-access-key"]);
  assert.equal(new URL(snapshot.url()).search, "");
  const rows = (await snapshot.json()).sessions;
  assert.ok(rows.some(s => s.type === "local"));
  assert.ok(rows.every(s => !Object.hasOwn(s, "connection_id")));
  step("session inventory: compare rendered collection");
  await first.page.waitForSelector(inventory + '[data-status="ready"]');
  const visibleIds = await first.page.evaluate(selector =>
    Array.from(document.querySelectorAll(selector + " [data-session-id]"),
      el => el.getAttribute("data-session-id")).sort(), inventory);
  assert.deepEqual(visibleIds, rows.map(s => s.id).sort());
  step("session inventory: refresh again");
  const refreshed = first.page.waitForResponse(r =>
    r.url() === rust + "/api/sessions" && r.request().method() === "GET");
  await first.page.click(inventory + " button");
  assert.equal((await refreshed).status(), 200);
  await first.page.waitForSelector(inventory + '[data-status="ready"]');
  step("session inventory: opt-in live authenticated stream");
  const auto = inventory + " [data-session-auto-refresh]";
  const eventResponse = first.page.waitForResponse(r =>
    r.url() === rust + "/api/session-events" && r.request().method() === "GET");
  await first.page.click(auto);
  const live = await eventResponse;
  assert.equal(live.status(),200);
  assert.equal(new URL(live.url()).search,"");
  assert.ok(live.request().headers()["x-access-key"]);
  assert.ok(live.headers()["content-type"].startsWith("text/event-stream"));
  await first.page.waitForSelector(inventory + '[data-status="ready"]');
  await first.page.click(auto);
  assert.equal(await first.page.$eval(auto,el=>el.checked),false);
  let requestsAfterStop=0;
  const countSession=req=>{
    if (req.url()===rust+"/api/session-events" && req.method()==="GET") requestsAfterStop++;
  };
  first.page.on("request",countSession);
  await new Promise(resolve=>setTimeout(resolve,5500));
  first.page.off("request",countSession);
  assert.equal(requestsAfterStop,0,"Disabled stream opened again");
  assert.deepEqual(first.legacyCalls, []);
  step("Rust terminal appearance applies and resets");
  await first.page.click('[data-settings-section="appearance"]');
  // The xterm DOM renderer exposes real row font metrics. Wait for the
  // rendered rows instead of checking only saved preferences.
  const renderedSize = size => first.page.waitForFunction(expected => {
    const rows = document.querySelector(".terminal-container .xterm .xterm-rows");
    return !!rows && parseFloat(getComputedStyle(rows).fontSize) === expected;
  }, {}, size);
  await renderedSize(14);
  const socketCount = first.terminalSockets.length;
  await first.page.select("#rust-terminal-size","20");
  await first.page.select("#rust-terminal-cursor","block");
  await first.page.waitForFunction(()=>{
    const p=JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")||"{}");
    return p.fontSize===20 && p.cursorStyle==="block";
  });
  await renderedSize(20);
  assert.equal(first.terminalSockets.length, socketCount, "Appearance edit reopened terminal socket");
  await first.page.click("#rust-terminal-reset");
  await first.page.waitForFunction(()=>{
    const p=JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")||"{}");
    return p.fontSize===null && p.cursorStyle==="bar" && p.cursorBlink===true;
  });
  await renderedSize(14);
  assert.equal(first.terminalSockets.length, socketCount, "Appearance reset reopened terminal socket");
  await first.page.select("#rust-terminal-size","18");
  await renderedSize(18);
  step("Rust scrollback preference and explicit reduction consent");
  await first.page.select("#rust-terminal-scrollback","10000");
  await first.page.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).scrollback===10000);
  first.page.once("dialog",d=>void d.dismiss());
  await first.page.select("#rust-terminal-scrollback","1000");
  assert.equal(await first.page.evaluate(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).scrollback),10000);
  first.page.once("dialog",d=>void d.accept());
  await first.page.select("#rust-terminal-scrollback","5000");
  await first.page.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).scrollback===5000);
  await first.page.select("#rust-terminal-scrollback","10000");
  await first.page.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).scrollback===10000);
  await first.page.click("#rust-terminal-reset");
  assert.equal(await first.page.evaluate(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).scrollback),10000);
  await first.page.select("#rust-terminal-size","18");
  await renderedSize(18);
  step("Rust copy-on-selection preference defaults off and persists");
  assert.equal(await first.page.$eval("#rust-terminal-copy-selection",el=>el.checked),false);
  await first.page.click("#rust-terminal-copy-selection");
  await first.page.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).copyOnSelection===true);
  await first.page.click("#rust-terminal-reset");
  assert.equal(await first.page.$eval("#rust-terminal-copy-selection",el=>el.checked),true);
  await first.page.select("#rust-terminal-size","18");
  await renderedSize(18);
  await first.page.click("#rust-terminal-copy-selection");
  await first.page.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).copyOnSelection===false);
  step("Rust terminal copy shortcut preference");
  assert.equal(await first.page.$eval("#rust-terminal-copy-shortcut",el=>el.value),"selection");
  await first.page.select("#rust-terminal-copy-shortcut","terminal");
  await first.page.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).copyShortcut==="terminal");
  await first.page.click("#rust-terminal-reset");
  assert.equal(await first.page.$eval("#rust-terminal-copy-shortcut",el=>el.value),"terminal");
  await first.page.select("#rust-terminal-size","18");
  await renderedSize(18);
  step("Rust real clipboard and terminal interrupt shortcuts");
  step("clipboard: grant Chromium fixture permissions");
  // Use the protocol's permission enums directly: Puppeteer permission-name
  // support varies by version. Scope the grant to the disposable context.
  // Chromium BrowserHandler::Disable resets permission overrides when
  // its DevTools session detaches. Keep this session alive through acceptance.
  const clipboardSession=await first.page.createCDPSession();
  await clipboardSession.send("Browser.grantPermissions",{
    origin, browserContextId:first.ctx.id,
    permissions:["clipboardReadWrite","clipboardSanitizedWrite"],
  });
  step("clipboard: focus and print fixture");
  const terminal = ".terminal-container .xterm";
  const input = terminal + " .xterm-helper-textarea";
  const key = "winkterm-rust-terminal-appearance";
  const initialSockets = first.terminalSockets.length;
  // Report only fixed error categories, never raw clipboard data or URLs.
  const clipboardOp = async (write) => {
    const result=await first.page.evaluate(async write=>{
      try {
        if(!document.hasFocus())return {error:"document-not-focused"};
        if(!navigator.clipboard)return {error:"clipboard-unavailable"};
        if(write){await navigator.clipboard.writeText("clipboard-sentinel");return {ok:true};}
        const text=await navigator.clipboard.readText();
        return {ok:true,fixture:text==="WINKTERM_COPY_FIXTURE",sentinel:text==="clipboard-sentinel"};
      }catch(error){
        return {error:["NotAllowedError","NotFoundError","SecurityError","AbortError"].includes(error?.name)?error.name:"other"};
      }
    },write);
    assert.ok(result.ok,"Clipboard operation failed: "+result.error);
    return result.fixture?"WINKTERM_COPY_FIXTURE":result.sentinel?"clipboard-sentinel":"other";
  };
  const clip = () => clipboardOp(false);
  const seedClip = () => clipboardOp(true);
  const setCopy = async (copyOnSelection,copyShortcut) => {
    await first.page.evaluate((key,copyOnSelection,copyShortcut)=>{
      const p=JSON.parse(localStorage.getItem(key));
      localStorage.setItem(key,JSON.stringify({...p,copyOnSelection,copyShortcut}));
      window.dispatchEvent(new Event("winkterm-rust-terminal-appearance-changed"));
    },key,copyOnSelection,copyShortcut);
  };
  // Settings hides the mounted terminal layer on desktop. Return to the
  // terminal activity before using real pointer/keyboard input.
  step("clipboard: reveal terminal activity");
  await first.page.bringToFront();
  await first.page.click('.activity-item[title="Terminal"]');
  await first.page.waitForSelector(terminal,{visible:true});
  step("clipboard: focus visible terminal");
  await first.page.click(terminal);
  await first.page.focus(input);
  await first.page.waitForFunction(sel=>document.activeElement===document.querySelector(sel),{},input);
  step("clipboard: print fixture");
  const inputBefore=first.inputCount();
  await first.page.keyboard.type("printf 'WINKTERM_COPY_FIXTURE\\n'");
  await first.page.keyboard.press("Enter");
  await first.page.waitForFunction(()=>[...document.querySelectorAll(".terminal-container .xterm-rows > div")].some(r=>r.textContent.trim()==="WINKTERM_COPY_FIXTURE"));
  assert.ok(first.inputCount()>inputBefore);
  // Select a known harmless output line using real mouse gestures, not a
  // programmatic xterm selection or mocked clipboard implementation.
  const selectFixture=async()=>{
    const point=await first.page.evaluate(()=>{
      const row=[...document.querySelectorAll(".terminal-container .xterm-rows > div")].find(r=>r.textContent.trim()==="WINKTERM_COPY_FIXTURE");
      if(!row)return {error:"missing-row"};
      const walker=document.createTreeWalker(row,NodeFilter.SHOW_TEXT);
      const chars=[];
      while(walker.nextNode()){
        const node=walker.currentNode;
        for(let offset=0;offset<node.textContent.length;offset++)chars.push({node,offset,char:node.textContent[offset]});
      }
      const start=chars.map(c=>c.char).join("").indexOf("WINKTERM_COPY_FIXTURE");
      if(start<0)return {error:"missing-text"};
      const first=chars[start],last=chars[start+"WINKTERM_COPY_FIXTURE".length-1];
      const range=document.createRange();
      range.setStart(first.node,first.offset);
      range.setEnd(last.node,last.offset+1);
      const rect=range.getBoundingClientRect();
      if(!rect.width||!rect.height)return {error:"zero-text-bounds"};
      const cell=rect.width/"WINKTERM_COPY_FIXTURE".length;
      return {startX:rect.left+cell*0.15,endX:rect.right-cell*0.05,y:rect.top+rect.height/2};
    });
    assert.ok(!point.error,"Fixture selection failed: "+point.error);
    await first.page.mouse.move(point.startX,point.y);
    await first.page.mouse.down();
    await first.page.mouse.move(point.endX,point.y,{steps:12});
    await first.page.mouse.up();
    await first.page.waitForFunction(()=>!!document.querySelector(".terminal-container .xterm-selection > div"));
  };
  step("clipboard: disabled selection copy");
  await setCopy(false,"terminal");
  step("clipboard: verify focused page and permissions");
  const permission=await first.page.evaluate(async()=>{
    const state=async name=>{try{return (await navigator.permissions.query({name})).state;}catch{return "unsupported";}};
    return {focused:document.hasFocus(),read:await state("clipboard-read"),write:await state("clipboard-write")};
  });
  console.log("Clipboard fixture permission states: "+JSON.stringify(permission));
  assert.ok(permission.focused,"Clipboard page not focused");
  assert.equal(permission.read,"granted","Clipboard read permission not granted");
  assert.equal(permission.write,"granted","Clipboard write permission not granted");
  step("clipboard: seed sentinel");
  await seedClip();
  step("clipboard: read seeded sentinel");
  assert.equal(await clip(),"clipboard-sentinel");
  step("clipboard: select fixture with auto-copy disabled");
  await selectFixture();
  step("clipboard: read after disabled selection");
  assert.equal(await clip(),"clipboard-sentinel","Disabled auto-copy changed clipboard");
  step("clipboard: explicit copy shortcut focus");
  await first.page.focus(input);
  await first.page.waitForFunction(sel=>document.activeElement===document.querySelector(sel),{},input);
  step("clipboard: explicit copy shortcut dispatch");
  const before=first.interruptCount();
  await first.page.keyboard.down("Control");
  await first.page.keyboard.down("Shift");
  await first.page.keyboard.press("KeyC");
  await first.page.keyboard.up("Shift");
  await first.page.keyboard.up("Control");
  step("clipboard: explicit copy shortcut readback");
  for(let i=0;await clip()!=="WINKTERM_COPY_FIXTURE"&&i<50;i++)await new Promise(r=>setTimeout(r,100));
  assert.equal(await clip(),"WINKTERM_COPY_FIXTURE","Explicit copy did not write exact fixture");
  step("clipboard: explicit copy must not interrupt");
  assert.equal(first.interruptCount(),before,"Explicit copy sent interrupt");
  step("clipboard: Ctrl+C interrupt");
  await first.page.focus(input);
  await first.page.keyboard.down("Control");
  await first.page.keyboard.press("KeyC");
  await first.page.keyboard.up("Control");
  for(let i=0;first.interruptCount()===before&&i<50;i++)await new Promise(r=>setTimeout(r,100));
  assert.equal(first.interruptCount(),before+1);
  step("clipboard: enabled selection copy");
  await setCopy(true,"terminal");
  await seedClip();
  await first.page.click(terminal);
  await selectFixture();
  for(let i=0;await clip()!=="WINKTERM_COPY_FIXTURE"&&i<50;i++)await new Promise(r=>setTimeout(r,100));
  assert.equal(await clip(),"WINKTERM_COPY_FIXTURE");
  assert.equal(first.interruptCount(),before+1);
  assert.equal(first.terminalSockets.length,initialSockets);
  await setCopy(false,"terminal");
  step("paste: default multiline confirmation blocks cancelled clipboard event");
  const pasteText="# WINKTERM_PASTE_FIXTURE\\n# WINKTERM_PASTE_END\\n".replaceAll("\\n","\n");
  const dispatchPaste = text => first.page.evaluate((selector,text)=>{
    const target=document.querySelector(selector);
    if(!target)throw Error("Missing terminal input");
    const data=new DataTransfer();
    data.setData("text/plain",text);
    return target.dispatchEvent(new ClipboardEvent("paste",{clipboardData:data,bubbles:true,cancelable:true}));
  },input,text);
  await first.page.focus(input);
  const pasteBefore=first.pasteCount();
  let cancelled=false;
  first.page.once("dialog",d=>{cancelled=true;void d.dismiss();});
  await dispatchPaste(pasteText);
  assert.equal(cancelled,true,"Multiline paste confirmation missing");
  await new Promise(r=>setTimeout(r,150));
  assert.equal(first.pasteCount(),pasteBefore,"Cancelled paste reached terminal socket");
  step("paste: approved clipboard event reaches terminal socket");
  let approved=false;
  first.page.once("dialog",d=>{approved=true;void d.accept();});
  await dispatchPaste(pasteText);
  assert.equal(approved,true,"Multiline paste confirmation missing");
  for(let i=0;first.pasteCount()===pasteBefore&&i<50;i++)await new Promise(r=>setTimeout(r,100));
  assert.ok(first.pasteCount()>pasteBefore,"Approved paste did not reach terminal socket");
  // Use fixed harmless shell comments only; never print clipboard payloads.
  const waitPaste = async before=>{
    for(let i=0;first.pasteCount()===before&&i<50;i++)await new Promise(r=>setTimeout(r,100));
    assert.equal(first.pasteCount(),before+1,"Expected exactly one fixture paste frame");
  };
  const withPasteDialog=async(action,accept,expected)=>{
    let dialogs=0;
    const before=first.pasteCount();
    const handler=d=>{dialogs++;void (accept?d.accept():d.dismiss());};
    first.page.on("dialog",handler);
    try {
      await action();
      // Native clipboard dispatch may complete after keyup. Retain the
      // handler until a dialog or terminal frame actually arrives.
      for(let i=0;dialogs===0&&first.pasteCount()===before&&i<50;i++)
        await new Promise(r=>setTimeout(r,100));
      if(expected===0||accept)await waitPaste(before);
      else await new Promise(r=>setTimeout(r,150));
      assert.equal(dialogs,expected,"Unexpected paste dialog count");
      return dialogs;
    } finally { first.page.off("dialog",handler); }
  };
  const interrupt=async()=>{
    await first.page.focus(input);
    await first.page.keyboard.down("Control");
    await first.page.keyboard.press("KeyC");
    await first.page.keyboard.up("Control");
  };
  // Capture only event counts, never clipboard contents. The browser's
  // trusted native paste event must actually reach the terminal input.
  await first.page.evaluate(selector=>{
    window.__winktermTrustedPasteCount=0;
    document.addEventListener("paste",event=>{
      if(event.isTrusted&&event.target instanceof Element&&event.target.matches(selector))
        window.__winktermTrustedPasteCount++;
    },true);
  },input);
  const nativePaste=async text=>{
    await first.page.focus(input);
    await first.page.waitForFunction(selector=>document.activeElement===document.querySelector(selector),{},input);
    const before=await first.page.evaluate(async text=>{
      await navigator.clipboard.writeText(text);
      if(await navigator.clipboard.readText()!==text)throw Error("Fixture clipboard roundtrip failed");
      return window.__winktermTrustedPasteCount;
    },text);
    // Linux xterm reserves unshifted Ctrl+V for terminal input (^V).
    // Ask Chromium to execute its native editing command on Ctrl+Shift+V;
    // unlike dispatchPaste, this uses the actual browser clipboard.
    await first.page.keyboard.down("Control");
    await first.page.keyboard.down("Shift");
    try { await first.page.keyboard.press("KeyV",{commands:["Paste"]}); }
    finally {
      await first.page.keyboard.up("Shift");
      await first.page.keyboard.up("Control");
    }
    await first.page.waitForFunction(before=>window.__winktermTrustedPasteCount>before,{timeout:5000},before);
    assert.equal(await first.page.evaluate(()=>window.__winktermTrustedPasteCount),before+1);
  };
  step("paste: single line without newline needs no dialog");
  await interrupt();
  let previousPaste=first.pasteCount();
  assert.equal(await withPasteDialog(()=>dispatchPaste("# WINKTERM_PASTE_FIXTURE"),false,0),0);
  await waitPaste(previousPaste);
  step("paste: native keyboard paste trailing newline cancellation");
  await interrupt();
  previousPaste=first.pasteCount();
  assert.equal(await withPasteDialog(()=>nativePaste("# WINKTERM_PASTE_FIXTURE\n"),false,1),1);
  await new Promise(r=>setTimeout(r,150));
  assert.equal(first.pasteCount(),previousPaste);
  step("paste: disabled confirmation through settings");
  await first.page.click('.activity-item[title="Settings"]');
  await first.page.click('[data-settings-section="appearance"]');
  await first.page.waitForSelector("#rust-terminal-confirm-paste",{visible:true});
  await first.page.click("#rust-terminal-confirm-paste");
  await first.page.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).confirmMultilinePaste===false);
  await first.page.click("#rust-terminal-reset");
  assert.equal(await first.page.$eval("#rust-terminal-confirm-paste",el=>el.checked),false);
  await first.page.select("#rust-terminal-size","18");
  await renderedSize(18);
  await first.page.click('.activity-item[title="Terminal"]');
  await first.page.waitForSelector(terminal,{visible:true});
  await interrupt();
  previousPaste=first.pasteCount();
  assert.equal(await withPasteDialog(()=>nativePaste(pasteText),false,0),0);
  await waitPaste(previousPaste);
  step("paste: restore default protection");
  await first.page.click('.activity-item[title="Settings"]');
  await first.page.click('[data-settings-section="appearance"]');
  await first.page.click("#rust-terminal-confirm-paste");
  await first.page.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).confirmMultilinePaste===true);
  await first.page.click('.activity-item[title="Terminal"]');
  await first.page.waitForSelector(terminal,{visible:true});
  await interrupt();
  step("paste: enable terminal bracketed paste mode");
  // The foreground sleep keeps the shell from changing terminal mode until
  // the fixture paste has been observed; it is interrupted after the check.
  await first.page.keyboard.type("printf '\\033[?2004hWINKTERM_BRACKET_MODE\\n'; sleep 30");
  await first.page.keyboard.press("Enter");
  await first.page.waitForFunction(()=>[...document.querySelectorAll(".terminal-container .xterm-rows > div")].some(r=>r.textContent.trim()==="WINKTERM_BRACKET_MODE"));
  step("paste: approved native keyboard paste retains bracket framing");
  previousPaste=first.pasteCount();
  const bracketBefore=first.bracketedPasteCount();
  assert.equal(await withPasteDialog(()=>nativePaste(pasteText),true,1),1);
  await waitPaste(previousPaste);
  assert.equal(first.bracketedPasteCount(),bracketBefore+1);
  await interrupt();
  // Restore normal terminal mode even if the shell did not reset it itself.
  await first.page.keyboard.type("printf '\\033[?2004l\\n'");
  await first.page.keyboard.press("Enter");
  assert.equal(first.terminalSockets.length,initialSockets);
  step("clipboard: revoke fixture permission overrides");
  await clipboardSession.send("Browser.resetPermissions",{browserContextId:first.ctx.id});
  await clipboardSession.detach();
  await first.page.click('.activity-item[title="Settings"]');
  await first.page.click('[data-settings-section="appearance"]');
  assert.equal(await first.page.$eval("#rust-terminal-confirm-paste",el=>el.checked),true);
  step("terminal preferences: invalid and missing storage fail to safe defaults");
  const savedPrefs=await first.page.evaluate(key=>localStorage.getItem(key),key);
  const writeRaw=raw=>first.page.evaluate((key,raw)=>{
    if(raw===null)localStorage.removeItem(key);else localStorage.setItem(key,raw);
    window.dispatchEvent(new Event("winkterm-rust-terminal-appearance-changed"));
  },key,raw);
  const assertDefaults=async()=>{
    await first.page.waitForFunction(()=>{
      const v=id=>document.querySelector("#rust-terminal-"+id)?.value;
      const c=id=>document.querySelector("#rust-terminal-"+id)?.checked;
      return v("font")==="default"&&v("size")==="auto"&&v("line-height")==="auto"&&
        v("cursor")==="bar"&&c("blink")===true&&v("scrollback")==="5000"&&
        c("copy-selection")===false&&v("copy-shortcut")==="selection"&&c("confirm-paste")===true;
    });
    await renderedSize(14);
  };
  for(const raw of [null,"{invalid",JSON.stringify({
    font:"__proto__",fontSize:999,lineHeight:0,cursorStyle:"invalid",cursorBlink:1,
    scrollback:999999999,copyOnSelection:"true",copyShortcut:"invalid",confirmMultilinePaste:0
  })]){
    await writeRaw(raw);
    await assertDefaults();
  }
  step("terminal preferences: reset preserves newer persisted behavior before notification");
  // Emulate a storage write whose notification has not reached this mounted
  // settings component yet. Deliberately do not dispatch the refresh event.
  await first.page.evaluate(key=>{
    localStorage.setItem(key,JSON.stringify({
      font:"monospace",fontSize:20,lineHeight:1.4,cursorStyle:"block",cursorBlink:false,
      scrollback:20000,copyOnSelection:true,copyShortcut:"terminal",confirmMultilinePaste:false
    }));
  },key);
  // The UI still shows the previous defaults: verify that this actually
  // exercises the stale-render case, not an already refreshed component.
  assert.equal(await first.page.$eval("#rust-terminal-scrollback",el=>el.value),"5000");
  await first.page.click("#rust-terminal-reset");
  await first.page.waitForFunction(key=>{
    const p=JSON.parse(localStorage.getItem(key)||"null");
    return !!p&&p.font==="default"&&p.fontSize===null&&p.lineHeight===null&&
      p.cursorStyle==="bar"&&p.cursorBlink===true&&p.scrollback===20000&&
      p.copyOnSelection===true&&p.copyShortcut==="terminal"&&p.confirmMultilinePaste===false;
  },{},key);
  await first.page.waitForFunction(()=>{
    const v=id=>document.querySelector("#rust-terminal-"+id)?.value;
    const c=id=>document.querySelector("#rust-terminal-"+id)?.checked;
    return v("size")==="auto"&&v("scrollback")==="20000"&&
      c("copy-selection")===true&&v("copy-shortcut")==="terminal"&&c("confirm-paste")===false;
  });
  step("terminal preferences: single-field edit preserves newer persisted behavior");
  // Change storage without notifying the currently mounted settings form.
  // A font edit must not overwrite unrelated fields from its stale render.
  await first.page.evaluate(key=>{
    const p=JSON.parse(localStorage.getItem(key));
    localStorage.setItem(key,JSON.stringify({...p,scrollback:10000,copyOnSelection:false}));
  },key);
  assert.equal(await first.page.$eval("#rust-terminal-scrollback",el=>el.value),"20000");
  await first.page.select("#rust-terminal-size","18");
  await first.page.waitForFunction(key=>{
    const p=JSON.parse(localStorage.getItem(key)||"null");
    return !!p&&p.fontSize===18&&p.scrollback===10000&&p.copyOnSelection===false&&
      p.copyShortcut==="terminal"&&p.confirmMultilinePaste===false;
  },{},key);
  await first.page.waitForFunction(()=>document.querySelector("#rust-terminal-scrollback")?.value==="10000");
  step("terminal preferences: stale-render scrollback reduction still requires consent");
  // Rendered value is 10000; the persisted capacity has increased to 20000.
  // Selecting the rendered value would not fire change, so select 5000.
  // Use 20000 -> 10000 via a stale rendered 1000 to exercise a reduction
  // which would look like an increase to the old rendered comparison.
  await writeRaw(JSON.stringify({...JSON.parse(savedPrefs),scrollback:1000}));
  await first.page.waitForFunction(()=>document.querySelector("#rust-terminal-scrollback")?.value==="1000");
  await first.page.evaluate(key=>{
    const p=JSON.parse(localStorage.getItem(key));
    localStorage.setItem(key,JSON.stringify({...p,scrollback:20000}));
  },key);
  let staleReductionDialogs=0;
  const denyStaleReduction=async dialog=>{staleReductionDialogs++;await dialog.dismiss();};
  first.page.on("dialog",denyStaleReduction);
  try {
    await first.page.select("#rust-terminal-scrollback","10000");
    assert.equal(staleReductionDialogs,1,"Reduction compared with stale rendered capacity");
    assert.equal(await first.page.evaluate(key=>JSON.parse(localStorage.getItem(key)).scrollback,key),20000);
  }finally{first.page.off("dialog",denyStaleReduction);}
  step("terminal preferences: restore saved values");
  assert.equal(JSON.parse(savedPrefs).fontSize,18,"Saved fixture font size was not 18");
  await writeRaw(savedPrefs);
  await first.page.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).fontSize===18);
  step("terminal preferences: verify restored font rendering");
  await renderedSize(18);
  step("terminal preferences: reveal terminal activity");
  await first.page.click('.activity-item[title="Terminal"]');
  await first.page.waitForSelector(terminal,{visible:true});
  const visibleSizes=async (count,size)=>first.page.waitForFunction((count,size)=>{
    const rows=[...document.querySelectorAll(".terminal-container .xterm .xterm-rows")].filter(r=>r.getClientRects().length>0);
    return rows.length===count&&rows.every(r=>parseFloat(getComputedStyle(r).fontSize)===size);
  },{},count,size);
  const beforeSplitSockets=first.terminalSockets.length;
  step("terminal preferences: activate side-by-side layout");
  await first.page.click('.layout-btn[title="Side by Side"]');
  step("terminal preferences: wait for both split terminals to render");
  await visibleSizes(2,18);
  step("terminal preferences: wait for second terminal WebSocket");
  for(let i=0;first.terminalSockets.length<beforeSplitSockets+1&&i<100;i++)
    await new Promise(r=>setTimeout(r,100));
  const splitSockets=first.terminalSockets.length;
  assert.ok(splitSockets>=beforeSplitSockets+1,"Second split terminal WebSocket was not created");
  step("terminal preferences: live updates across both mounted terminals");
  await first.page.click('.activity-item[title="Settings"]');
  await first.page.click('[data-settings-section="appearance"]');
  await first.page.select("#rust-terminal-size","20");
  await first.page.click('.activity-item[title="Terminal"]');
  await visibleSizes(2,20);
  assert.equal(first.terminalSockets.length,splitSockets,"Preference update recreated split terminal sockets");
  const splitAppearanceSnapshot=()=>first.page.evaluate(()=>{
    const p=JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")||"{}");
    return {
      persistedSize:typeof p.fontSize==="number"?p.fontSize:null,
      persistedScrollback:typeof p.scrollback==="number"?p.scrollback:null,
      persistedCopySelection:p.copyOnSelection===true,
      persistedTerminalShortcut:p.copyShortcut==="terminal",
      persistedConfirmPaste:p.confirmMultilinePaste===true,
      settingsMounted:!!document.querySelector("[data-rust-terminal-appearance]"),
      visibleSizes:[...document.querySelectorAll(".terminal-container .xterm .xterm-rows")]
        .filter(r=>r.getClientRects().length>0).map(r=>parseFloat(getComputedStyle(r).fontSize))
    };
  });
  try {
    step("terminal preferences: reset precondition and mounted settings");
    await first.page.click('.activity-item[title="Settings"]');
    await first.page.click('[data-settings-section="appearance"]');
    await first.page.waitForSelector("#rust-terminal-reset",{visible:true});
    await first.page.waitForFunction(()=>{
      const v=id=>document.querySelector("#rust-terminal-"+id)?.value;
      const c=id=>document.querySelector("#rust-terminal-"+id)?.checked;
      return v("size")==="20"&&v("scrollback")==="10000"&&
        c("copy-selection")===false&&v("copy-shortcut")==="terminal"&&c("confirm-paste")===true;
    });
    const before=await splitAppearanceSnapshot();
    assert.equal(before.persistedSize,20);
    assert.equal(before.persistedScrollback,10000);
    assert.equal(before.persistedCopySelection,false);
    assert.equal(before.persistedTerminalShortcut,true);
    assert.equal(before.persistedConfirmPaste,true);
    step("terminal preferences: reset appearance persists behavior settings");
    await first.page.click("#rust-terminal-reset");
    await first.page.waitForFunction(()=>{
      const p=JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")||"null");
      return !!p&&p.fontSize===null&&p.scrollback===10000&&p.copyOnSelection===false&&
        p.copyShortcut==="terminal"&&p.confirmMultilinePaste===true;
    });
    step("terminal preferences: reset settings controls reflect persisted defaults");
    await first.page.waitForFunction(()=>{
      const v=id=>document.querySelector("#rust-terminal-"+id)?.value;
      const c=id=>document.querySelector("#rust-terminal-"+id)?.checked;
      return v("size")==="auto"&&v("scrollback")==="10000"&&
        c("copy-selection")===false&&v("copy-shortcut")==="terminal"&&c("confirm-paste")===true;
    });
    step("terminal preferences: reset renders both split terminals at default size");
    await first.page.click('.activity-item[title="Terminal"]');
    await visibleSizes(2,14);
    assert.equal(first.terminalSockets.length,splitSockets);
  }catch(error){
    console.log("Split reset diagnostics:",JSON.stringify(await splitAppearanceSnapshot()));
    throw error;
  }
  await first.page.click('.activity-item[title="Settings"]');
  await first.page.click('[data-settings-section="appearance"]');
  await first.page.select("#rust-terminal-size","18");
  await first.page.click('.activity-item[title="Terminal"]');
  await visibleSizes(2,18);
  await first.page.click('.layout-btn[title="Single"]');
  await visibleSizes(1,18);
  await first.page.click('.activity-item[title="Settings"]');
  await first.page.click('[data-settings-section="appearance"]');
  step("terminal preferences: cross-tab storage synchronization");
  const prefsPeer=await first.ctx.newPage();
  prefsPeer.setDefaultTimeout(20000);
  try {
    await prefsPeer.goto(web,{waitUntil:"load"});
    await workspace(prefsPeer);
    await prefsPeer.click('.activity-item[title="Settings"]');
    await prefsPeer.click('[data-settings-section="appearance"]');
    await prefsPeer.waitForSelector("#rust-terminal-size",{visible:true});
    await prefsPeer.select("#rust-terminal-size","22");
    await first.page.waitForFunction(()=>document.querySelector("#rust-terminal-size")?.value==="22");
    await renderedSize(22);
    await prefsPeer.select("#rust-terminal-size","18");
    await first.page.waitForFunction(()=>document.querySelector("#rust-terminal-size")?.value==="18");
    await renderedSize(18);
  }finally{await prefsPeer.close();}
  await first.page.bringToFront();
  step("terminal preferences: reveal and focus scrollback PTY");
  await first.page.click('.activity-item[title="Terminal"]');
  await visibleSizes(1,18);
  const visibleTerminal = ".terminal-container .xterm";
  const focusVisibleTerminal = async () => {
    const handle=await first.page.evaluateHandle(selector=>{
      const terminals=[...document.querySelectorAll(selector)];
      return terminals.find(t=>t.getClientRects().length>0)?.querySelector(".xterm-helper-textarea");
    },visibleTerminal);
    try {
      const element=handle.asElement();
      assert.ok(element,"Visible terminal input is missing");
      await element.focus();
      await first.page.waitForFunction(selector=>{
        const t=[...document.querySelectorAll(selector)].find(e=>e.getClientRects().length>0);
        return !!t&&document.hasFocus()&&document.activeElement===t.querySelector(".xterm-helper-textarea");
      },{},visibleTerminal);
    }finally{await handle.dispose();}
  };
  const waitForFixtureRow=marker=>first.page.waitForFunction((selector,marker)=>{
    const t=[...document.querySelectorAll(selector)].find(e=>e.getClientRects().length>0);
    return !!t&&[...t.querySelectorAll(".xterm-rows > div")].some(r=>r.textContent.trim()===marker);
  },{},visibleTerminal,marker);
  // Do not infer shell readiness from a rendered terminal or from the
  // completion of the keyboard API. Prove an actual PTY roundtrip first.
  await focusVisibleTerminal();
  await first.page.keyboard.down("Control");
  await first.page.keyboard.press("KeyC");
  await first.page.keyboard.up("Control");
  step("terminal preferences: prove scrollback PTY accepts shell input");
  const sendFixtureCommand=async command=>{
    await focusVisibleTerminal();
    const before=first.inputCount();
    await first.page.keyboard.type(command);
    await first.page.keyboard.press("Enter");
    for(let i=0;first.inputCount()===before&&i<100;i++)
      await new Promise(resolve=>setTimeout(resolve,50));
    assert.equal(first.inputCount(),before+1,"Expected one actual terminal Enter frame");
  };
  // Split the marker in the shell format string arguments, so the echoed
  // command itself cannot satisfy the rendered output assertion.
  await sendFixtureCommand("printf '%s%s\\n' WINKTERM_SCROLL_ READY");
  await waitForFixtureRow("WINKTERM_SCROLL_READY");
  // Read xterm's public active-buffer metrics, not a DOM scrollbar-height
  // approximation. Diagnostics are compiled only into the dedicated E2E build.
  const readBufferMetrics=()=>first.page.evaluate(()=>{
    const terminal=[...document.querySelectorAll(".terminal-container .xterm")]
      .find(element=>element.getClientRects().length>0);
    if(!terminal)return null;
    return {
      scrollback:Number(terminal.dataset.winktermScrollback),
      length:Number(terminal.dataset.winktermBufferLength),
      baseY:Number(terminal.dataset.winktermBufferBaseY),
    };
  });
  const waitForBufferMetrics=({scrollback,minBaseY,maxBaseY})=>first.page.waitForFunction(
    expected=>{
      const terminal=[...document.querySelectorAll(".terminal-container .xterm")]
        .find(element=>element.getClientRects().length>0);
      if(!terminal)return false;
      const {winktermScrollback,winktermBufferLength,winktermBufferBaseY}=terminal.dataset;
      const actualScrollback=Number(winktermScrollback);
      const length=Number(winktermBufferLength);
      const baseY=Number(winktermBufferBaseY);
      return actualScrollback===expected.scrollback&&Number.isFinite(length)&&
        Number.isFinite(baseY)&&baseY>=expected.minBaseY&&baseY<=expected.maxBaseY&&length>baseY;
    },{}, {scrollback,minBaseY,maxBaseY});
  step("terminal preferences: verify persisted and mounted scrollback before PTY growth");
  // The persisted fixture must still be applied to the actual mounted xterm
  // before generating output. A rendered font alone does not prove this.
  assert.equal(JSON.parse(savedPrefs).scrollback,10000,"Unexpected saved scrollback fixture");
  try {
    await first.page.waitForFunction(()=>{
      const p=JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")||"null");
      const t=[...document.querySelectorAll(".terminal-container .xterm")]
        .find(element=>element.getClientRects().length>0);
      return p?.scrollback===10000&&t?.dataset.winktermScrollback==="10000";
    });
  }catch(error){
    console.log("Scrollback precondition numeric diagnostics:",JSON.stringify({
      persisted:await first.page.evaluate(key=>JSON.parse(localStorage.getItem(key)||"null")?.scrollback??null,key),
      mounted:await readBufferMetrics(),socketCount:first.terminalSockets.length
    }));
    throw error;
  }
  step("terminal preferences: send real PTY scrollback command");
  const beforeGrowth=await readBufferMetrics();
  try {
    await sendFixtureCommand("seq 1 1400; printf '%s%s\\n' WINKTERM_SCROLL_ DONE");
    step("terminal preferences: wait for real PTY completion marker");
    await waitForFixtureRow("WINKTERM_SCROLL_DONE");
    step("terminal preferences: verify actual xterm scrollback growth");
    await waitForBufferMetrics({scrollback:JSON.parse(savedPrefs).scrollback,minBaseY:1300,maxBaseY:20000});
  }catch(error){
    console.log("Scrollback growth numeric diagnostics:",JSON.stringify({
      before:beforeGrowth,after:await readBufferMetrics(),
      enterFrames:first.inputCount(),socketCount:first.terminalSockets.length
    }));
    throw error;
  }
  const beforeShrink=await readBufferMetrics();
  assert.ok(beforeShrink&&beforeShrink.baseY>=1300,"PTY output did not populate the xterm scrollback buffer");
  // Changing preferences from a peer keeps the measured terminal's layout
  // mounted and avoids hide/show fit/reflow altering its viewport dimensions.
  // The same-tab reduction consent was exercised earlier in this fixture.
  step("terminal preferences: open scrollback settings peer");
  const scrollPeer=await first.ctx.newPage();
  scrollPeer.setDefaultTimeout(20000);
  const scrollSockets=first.terminalSockets.length;
  try {
    await scrollPeer.goto(web,{waitUntil:"load"});
    await workspace(scrollPeer);
    await scrollPeer.click('.activity-item[title="Settings"]');
    await scrollPeer.click('[data-settings-section="appearance"]');
    await scrollPeer.waitForSelector("#rust-terminal-scrollback",{visible:true});
    assert.equal(await scrollPeer.$eval("#rust-terminal-scrollback",el=>el.value),"10000");
    step("terminal preferences: reduce scrollback with explicit consent");
    let reductionDialogs=0;
    const approveReduction=async dialog=>{
      reductionDialogs++;
      await dialog.accept();
    };
    scrollPeer.on("dialog",approveReduction);
    try {
      await scrollPeer.select("#rust-terminal-scrollback","1000");
      await scrollPeer.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).scrollback===1000);
      assert.equal(reductionDialogs,1,"Scrollback reduction must request explicit consent");
    }finally{scrollPeer.off("dialog",approveReduction);}
    await first.page.bringToFront();
    step("terminal preferences: observe live buffer eviction without layout changes");
    try {
      await waitForBufferMetrics({scrollback:1000,minBaseY:1000,maxBaseY:1000});
    }catch(error){
      console.log("Scrollback numeric diagnostics:",JSON.stringify({before:beforeShrink,after:await readBufferMetrics()}));
      throw error;
    }
    const reducedBuffer=await readBufferMetrics();
    assert.equal(reducedBuffer.baseY,1000,"xterm active buffer did not trim to the configured 1000-line scrollback");
    assert.ok(reducedBuffer.length<beforeShrink.length,"Reducing capacity did not discard retained buffer rows");
    assert.equal(first.terminalSockets.length,scrollSockets);
    step("terminal preferences: increasing capacity does not restore evicted history");
    await scrollPeer.bringToFront();
    await scrollPeer.select("#rust-terminal-scrollback","10000");
    await scrollPeer.waitForFunction(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).scrollback===10000);
    await first.page.bringToFront();
    try {
      await waitForBufferMetrics({scrollback:10000,minBaseY:1000,maxBaseY:1000});
    }catch(error){
      console.log("Scrollback numeric diagnostics:",JSON.stringify({reduced:reducedBuffer,after:await readBufferMetrics()}));
      throw error;
    }
    const increasedBuffer=await readBufferMetrics();
    assert.equal(increasedBuffer.baseY,reducedBuffer.baseY,"Increasing scrollback restored evicted history");
    assert.equal(increasedBuffer.length,reducedBuffer.length,"Increasing scrollback changed retained buffer length");
    assert.equal(first.terminalSockets.length,scrollSockets);
  }finally{
    await scrollPeer.close();
    await first.page.bringToFront();
  }
  await first.page.click('.activity-item[title="Settings"]');
  await first.page.click('[data-settings-section="general"]');
  step("Rust local language and theme preferences persist");
  await first.page.waitForSelector("#rust-pref-language",{visible:true});
  await first.page.select("#rust-pref-language","zh");
  await first.page.waitForFunction(()=>localStorage.getItem("winkterm-language")==="zh" &&
    document.querySelector("[data-rust-general-preferences] h3")?.textContent==="一般偏好設定");
  await first.page.select("#rust-pref-theme","light");
  await first.page.waitForFunction(()=>localStorage.getItem("winkterm-theme")==="light" &&
    document.documentElement.getAttribute("data-theme")==="light");
  await first.page.reload({waitUntil:"load"});
  await workspace(first.page);
  await first.page.waitForFunction(()=>document.documentElement.getAttribute("data-theme")==="light" &&
    localStorage.getItem("winkterm-language")==="zh");
  assert.deepEqual(first.legacyCalls,[]);
  step("Rust terminal appearance survives reload");
  await first.page.waitForSelector(".terminal-container .xterm",{visible:true});
  await renderedSize(18);
  assert.equal(await first.page.evaluate(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance")).fontSize),18);
  assert.deepEqual(await first.page.evaluate(()=>JSON.parse(localStorage.getItem("winkterm-rust-terminal-appearance"))),JSON.parse(savedPrefs));
  await first.ctx.close();
  step("Python contract selects legacy UI despite Rust build flags");
  const python=await contract("python");
  const old=await open(python.base,"fixture-old-token",false);
  await old.page.evaluate(()=>{
    localStorage.setItem("winkterm-rust-terminal-appearance",JSON.stringify({fontSize:24,scrollback:1000,copyOnSelection:true,copyShortcut:"terminal",confirmMultilinePaste:false}));
    window.dispatchEvent(new Event("winkterm-rust-terminal-appearance-changed"));
  });
  await old.page.waitForFunction(()=>{
    const row=document.querySelector(".terminal-container .xterm .xterm-rows");
    return row&&parseFloat(getComputedStyle(row).fontSize)===14;
  });
  await assertPython(old.page,python.state);
  assert.equal(await old.page.$("#rust-terminal-confirm-paste"),null);
  assert.equal(await old.page.evaluate(()=>localStorage.getItem("winkterm-language")),"en");
  assert.ok(python.state.requests.some(x=>x.path==="/api/settings"));
  assert.ok(python.state.requests.filter(x=>x.path==="/health").every(x=>!x.hasKey&&!x.queryKey));
  assert.ok(!python.state.requests.some(x=>x.path==="/api/auth/ws-ticket"));
  await old.ctx.close();
  step("Rust terminal ticket 404 must not fall back to permanent key");
  const denied=await contract("rust-ticket-denied");
  const deniedSession=await open(denied.base,"fixture-token");
  await workspace(deniedSession.page);
  // Require two actual denied requests, including the scheduled retry.
  for(let i=0;denied.state.requests.filter(x=>x.path==="/api/auth/ws-ticket").length<2 && i<100;i++)
    await new Promise(r=>setTimeout(r,100));
  assert.ok(denied.state.requests.filter(x=>x.path==="/api/auth/ws-ticket").length>=2);
  assert.deepEqual(deniedSession.terminalSockets,[]);
  assert.ok(!denied.state.requests.some(x=>x.method==="WS"));
  await deniedSession.ctx.close();
  for(const mode of ["unknown","failed","redirect"]){
    step("fail closed for "+mode+" health");
    const target=await contract(mode);
    const session=await open(target.base,"fixture-token");
    await blocked(session.page);
    assert.deepEqual(session.legacyCalls,[]);
    assert.ok(target.state.requests.some(x=>x.path==="/health"));
    assert.ok(target.state.requests.every(x=>x.path==="/api/auth/status"||x.path==="/health"));
    assert.ok(target.state.requests.filter(x=>x.path==="/health").every(x=>!x.hasKey&&!x.queryKey));
    target.state.mode="python";
    await retry(session.page);
    await assertPython(session.page,target.state);
    await session.ctx.close();
  }
  step("cross-tab backend change unmounts workspace and clears old access key before reload");
  const previous=await contract("python");
  const next=await contract("unknown");
  const session=await open(previous.base,"fixture-old-token");
  await workspace(session.page);
  step("cross-tab: create second browser page");
  const peer=await session.ctx.newPage();
  peer.setDefaultTimeout(15000);
  peer.setDefaultNavigationTimeout(15000);
  step("cross-tab: load same-origin static storage fixture");
  const response=await peer.goto(new URL("/backend-storage-fixture.html",web).href,{waitUntil:"domcontentloaded"});
  assert.equal(response?.status(),200);
  assert.equal(await peer.title(),"Storage fixture");
  step("cross-tab: verify old key and origin are shared");
  assert.equal(await peer.evaluate((base,key)=>localStorage.getItem("winkterm-backend-url")===base &&
    localStorage.getItem("winkterm-access-key")===key,previous.base,"fixture-old-token"),true);
  step("cross-tab: mutate backend URL via actual peer storage");
  await peer.evaluate(base=>localStorage.setItem("winkterm-backend-url",base),next.base);
  await peer.close();
  await session.page.bringToFront();
  step("cross-tab: observe unmounted workspace before retry");
  await blocked(session.page);
  assert.equal(next.state.requests.length,0,"New backend contacted before retry");
  step("cross-tab: retry with explicit navigation synchronization");
  const navigation=session.page.waitForNavigation({waitUntil:"domcontentloaded",timeout:20000});
  await Promise.all([navigation,session.page.evaluate(()=>{
    const button=[...document.querySelectorAll("button")].find(b=>b.textContent.trim()==="Retry");
    if(!button)throw new Error("Retry action missing");
    button.click();
  })]);
  step("cross-tab: verify new backend authentication and health");
  await blocked(session.page);
  await session.page.waitForFunction(()=>localStorage.getItem("winkterm-access-key")===null);
  assert.equal(await session.page.evaluate(base=>localStorage.getItem("winkterm-backend-url")===base,next.base),true);
  assert.ok(next.state.requests.some(x=>x.path==="/api/auth/status"));
  assert.ok(next.state.requests.some(x=>x.path==="/health"));
  assert.ok(next.state.requests.every(x=>!x.hasKey&&!x.queryKey));
  assert.equal(await session.page.$(".layout-container"),null);
  await session.ctx.close();
  console.log("PASS: backend-aware Rust first-run, Python contract, health fail-closed/retry and cross-tab key isolation");
}catch(error){
  // Do not print assertion values, raw URLs, headers or credentials.
  const category=error?.name==="TimeoutError"?"timeout":error?.name==="AssertionError"?"assertion":"other";
  console.error("Backend browser E2E failed at stage: "+stage+" ("+category+")");
  // These messages are constructed exclusively from fixed diagnostic tokens.
  if(category==="assertion" && /^(Clipboard operation failed: (document-not-focused|clipboard-unavailable|NotAllowedError|NotFoundError|SecurityError|AbortError|other)|Fixture selection failed: (missing-row|missing-text|zero-text-bounds)|Clipboard page not focused)$/.test(error.message))console.error(error.message);
  process.exitCode=1;
}finally{
  console.log("Backend E2E: close browser and contract servers");
  await browser.close();
  for(const server of servers){server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
}
