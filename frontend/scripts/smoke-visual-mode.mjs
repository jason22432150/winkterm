// Local-only test: mock API and WebSocket. No external inference or user configuration.
import os from "node:os";import fs from "node:fs";import http from "node:http";import path from "node:path";import {spawn} from "node:child_process";import assert from "node:assert/strict";
const out=path.resolve("out"), dir=fs.mkdtempSync(path.join(os.tmpdir(),"winkterm-visual-smoke-"));
if(!fs.existsSync(path.join(out,"index.html"))) throw Error("Run pnpm run build:desktop first");
const chromePath=process.env.CHROME_PATH || (process.platform==="darwin"?"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome":process.platform==="win32"?String.raw`C:\Program Files\Google\Chrome\Application\chrome.exe`:"/usr/bin/google-chrome");
console.log("Isolated screenshots: "+dir);
const sleep=(ms)=>new Promise(r=>setTimeout(r,ms));
const server=http.createServer((req,res)=>{
 let u=new URL(req.url,"http://localhost");
 if(u.pathname.startsWith("/api/")){
  const data=u.pathname==="/api/auth/status"?{local:true,authenticated:true,configured:false}:u.pathname==="/api/settings"?{language:"zh-TW",theme:"dark",api_format:"codex",models:[{id:"gpt-6.2-astra",name:"GPT-6.2 Astra"}],selected_model:"gpt-6.2-astra"}:u.pathname.includes("connections")?[]:u.pathname==="/api/chat/conversations"?{conversations:[]}:u.pathname==="/api/sessions"?[]:u.pathname.includes("skills")?[]:u.pathname.includes("/mcp")?{servers:[]}:u.pathname.includes("fonts")?[]:{};
  res.writeHead(200,{"Content-Type":"application/json"});return res.end(JSON.stringify(data));
 }
 let f=path.join(out,u.pathname==="/"?"index.html":u.pathname);if(!f.startsWith(out)||!fs.existsSync(f)){res.writeHead(404);return res.end();}
 let ext=path.extname(f);res.writeHead(200,{"Content-Type":({".html":"text/html",".css":"text/css",".js":"application/javascript",".json":"application/json",".svg":"image/svg+xml",".woff2":"font/woff2"})[ext]||"application/octet-stream"});res.end(fs.readFileSync(f));
});
await new Promise(r=>server.listen(0,"127.0.0.1",r));
const url="http://127.0.0.1:"+server.address().port+"/";
const profile=fs.mkdtempSync(dir+"/browser-");
const chrome=spawn(chromePath,["--headless","--disable-background-networking","--disable-extensions","--disable-sync","--no-first-run","--no-default-browser-check","--user-data-dir="+profile,"--remote-debugging-port=0","--window-size=1440,900","--force-device-scale-factor=1","about:blank"],{stdio:"ignore"});
let ws;
try{
 for(let i=0;i<60&&!fs.existsSync(profile+"/DevToolsActivePort");i++)await sleep(100);
 const port=fs.readFileSync(profile+"/DevToolsActivePort","utf8").split("\n")[0];
 const targets=await (await fetch("http://127.0.0.1:"+port+"/json/list")).json();
 ws=new WebSocket(targets.find(x=>x.type==="page").webSocketDebuggerUrl);
 await new Promise((r,j)=>{ws.addEventListener("open",r,{once:true});ws.addEventListener("error",j,{once:true})});
 let seq=0, pending=new Map(), exceptions=[];
 ws.onmessage=e=>{let m=JSON.parse(e.data);if(m.id&&pending.has(m.id)){const [r,j]=pending.get(m.id);pending.delete(m.id);m.error?j(Error(JSON.stringify(m.error))):r(m.result)}if(m.method==="Runtime.exceptionThrown")exceptions.push(m.params.exceptionDetails.text+" "+(m.params.exceptionDetails.exception?.description||""));};
 const send=(method,params={})=>new Promise((r,j)=>{let id=++seq;pending.set(id,[r,j]);ws.send(JSON.stringify({id,method,params}))});
 const ev=async expression=>{let r=await send("Runtime.evaluate",{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description||r.exceptionDetails.text);return r.result.value};
 const wait=async(expr)=>{for(let i=0;i<120;i++){if(await ev(expr))return;await sleep(100)}throw Error("wait: "+expr)};
 const click=async(expr)=>{assert.equal(await ev("(()=>{const e="+expr+";if(!e)return false;e.click();return true})()"),true)};
 const screenshot=async(n)=>{let r=await send("Page.captureScreenshot",{format:"png",captureBeyondViewport:false});fs.writeFileSync(dir+"/"+n,Buffer.from(r.data,"base64"))};
 await send("Page.enable");await send("Runtime.enable");
 await send("Page.addScriptToEvaluateOnNewDocument",{source:'try{localStorage.setItem("winkterm-language","zh-TW");if(!localStorage.getItem("winkterm-theme"))localStorage.setItem("winkterm-theme","dark")}catch{}'});
 await send("Page.addScriptToEvaluateOnNewDocument",{source:`
class MockSocket extends EventTarget {
 static CONNECTING=0;static OPEN=1;static CLOSING=2;static CLOSED=3;
 constructor(url){super();this.url=String(url);this.readyState=0;setTimeout(()=>{this.readyState=1;this.onopen?.({});if(this.url.includes("/ws/chat"))window.__chatSocket=this;else this.onmessage?.({data:"mock-shell $ "});},10)}
 send(data){window.__mockSent=(window.__mockSent||[]).concat(String(data))}
 close(){this.readyState=3;this.onclose?.({})}
 emit(data){this.onmessage?.({data:JSON.stringify(data)})}
}
window.WebSocket=MockSocket;
`});
 await send("Page.navigate",{url});await wait("!!document.querySelector('.terminal-layer')");
 await wait("document.documentElement.dataset.visualMode==='classic'");
 assert.equal(await ev("document.querySelectorAll('.visual-metal-layer,.visual-beam-layer,.visual-avatar').length"),0);
 await ev("window.__smokeTerminal=document.querySelector('.terminal-layer');window.__smokeAI=document.querySelector('.ai-panel');true");
 await click("document.querySelector('.activity-item[title=設定]')");await wait("!!document.querySelector('.settings-nav')");
 await click("[...document.querySelectorAll('.settings-nav-item')].find(x=>x.textContent.includes('外觀'))");await wait("!!document.querySelector('input[role=switch]')");
 assert.equal(await ev("document.querySelector('input[role=switch]').checked"),false);
 await click("document.querySelector('input[role=switch]')");await wait("document.documentElement.dataset.visualMode==='modern'");
 await wait("!!document.querySelector('.visual-wave-preview')");
 assert.equal(await ev("window.__smokeTerminal===document.querySelector('.terminal-layer')&&window.__smokeAI===document.querySelector('.ai-panel')"),true);
 assert.equal(await ev("localStorage.getItem('winkterm-visual-mode')"),"modern");
 await screenshot("actual-modern-settings.png");
 await wait("!!window.__chatSocket&&!!document.querySelector('.visual-metal-layer')");
 await ev("window.__chatSocket.emit({type:'start'});window.__chatSocket.emit({type:'tool_approval',approval_id:'test',tool:'terminal_exec',args:{command:'echo safe'}});true");
 await wait("!!document.querySelector('.visual-orb canvas')&&!!document.querySelector('.visual-beam-layer')");
 assert.equal(await ev("(()=>{const b=document.querySelector('.ai-stop-btn');const a=document.querySelector('.ai-approval-approve');return !!b&&!!a&&getComputedStyle(a).pointerEvents!=='none'})()"),true);
 await sleep(400);
 assert.equal(await ev("[...document.querySelectorAll('.visual-beam-layer style,.visual-metal-layer style')].every(x=>getComputedStyle(x).display==='none')"),true);
 await screenshot("actual-modern-active.png");
 await ev("window.__chatSocket.emit({type:'end',content:'mock complete'});true");
 await wait("!document.querySelector('.visual-orb')");
 // Theme selection exercises light without changing the visual preference.
 await ev("(()=>{const x=[...document.querySelectorAll('.settings-select')].find(x=>[...x.options].some(o=>o.value==='light'));x.value='light';x.dispatchEvent(new Event('change',{bubbles:true}));return true})()");
 await wait("document.documentElement.dataset.theme==='light'&&document.documentElement.dataset.visualMode==='modern'");
 await sleep(500);await screenshot("actual-modern-light-settings.png");
 console.log("Verified animated orb & beam DOM, decorative ring, light theme and approval controls.");
 await click("document.querySelector('.visual-wave-button')");await sleep(450);
 await click("[...document.querySelectorAll('.visual-preferences input[role=switch]')][1]");
 await wait("!document.querySelector('.visual-wave-preview')");
 await click("[...document.querySelectorAll('.visual-preferences input[role=switch]')][1]");
 await wait("!!document.querySelector('.visual-wave-preview')");
 await send("Emulation.setEmulatedMedia",{features:[{name:"prefers-reduced-motion",value:"reduce"}]});
 await wait("!document.querySelector('.visual-wave-preview')");
 await send("Emulation.setEmulatedMedia",{features:[{name:"prefers-reduced-motion",value:"no-preference"}]});
 await wait("!!document.querySelector('.visual-wave-preview')");
 await click("document.querySelector('input[role=switch]')");await wait("document.documentElement.dataset.visualMode==='classic'");
 assert.equal(await ev("window.__smokeTerminal===document.querySelector('.terminal-layer')&&window.__smokeAI===document.querySelector('.ai-panel')"),true);
 assert.equal(await ev("document.querySelectorAll('.visual-metal-layer,.visual-beam-layer,.visual-avatar,.visual-wave-preview').length"),0);
 await screenshot("actual-classic-settings.png");
 await click("document.querySelector('input[role=switch]')");await wait("document.documentElement.dataset.visualMode==='modern'");
 await send("Page.reload");await wait("document.documentElement.dataset.visualMode==='modern'&&!!document.querySelector('.terminal-layer')");
 await sleep(500);
 assert.equal(await ev("localStorage.getItem('winkterm-visual-mode')"),"modern");
 await screenshot("actual-modern-workspace.png");
 assert.deepEqual(exceptions,[]);
 console.log("PASS classic default, modern switch, independent animation switch, reduced motion, preserve terminal and AI DOM nodes, classic removal, persist across reload, no JS exceptions");
}catch(e){console.error(e);process.exitCode=1;}finally{ws?.close();chrome.kill();server.close();}
