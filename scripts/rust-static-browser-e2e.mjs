// Real production static export, first-run login, original xterm UI and scoped tickets.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { randomBytes } from "node:crypto";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createServer } from "node:net";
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
  const requests=[];
  page.on("request",request=>{const u=new URL(request.url());if(u.protocol==="http:"||u.protocol==="https:")requests.push({origin:u.origin,path:u.pathname})});
  const sockets=[]; const cdp=await page.createCDPSession();
  await cdp.send("Network.enable");
  cdp.on("Network.webSocketCreated",({url})=>{
    const u=new URL(url);if(u.pathname.startsWith("/ws/terminal/"))sockets.push({host:u.host,ticket:u.searchParams.has("ticket"),key:u.searchParams.has("key")});
  });
  await page.goto(origin,{waitUntil:"domcontentloaded"});
  const login=await page.waitForSelector('input[type="password"]',{visible:true});
  await login.type(key); await login.press("Enter");
  await page.waitForSelector(".language-selector-overlay",{visible:true});
  const english=await page.waitForFunction(()=>[...document.querySelectorAll(".language-selector-option")].find(b=>b.textContent.includes("English")));
  await english.asElement().click();
  await page.waitForSelector(".terminal-container .xterm",{visible:true});
  for(let i=0;!sockets.length&&i<100;i++)await new Promise(r=>setTimeout(r,100));
  assert.ok(sockets.length>0,"Rust terminal connected");
  assert.ok(sockets.every(s=>s.host===new URL(origin).host&&s.ticket&&!s.key),"Only scoped same-origin ticket");
  const term=await page.waitForSelector(".terminal-container .xterm .xterm-helper-textarea");
  await page.click(".terminal-container .xterm");await term.focus();
  await page.keyboard.type("printf '%s\\n' WINKTERM_STATIC_BROWSER_OK");await page.keyboard.press("Enter");
  await page.waitForFunction(()=>[...document.querySelectorAll(".terminal-container .xterm-rows > div")].some(r=>r.textContent.trim()==="WINKTERM_STATIC_BROWSER_OK"));
  const sessions=await fetch(origin+"/api/sessions",{headers:{"X-Access-Key":key}});
  assert.equal(sessions.status,200);assert.ok((await sessions.json()).sessions?.length>0,"Server session inventory");
  // Opt-in live Rust inventory uses a single header-authenticated stream,
  // never a permanent URL key or the legacy Python polling endpoint.
  await page.click('.activity-item[title="Settings"]');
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
  assert.ok(requests.every(r=>r.origin===origin),"No external HTTP requests");
  assert.ok(!requests.some(r=>/^\/api\/(settings(?:\/|$)|app\/update\/|ssh\/connections(?:\/|$)|sessions\/stream$|codex\/|agent(?:\/|$))/.test(r.path)),"No Python-only fallback");
  console.log("Real browser: Rust sign-in, language UI, xterm shared PTY, scoped same-origin WebSocket, isolated command and live session inventory passed");
} finally {
  if(browser)await browser.close();
  if(desktop)child.stdin.end();else child.kill("SIGTERM");
  await new Promise((ok,fail)=>{
    if(child.exitCode!==null||child.signalCode!==null)return ok();
    const deadline=setTimeout(()=>{child.kill("SIGKILL");desktop?fail(new Error("Desktop cleanup timed out")):ok()},desktop?9000:3000);
    child.once("exit",()=>{clearTimeout(deadline);ok()});
  });
  if(desktop)assert.equal(child.exitCode,0,"Desktop child failed graceful shutdown");
  await rm(root,{recursive:true,force:true});
}
