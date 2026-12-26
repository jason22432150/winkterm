import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {mkdtemp,mkdir,rm,stat} from "node:fs/promises";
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
const newDir=join(cwd,"approved-dir");
const exists=async(path)=>{try{await stat(path);return true}catch(e){if(e.code==="ENOENT")return false;throw e;}};
const key=randomBytes(32).toString("hex"), sentinel=randomBytes(16).toString("hex"), model="shared-fixture";
let calls=[],offerCount=0;
const mock=createServer(async(req,res)=>{
  if(req.url!=="/v1/chat/completions"||req.method!=="POST"||req.headers.authorization){res.writeHead(400);res.end();return;}
  let raw="";for await(const c of req)raw+=c;
  const body=JSON.parse(raw);calls.push(body);
  const question=body.messages?.at(-1)?.content||"";
  const reply=question.includes("Analyze this user-reviewed excerpt")?"Reviewed excerpt received.":JSON.stringify({actions:[question.includes("Create approved-dir")?"mkdir:approved-dir":"cwd"]});
  res.writeHead(200,{"Content-Type":"text/event-stream"});
  res.end("data: "+JSON.stringify({id:"fixture",object:"chat.completion.chunk",choices:[{index:0,delta:{content:reply},finish_reason:null}]})+"\n\ndata: "+JSON.stringify({id:"fixture",choices:[{index:0,delta:{},finish_reason:"stop"}]})+"\n\ndata: [DONE]\n\n");
});
await new Promise((ok,fail)=>{mock.once("error",fail);mock.listen(0,"127.0.0.1",ok)});
const mockBase="http://127.0.0.1:"+mock.address().port+"/v1";
const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith("WINKTERM_")&&!["OPENAI_API_KEY","ANTHROPIC_API_KEY","CODEX_HOME","CURSOR_API_KEY"].includes(k)));
Object.assign(env,{HOME:root,SHELL:"/bin/bash",WINKTERM_DESKTOP_READY:"1",WINKTERM_STATIC_DIR:resolve(process.argv[3]),WINKTERM_BIND:"127.0.0.1:0",WINKTERM_DB_PATH:join(db,"db.sqlite"),WINKTERM_WEB_ACCESS_KEY:key,WINKTERM_DESKTOP_OPERATOR_HOME:root});
const child=spawn(resolve(process.argv[2]),[],{cwd:root,env,stdio:["pipe","pipe","ignore"]});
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
 async function pair(){
 console.log("Shared PTY: requesting pairing");
 const opened=page.waitForResponse(r=>new URL(r.url()).pathname==="/api/shared-pty/open"&&r.request().method()==="POST");
 await button("Prepare shared actions");
 const ticket=await(await opened).json();
 console.log("Shared PTY: pairing ticket received");
 // Test-only obtain the inspectable helper text from the actual UI. Paste
 // through xterm's ordinary clipboard path (explicit multiline approval).
 const cmd=await page.$eval(panel+" pre",e=>e.textContent);
 assert(!cmd.includes(ticket.token));
 assert(cmd.length<=768&&!cmd.includes("\n"));
 assert(await page.$eval(panel,e=>[...e.querySelectorAll("button")].find(b=>b.textContent.includes("Copy one-time token")).disabled));
 console.log("Shared PTY: pasting helper into selected terminal");
 await term.focus();await page.evaluate(s=>{const t=document.querySelector(".terminal-container .xterm .xterm-helper-textarea"),d=new DataTransfer();d.setData("text/plain",s);t.dispatchEvent(new ClipboardEvent("paste",{clipboardData:d,bubbles:true,cancelable:true}));},cmd);
 const confirm=await page.waitForSelector(".wink-confirm-dialog[open]",{timeout:3000}).catch(()=>null);
 if(confirm){await page.click(".wink-confirm-dialog .wink-confirm-accept");await page.waitForSelector(".wink-confirm-dialog",{hidden:true})}
 await term.focus();await page.keyboard.press("Enter");
 console.log("Shared PTY: waiting for hidden token prompt");
 await page.waitForFunction(()=>[...document.querySelectorAll(".terminal-container .xterm-rows > div")].map(r=>r.textContent.trim()).filter(Boolean).at(-1)==="WinkTerm one-time token (hidden):");
 console.log("Shared PTY: hidden token prompt visible");
 await page.waitForFunction(p=>[...document.querySelectorAll(p+" button")].some(b=>b.textContent.includes("Copy one-time token")&&!b.disabled),{},panel);
 console.log("Shared PTY: token input enabled");
 await userType(ticket.token);
 await page.waitForFunction(p=>document.querySelector(p)?.textContent.includes("Same terminal is ready"),{},panel);
 console.log("Shared PTY: same terminal ready");
 return ticket;
 }
 async function plan(question){
 const input=await page.waitForSelector(panel+' input[aria-label="Diagnostic question"]',{visible:true});await input.click({clickCount:3});await input.press("Backspace");await input.type(question);
 await button("Ask for a plan");
 }
 const ticket=await pair();
 await plan("Check current directory");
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
 await page.waitForFunction(p=>document.querySelector(p)?.textContent.includes("Finished. Review the result before sharing."),{},panel);
 const previousCalls=calls.length;
 assert.equal(previousCalls,1);
 assert(!JSON.stringify(calls).includes(cwd),"Result leaked without review");
 await button("Send reviewed excerpt");
 await page.waitForFunction(p=>document.querySelector(p)?.textContent.includes("Reviewed excerpt received."),{},panel);
 assert.equal(calls.length,previousCalls+1,"Exactly one reviewed excerpt");
 const reviewed=JSON.stringify(calls.at(-1));
 assert(reviewed.includes(cwd),"Reviewed diagnostic missing");
 assert(!reviewed.includes(sentinel)&&!reviewed.includes(ticket.token),"Unreviewed terminal data or capability leaked");
 console.log("PASS: explicit result review sends exactly one bounded diagnostic only to the selected mock provider");
 const next=await pair();
 assert.notEqual(next.id,ticket.id);assert.notEqual(next.token,ticket.token);
 const auto=await page.waitForSelector(panel+' input[type=checkbox]',{visible:true});
 await auto.click();
 assert.equal(await auto.evaluate(e=>e.checked),true,"Opt in to one automatic read-only batch");
 assert.equal(await exists(newDir),false);
 await plan("Create approved-dir in this working directory");
 await page.waitForFunction(p=>[...document.querySelectorAll(p+" button")].some(b=>b.textContent==="Approve in this terminal")&&[...document.querySelectorAll(p+" pre")].some(v=>v.textContent==="mkdir approved-dir"),{},panel);
 assert.equal(offerCount,1,"Modification must not dispatch in automatic mode");
 assert.equal(await exists(newDir),false,"Directory appeared before exact approval");
 assert.equal(calls.length,previousCalls+2,"Fresh plan dispatched exactly once");
 const fresh=JSON.stringify(calls.at(-1));
 assert(!fresh.includes(cwd)&&!fresh.includes(sentinel)&&!fresh.includes(ticket.token)&&!fresh.includes(next.token),"Fresh plan inherited unrelated context or capabilities");
 await button("Approve in this terminal");
 await page.waitForFunction(p=>document.querySelector(p+" textarea")?.value.includes("approved-dir"),{},panel);
 assert.equal(offerCount,2);
 assert((await stat(newDir)).isDirectory(),"Approved mkdir did not run in original user's cwd");
 assert.equal(await exists(join(root,"approved-dir")),false,"mkdir ran in sidecar cwd instead of active terminal cwd");
 console.log("PASS: fresh pairing, explicit exact mkdir approval despite automatic diagnostic grant, original cwd filesystem result, no implicit context reuse");
 // Switch to another real PTY. The earlier result and grant must disappear,
 // rather than being silently rebound to the new visible tab.
 await page.waitForFunction(p=>document.querySelector(p)?.textContent.includes("Finished. Review the result before sharing."),{},panel);
 const oldTarget=await page.$eval(panel+" select",e=>e.value);
 await page.click('.tab-add[title="New Terminal"]');
 const local=await page.waitForFunction(()=>[...document.querySelectorAll(".dropdown-item")].find(e=>e.textContent.includes("Local Terminal")));
 await local.asElement().click();
 await page.waitForFunction((p,old)=>{const e=document.querySelector(p+" select");return e?.value&&e.value!==old&&!document.querySelector(p+" textarea")}, {},panel,oldTarget);
 assert.equal(offerCount,2);
 assert.equal(calls.length,previousCalls+2);
 console.log("PASS: switching to a second real PTY clears the first tab's reviewed result and grants without sending more model or tool requests");
}finally{
 if(browser)await browser.close();
 child.kill();
 await new Promise(ok=>{if(child.exitCode!==null)ok();else child.once("exit",ok)});
 await new Promise(ok=>mock.close(ok));
 await rm(root,{recursive:true,force:true});
}
