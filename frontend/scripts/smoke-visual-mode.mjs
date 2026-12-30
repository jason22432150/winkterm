// Local-only test: mock API and WebSocket. No external inference or user configuration.
import os from "node:os";import fs from "node:fs";import http from "node:http";import path from "node:path";import {spawn} from "node:child_process";import assert from "node:assert/strict";
const localeSmoke=process.env.WINKTERM_LOCALE_SMOKE==="1";
const out=path.resolve("out"), dir=fs.mkdtempSync(path.join(os.tmpdir(),"winkterm-visual-smoke-"));
if(!fs.existsSync(path.join(out,"index.html"))) throw Error("Run pnpm run build:desktop first");
const chromePath=process.env.CHROME_PATH || (process.platform==="darwin"?"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome":process.platform==="win32"?String.raw`C:\Program Files\Google\Chrome\Application\chrome.exe`:"/usr/bin/google-chrome");
console.log("Isolated screenshots: "+dir);
const sleep=(ms)=>new Promise(r=>setTimeout(r,ms));
const server=http.createServer((req,res)=>{
 let u=new URL(req.url,"http://localhost");
 if(u.pathname.startsWith("/api/")){
  const data=u.pathname==="/api/auth/status"?{local:true,authenticated:true,configured:false}:u.pathname==="/api/settings"?{language:localeSmoke?"":"zh-TW",theme:"dark",api_format:"codex",models:[{id:"gpt-6.2-astra",name:"GPT-6.2 Astra"},{id:"gpt-5.5",name:"GPT-5.5",supported_reasoning_levels:["low","medium","high"]}],selected_model:"gpt-6.2-astra"}:u.pathname.includes("connections")?[]:u.pathname==="/api/chat/conversations"?{conversations:[{id:"1",title:"測試：工作區",messages:[{role:"user",content:"如何查看工作區？"},{role:"assistant",content:"這是隔離測試回覆，未使用外部模型。"}]},{id:"2",title:"測試：專案紀錄",messages:[{role:"assistant",content:"第二個對話的歷史紀錄。"}]}]}:u.pathname==="/api/sessions"?[]:u.pathname.includes("skills")?{skills:[{name:"mock-skill",description:"Isolated mock skill",enabled:true,valid:true}]}:u.pathname.includes("/mcp")?{servers:[]}:u.pathname.includes("fonts")?[]:{};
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
 await send("Page.addScriptToEvaluateOnNewDocument",{source:localeSmoke?`window.__preferredLanguages=["zh-TW"];Object.defineProperty(navigator,"languages",{get:()=>window.__preferredLanguages});`:'try{localStorage.setItem("winkterm-language","zh-TW");if(!localStorage.getItem("winkterm-theme"))localStorage.setItem("winkterm-theme","dark")}catch{}'});
 await send("Page.addScriptToEvaluateOnNewDocument",{source:`
class MockSocket extends EventTarget {
 static CONNECTING=0;static OPEN=1;static CLOSING=2;static CLOSED=3;
 constructor(url){super();this.url=String(url);this.readyState=0;setTimeout(()=>{this.readyState=1;this.onopen?.({});if(this.url.includes("/ws/chat"))window.__chatSocket=this;else this.onmessage?.({data:"mock-shell $ "});},10)}
 send(data){if(!this.url.includes("/ws/chat"))return;window.__mockSent=(window.__mockSent||[]).concat(String(data));try{const msg=JSON.parse(data);if(msg.type==="switch_model")setTimeout(()=>this.emit({type:"model_changed",model:msg.model}),0)}catch{}}
 close(){this.readyState=3;this.onclose?.({})}
 emit(data){this.onmessage?.({data:JSON.stringify(data)})}
}
window.WebSocket=MockSocket;
window.EventSource=class extends EventTarget { constructor(url){super();this.url=url;this.readyState=1}close(){this.readyState=2} };
window.__micRequests=0; window.__audioContexts=0;
if(navigator.mediaDevices) navigator.mediaDevices.getUserMedia=()=>{window.__micRequests++;return Promise.reject(Error("Test: microphone prohibited"));};
if(window.AudioContext){const OriginalAudioContext=window.AudioContext;window.AudioContext=class extends OriginalAudioContext{constructor(...args){window.__audioContexts++;super(...args)}};}
`});
 await send("Page.navigate",{url});await wait("!!document.querySelector('.terminal-layer')");
 if(localeSmoke){
  await wait("document.documentElement.lang==='zh-TW'");
  assert.equal(await ev("!!document.querySelector('.language-selector-overlay')"),false);
  assert.equal(await ev("localStorage.getItem('winkterm-language')"),null);
  // Server errors are delivered unchanged; the active locale localizes the displayed diagnostic.
  await wait("!!window.__chatSocket");
  await ev("window.__chatSocket.emit({type:'error',message:'Agent 加载失败'});true");
  await wait("document.querySelector('.ai-error')?.textContent.includes('Agent 載入失敗')");
  assert.equal(await ev("document.querySelector('.ai-error').textContent.includes('Agent 加载失败')"),false);

  await click("document.querySelector('.activity-item[title=設定]')");
  await wait("!!document.querySelector('.settings-nav')");
  await click("[...document.querySelectorAll('.settings-nav-item')].find(x=>x.textContent.includes('外觀'))");
  const selector="[...document.querySelectorAll('select')].find(x=>[...x.options].some(o=>o.value==='zh-TW'))";
  await wait(`!!(${selector})`);
  assert.equal(await ev(`(${selector}).value`),"system");
  await wait(`[...(${selector}).options].some(o=>o.value==='zh'&&o.textContent==='簡體中文')`);

  const choose=async value=>ev(`(()=>{const x=${selector};x.value=${JSON.stringify(value)};x.dispatchEvent(new Event('change',{bubbles:true}));return true})()`);
  await choose("fr");await wait("document.documentElement.lang==='fr'");
  await ev("window.__preferredLanguages=['en-US'];window.dispatchEvent(new Event('languagechange'));true");
  assert.equal(await ev("document.documentElement.lang"),"fr");
  await send("Page.reload");await wait("!!document.querySelector('.terminal-layer')&&document.documentElement.lang==='fr'");
  await click("[...document.querySelectorAll('.activity-item')].find(x=>x.title==='Paramètres')");
  await wait("!!document.querySelector('.settings-nav')");
  await click("[...document.querySelectorAll('.settings-nav-item')].find(x=>x.textContent.includes('Apparence'))");
  await wait(`!!(${selector})`);assert.equal(await ev(`(${selector}).value`),"fr");
  await choose("system");await wait("document.documentElement.lang==='zh-TW'");
  await ev("window.__preferredLanguages=['ja-JP','en-US'];window.dispatchEvent(new Event('languagechange'));true");
  await wait("document.documentElement.lang==='en'");
  assert.equal(await ev("localStorage.getItem('winkterm-language')"),"system");
  assert.deepEqual(exceptions,[]);
  console.log("System language smoke passed: fresh profile, no selector, manual override, reload, return to system and languagechange.");
 } else {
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
 // Modern card uses the real chat panel, persistent draft and live WebSocket.
 await wait("!!document.querySelector('.ai-modern-menu')");
 await wait("document.querySelectorAll('.ai-history-row').length===2");
 await click("document.querySelector('.activity-item[title=終端機]')");
 const fill=async(value)=>ev("(()=>{const x=document.querySelector('.ai-input');x.focus();Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(x,"+JSON.stringify(value)+");x.setSelectionRange(x.value.length,x.value.length);x.dispatchEvent(new Event('input',{bubbles:true}));return true})()");
 await fill("draft A");
 await click("document.querySelector('.ai-modern-menu')");
 await wait("document.querySelector('.ai-panel').dataset.chatPage==='history'");
 await sleep(350);await screenshot("actual-modern-history.png");
 await click("document.querySelectorAll('.ai-history-row')[1]");
 await wait("document.querySelector('.ai-messages').textContent.includes('第二個對話的歷史紀錄')");
 assert.equal(await ev("document.querySelector('.ai-input').value"),"");
 await fill("draft B");
 await click("document.querySelector('.ai-modern-menu')");
 await click("document.querySelector('.ai-history-new')");
 await wait("document.querySelectorAll('.ai-history-row').length===3");
 assert.equal(await ev("document.querySelector('.ai-input').value"),"");
 await fill("draft deleted");
 await click("document.querySelector('.ai-modern-menu')");
 await click("document.querySelector('.ai-history-list li:last-child .ai-history-action[aria-label=刪除對話]')");
 await wait("document.querySelectorAll('.ai-history-row').length===2");
 await click("document.querySelectorAll('.ai-history-row')[0]");
 await wait("document.querySelector('.ai-messages').textContent.includes('隔離測試回覆')");
 assert.equal(await ev("document.querySelector('.ai-input').value"),"draft A");
 await sleep(350);await screenshot("actual-modern-chat.png");
 await fill("@mock");
 await wait("!!document.querySelector('.ai-skill-mention-item')");
 await ev("document.querySelector('.ai-input').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));true");
 await wait("document.querySelector('.ai-input').value==='@mock-skill '");
 await fill("中文");
 await ev("(()=>{const x=document.querySelector('.ai-input');x.dispatchEvent(new CompositionEvent('compositionstart',{bubbles:true,data:'中文'}));x.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',isComposing:true,bubbles:true,cancelable:true}));return true})()");
 assert.equal(await ev("document.querySelector('.ai-input').value"),"中文");
 await ev("document.querySelector('.ai-input').dispatchEvent(new CompositionEvent('compositionend',{bubbles:true,data:'中文'}));true");
 await send("Input.dispatchKeyEvent",{type:"keyDown",key:"Enter",code:"Enter",windowsVirtualKeyCode:13,modifiers:8,text:"\r"});
 await send("Input.dispatchKeyEvent",{type:"keyUp",key:"Enter",code:"Enter",windowsVirtualKeyCode:13,modifiers:8});
 await wait("document.querySelector('.ai-input').value.includes(String.fromCharCode(10))");
 await click("document.querySelector('.ai-mode-selector .ai-mode-btn')");
 await wait("document.activeElement?.matches('.ai-mode-option')");
 await ev("document.querySelector('.ai-mode-dropdown .ai-mode-option:last-child').focus();true");
 assert.equal(await ev("document.activeElement===document.querySelector('.ai-mode-dropdown .ai-mode-option:last-child')"),true);
 await send("Input.dispatchKeyEvent",{type:"keyDown",key:" ",code:"Space",windowsVirtualKeyCode:32});
 await send("Input.dispatchKeyEvent",{type:"keyUp",key:" ",code:"Space",windowsVirtualKeyCode:32});
 await wait("window.__mockSent.some(x=>JSON.parse(x).type==='switch_mode'&&JSON.parse(x).mode==='ask')");
 await ev("window.__chatSocket.emit({type:'mode_changed',mode:'ask'});true");
 await wait("document.querySelector('.ai-mode-btn-text').textContent==='確認'");
 await click("document.querySelector('.ai-model-selector .ai-mode-btn')");
 await wait("document.activeElement?.matches('.ai-model-selector .ai-mode-option')");
 await ev("document.querySelector('.ai-model-selector .ai-mode-option:last-child').focus();true");
 await send("Input.dispatchKeyEvent",{type:"keyDown",key:" ",code:"Space",windowsVirtualKeyCode:32});
 await send("Input.dispatchKeyEvent",{type:"keyUp",key:" ",code:"Space",windowsVirtualKeyCode:32});
 await wait("document.querySelector('.ai-model-selector .ai-mode-btn-text').textContent==='GPT-5.5'");
 await click("document.querySelector('.ai-effort-selector .ai-mode-btn')");
 await wait("document.activeElement?.matches('.ai-effort-selector .ai-mode-option')");
 await ev("document.querySelector('.ai-effort-selector .ai-mode-option:last-child').focus();true");
 await send("Input.dispatchKeyEvent",{type:"keyDown",key:" ",code:"Space",windowsVirtualKeyCode:32});
 await send("Input.dispatchKeyEvent",{type:"keyUp",key:" ",code:"Space",windowsVirtualKeyCode:32});
 await wait("document.querySelector('.ai-effort-selector .ai-mode-btn-text').textContent.includes('高')");
 await click("document.querySelector('.activity-item[title=設定]')");
 await wait("!!document.querySelector('.settings-nav')");
 await click("[...document.querySelectorAll('.settings-nav-item')].find(x=>x.textContent.includes('外觀'))");
 await ev("(()=>{const x=document.querySelector('.ai-input');Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(x,'mock draft');x.dispatchEvent(new Event('input',{bubbles:true}));return true})()");
 await wait("document.querySelector('.ai-input').value==='mock draft'");
 await click("document.querySelector('.ai-modern-menu')");
 await wait("document.querySelector('.ai-panel').dataset.chatPage==='history'");
 assert.equal(await ev("document.querySelector('.ai-chat-page').inert&&!document.querySelector('.ai-history-page').inert"),true);
 await ev("document.querySelector('.ai-modern-menu').focus();true");
 await send("Input.dispatchKeyEvent",{type:"keyDown",key:"Escape",code:"Escape",windowsVirtualKeyCode:27});
 await send("Input.dispatchKeyEvent",{type:"keyUp",key:"Escape",code:"Escape",windowsVirtualKeyCode:27});
 await wait("document.querySelector('.ai-panel').dataset.chatPage==='chat'");
 assert.equal(await ev("document.querySelector('.ai-input').value"),"mock draft");
 await ev("window.__chatSocket.readyState=3;true");
 await click("document.querySelector('.ai-send-btn')");
 await wait("!!document.querySelector('.ai-error')");
 assert.equal(await ev("document.querySelector('.ai-input').value"),"mock draft");
 assert.equal(await ev("!!document.querySelector('.ai-send-dissolve')"),false);
 await ev("window.__chatSocket.readyState=1;true");
 await click("document.querySelector('.ai-send-btn')");
 await wait("window.__mockSent.some(x=>{try{return JSON.parse(x).content==='mock draft'}catch{return false}})");
 assert.equal(await ev("document.querySelector('.ai-input').value"),"");
 await wait("!!document.querySelector('.ai-send-dissolve')");
 assert.equal(await ev("document.querySelector('.ai-send-dissolve').textContent"),"");
 await ev("window.__chatSocket.emit({type:'start',conv_id:window.__mockSent.map(x=>JSON.parse(x)).findLast(x=>x.type==='chat').conv_id});true");
 await wait("!!document.querySelector('.ai-composer-beam canvas')");
 assert.equal(await ev("window.__micRequests+window.__audioContexts"),0);
 assert.equal(await ev("!document.querySelector('.ai-voice-beam')"),true);
 await fill("queued mock message");
 await ev("document.querySelector('.ai-input').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));true");
 await wait("document.querySelector('.ai-queue-text')?.textContent==='queued mock message'");
 await click("document.querySelector('.ai-queue-remove')");
 await wait("!document.querySelector('.ai-queue')");

 await click("document.querySelector('.ai-modern-menu')");
 await wait("document.querySelector('.ai-panel').dataset.chatPage==='history'");
 assert.equal(await ev("document.querySelector('.ai-history-new').disabled"),true);

 await ev("document.querySelector('.ai-history-row[aria-current=true]').focus();true");
 await ev("window.__chatSocket.emit({type:'start'});window.__chatSocket.emit({type:'tool_approval',approval_id:'test',tool:'terminal_exec',args:{command:'echo safe'}});true");
 await wait("!!document.querySelector('.visual-orb canvas')&&!!document.querySelector('.visual-beam-layer')");
 await wait("document.querySelector('.ai-panel').dataset.chatPage==='chat'");
 await wait("document.activeElement===document.querySelector('.ai-approval')");
 assert.equal(await ev("(()=>{const b=document.querySelector('.ai-stop-btn');const a=document.querySelector('.ai-approval-approve');return !!b&&!!a&&getComputedStyle(a).pointerEvents!=='none'})()"),true);
 await sleep(400);
 assert.equal(await ev("[...document.querySelectorAll('.visual-beam-layer style,.visual-metal-layer style')].every(x=>getComputedStyle(x).display==='none')"),true);
 await screenshot("actual-modern-active.png");
 await click("document.querySelector('.ai-approval-deny')");
 await wait("window.__mockSent.some(x=>JSON.parse(x).type==='tool_decision'&&JSON.parse(x).approved===false)");
 await click("document.querySelector('.ai-stop-btn')");
 await wait("window.__mockSent.some(x=>JSON.parse(x).type==='stop')");
 await ev("window.__chatSocket.emit({type:'token',content:'Mock reply'});true");
 await wait("document.querySelector('.ai-messages').textContent.includes('Mock reply')");
 await ev("window.__chatSocket.emit({type:'end',content:'mock complete'});true");
 await wait("!document.querySelector('.visual-orb')");
 // Theme selection exercises light without changing the visual preference.
 await ev("(()=>{const x=[...document.querySelectorAll('.settings-select')].find(x=>[...x.options].some(o=>o.value==='light'));x.value='light';x.dispatchEvent(new Event('change',{bubbles:true}));return true})()");
 await wait("document.documentElement.dataset.theme==='light'&&document.documentElement.dataset.visualMode==='modern'");
 await sleep(500);await screenshot("actual-modern-light-settings.png");
 await click("document.querySelector('.activity-item[title=終端機]')");
 await click("document.querySelector('.ai-modern-menu')");
 await sleep(350);
 assert.equal(await ev("(()=>{const b=document.querySelector('.ai-history-new').getBoundingClientRect();const h=document.querySelector('.ai-header').getBoundingClientRect();return b.top>=h.bottom+8})()"),true);
 await screenshot("actual-modern-light-history.png");
 await click("document.querySelector('.ai-modern-menu')");
 await sleep(350);await screenshot("actual-modern-light-chat.png");
 await click("document.querySelector('.activity-item[title=設定]')");
 await wait("!!document.querySelector('.settings-nav')");
 await click("[...document.querySelectorAll('.settings-nav-item')].find(x=>x.textContent.includes('外觀'))");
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
 // At the supported narrow sidebar width, selectors and context popup stay in bounds.
 await ev("localStorage.setItem('winkterm-ai-width','240');true");
 await send("Page.reload");
 await wait("document.querySelector('.ai-panel')?.getBoundingClientRect().width<=245&&!!document.querySelector('.ai-model-selector .ai-mode-btn')&&!document.querySelector('.ai-model-selector .ai-mode-btn').disabled");
 await click("document.querySelector('.ai-model-selector .ai-mode-btn')");
 await wait("!!document.querySelector('.ai-model-selector .ai-mode-dropdown')");
 await sleep(250);
 assert.equal(await ev("(()=>{const d=document.querySelector('.ai-model-selector .ai-mode-dropdown').getBoundingClientRect();const p=document.querySelector('.ai-panel').getBoundingClientRect();return d.left>=p.left&&d.right<=p.right+1})()"),true);
 await screenshot("actual-modern-narrow-models.png");
 assert.deepEqual(exceptions,[]);
 console.log("PASS classic default, modern switch, independent animation switch, reduced motion, preserve terminal and AI DOM nodes, classic removal, persist across reload, no JS exceptions");
 }
}catch(e){console.error(e);process.exitCode=1; }
finally{ws?.close();chrome.kill();server.close();}
