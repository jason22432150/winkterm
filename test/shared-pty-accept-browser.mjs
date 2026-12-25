import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {mkdtemp,mkdir,rm} from "node:fs/promises";
import {createServer} from "node:http";
import {createRequire} from "node:module";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {randomBytes} from "node:crypto";
const require=createRequire(new URL("../scripts/package.json",import.meta.url));
const puppeteer=require("puppeteer-core");
const root=await mkdtemp(join(tmpdir(),"winkterm-shared-browser-"));
const db=join(root,"data"),cwd=join(root,"specific-cwd");
await mkdir(db);await mkdir(cwd);
const key=randomBytes(32).toString("hex"), sentinel=randomBytes(16).toString("hex"), model="shared-fixture";
let calls=[],offerCount=0;
const mock=createServer(async(req,res)=>{
  if(req.url!=="/v1/chat/completions"||req.method!=="POST"||req.headers.authorization){res.writeHead(400);res.end();return;}
  let raw="";for await(const c of req)raw+=c;
  const body=JSON.parse(raw);calls.push(body);
  const reply=JSON.stringify({actions:["cwd"]});
  res.writeHead(200,{"Content-Type":"text/event-stream"});
  res.end("data: "+JSON.stringify({id:"fixture",object:"chat.completion.chunk",choices:[{index:0,delta:{content:reply},finish_reason:null}]})+"\n\ndata: "+JSON.stringify({id:"fixture",choices:[{index:0,delta:{},finish_reason:"stop"}]})+"\n\ndata: [DONE]\n\n");
});
await new Promise((ok,fail)=>{mock.once("error",fail);mock.listen(0,"127.0.0.1",ok)});
const mockBase="http://127.0.0.1:"+mock.address().port+"/v1";
const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith("WINKTERM_")&&!["OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEX_HOME","CURSOR_API_KEY"].includes(k)));
Object.assign(env,{HOME:root,SHELL:"/bin/bash",WINKTERM_DESKTOP_READY:"1",WINKTERM_STATIC_DIR:resolve(process.argv[3]),WINKTERM_BIND:"127.0.0.1:0",WINKTERM_DB_PATH:join(db,"db.sqlite"),WINKTERM_WEB_ACCESS_KEY:key,WINKTERM_DESKTOP_OPERATOR_HOME:root});
const child=spawn(resolve(process.argv[2]),[],{cwd:root,env,stdio:["ignore","pipe","ignore"]});
let browser;
try{
 const origin=await new Promise((ok,fail)=>{
   let buffer="";const timer=setTimeout(()=>fail(Error("sidecar readiness timeout")),15000);
   child.once("exit",()=>{clearTimeout(timer);fail(Error("sidecar exited"))});
   child.stdout.on("data",chunk=>{buffer+=chunk.toString();if(buffer.includes("\n")){clearTimeout(timer);const v=JSON.parse(buffer.split("\n")[0]);ok(v.origin)}});
 });
 assert.match(origin,/^http:\/\/127\.0\.0\.1:\d+$/);
 const api=async(path,method="GET",body)=>{const r=await fetch(origin+path,{method,headers:{"Content-Type":"application/json","X-Access-Key":key},body:body===undefined?undefined:JSON.stringify(body)});assert.equal(r.status,200,path);return r.json()};
 const registry=await api("/api/desktop-ai/models");
 await api("/api/desktop-ai/models","POST",{revision:registry.revision,provider:"openai",model,base_url:mockBase,default:true,secret_action:"retain",api_key:null});
 browser=await puppeteer.launch({executablePath:process.env.CHROME_PATH||"/usr/bin/chromium",headless:true,args:["--no-sandbox","--disable-dev-shm-usage"],defaultViewport:{width:1600,height:1000}});
 const page=await browser.newPage();page.setDefaultTimeout(20000);
 page.on("request",req=>{if(new URL(req.url()).pathname.endsWith("/offer"))offerCount++});
 await page.goto(origin,{waitUntil:"domcontentloaded"});
 const login=await page.waitForSelector('input[type="password"]',{visible:true});await login.type(key);await login.press("Enter");
 const english=await page.waitForFunction(()=>[...document.querySelectorAll(".language-selector-option")].find(b=>b.textContent.includes("English")));await english.asElement().click();
 await page.waitForSelector(".terminal-container .xterm",{visible:true});
 const term=await page.waitForSelector(".terminal-container .xterm .xterm-helper-textarea");
 const userType=async(s)=>{await term.focus();await page.keyboard.type(s);await page.keyboard.press("Enter")};
 const hasLine=async(s)=>page.waitForFunction(x=>[...document.querySelectorAll(".terminal-container .xterm-rows > div")].some(r=>r.textContent.includes(x)),{},s);
 await userType("cd '"+cwd+"'; printf '\\n"+sentinel+"\\n'");await hasLine(sentinel);
 const panel="[data-shared-pty-panel]";
 async function button(label){const b=await page.waitForFunction((p,s)=>[...document.querySelectorAll(p+" button")].find(x=>x.textContent.includes(s)&&!x.disabled),{},panel,label);await b.asElement().click();}
 await page.waitForSelector(panel,{visible:true});
 await button("Shared terminal");
 const opened=page.waitForResponse(r=>new URL(r.url()).pathname==="/api/shared-pty/open"&&r.request().method()==="POST");
 await button("Prepare shared actions");
 const ticket=await(await opened).json();
 // Test-only obtain the inspectable helper text from the actual UI. Paste
 // through xterm's ordinary clipboard path (explicit multiline approval).
 const cmd=await page.$eval(panel+" pre",e=>e.textContent);
 assert(!cmd.includes(ticket.token));
 await term.focus();await page.evaluate(s=>{const t=document.querySelector(".terminal-container .xterm .xterm-helper-textarea"),d=new DataTransfer();d.setData("text/plain",s);t.dispatchEvent(new ClipboardEvent("paste",{clipboardData:d,bubbles:true,cancelable:true}));},cmd);
 const confirm=await page.waitForSelector(".wink-confirm-dialog[open]",{timeout:3000}).catch(()=>null);
 if(confirm){await page.click(".wink-confirm-dialog .wink-confirm-accept");await page.waitForSelector(".wink-confirm-dialog",{hidden:true})}
 await term.focus();await page.keyboard.press("Enter");
 await page.waitForFunction(()=>[...document.querySelectorAll(".terminal-container .xterm-rows > div")].some(r=>r.textContent.trim()==="WinkTerm one-time token (hidden):"));
 await userType(ticket.token);
 await page.waitForFunction(p=>document.querySelector(p)?.textContent.includes("Same terminal is ready"),{},panel);
 const input=await page.waitForSelector(panel+' input[aria-label="Diagnostic question"]',{visible:true});await input.type("Check current directory");
 await button("Ask for a plan");
 await page.waitForFunction(p=>document.querySelector(p)?.textContent.includes("Waiting for approval"),{},panel);
 assert.equal(offerCount,0,"No offer before user approval");
 assert(calls.length>0);
 assert(!JSON.stringify(calls).includes(sentinel),"Raw terminal transcript leaked");
 assert(!JSON.stringify(calls).includes(ticket.token),"Capability leaked to model");
 assert(!JSON.stringify(calls).includes(cwd),"Working directory sent before review");
 await button("Approve in this terminal");
 await page.waitForFunction((p,c)=>document.querySelector(p+" textarea")?.value.includes(c),{},panel,cwd);
 assert.equal(offerCount,1);
 console.log("PASS: real production React + scoped Rust WS + actual PTY + mock provider; explicit confirmation; result review; no implicit transcript/capability sharing");
}finally{
 if(browser)await browser.close();
 child.kill();
 await new Promise(ok=>{if(child.exitCode!==null)ok();else child.once("exit",ok)});
 await new Promise(ok=>mock.close(ok));
 await rm(root,{recursive:true,force:true});
}
