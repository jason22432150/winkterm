import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import puppeteer from "puppeteer-core";

const web = "http://127.0.0.1:3000/";
const api = "http://127.0.0.1:8001";
const admin = process.env.E2E_ADMIN_TOKEN;
const owner = process.env.E2E_OPERATOR_TOKEN;
const sshPassword = process.env.WINKTERM_SSH_E2E_PASSWORD;
const fingerprint = process.env.WINKTERM_SSH_E2E_FINGERPRINT;
const fixture = process.env.E2E_VNC_FIXTURE;
const desktopMode = process.env.E2E_VNC_DESKTOP === "1";
const vncPassword = process.env.E2E_VNC_PASSWORD;
const label = desktopMode ? "VNC real desktop fixture" : "VNC browser fixture";
if (desktopMode) assert.ok(vncPassword && vncPassword.length === 8, "Missing disposable desktop password");
const port = Number(process.env.E2E_VNC_PORT);
assert.ok(admin && owner && sshPassword && fingerprint && fixture && process.env.CHROME_PATH);
assert.ok(port >= 5900 && port <= 5999);
const timeout = 30000;
const panel = 'section[aria-label="Rust SSH 測試面板"]';
const view = '[data-rust-vnc="true"]';
let stage = "seed";
function step(label) { stage = label; console.log("VNC E2E: " + label); }
async function apiCall(token, path, body, expected = 200) {
  const res = await fetch(api + path, {
    method:"POST", headers:{"X-Access-Key":token,"Content-Type":"application/json"},
    body:JSON.stringify(body), redirect:"error",
  });
  assert.equal(res.status, expected, "Fixture API request failed: " + path);
  return res.json();
}
const host = {host:"127.0.0.1", port:23222};
const probe = await apiCall(admin, "/api/ssh/host-key/probe", host);
assert.equal(probe.fingerprint_sha256, fingerprint);
await apiCall(admin, "/api/ssh/host-key/trust", {...host, expected_fingerprint_sha256:fingerprint});
const credential = (await apiCall(owner, "/api/ssh/credentials", {...host, label,
  username:"winktermtest", auth_type:"password", password:sshPassword}, 201)).credential.id;
const browser = await puppeteer.launch({executablePath:process.env.CHROME_PATH, headless:true,
  args:["--no-sandbox","--disable-dev-shm-usage"], defaultViewport:{width:1500,height:1000}});
const context = await browser.createBrowserContext();
const page = await context.newPage();
page.setDefaultTimeout(timeout);
const seen = [];
const tickets = new Set();
let repeated = false;
const cdp = await page.createCDPSession();
await cdp.send("Network.enable");
cdp.on("Network.webSocketCreated", ({url}) => {
  const u = new URL(url);
  if (!u.pathname.startsWith("/ws/vnc/")) return;
  const ticket = u.searchParams.get("ticket");
  if (tickets.has(ticket)) repeated = true;
  tickets.add(ticket);
  seen.push({origin:u.origin, scope:u.pathname.startsWith("/ws/vnc/vnc-"),
    keys:[...u.searchParams.keys()].sort().join(","), idMatches:u.searchParams.get("credential_id")===credential,
    portMatches:u.searchParams.get("port")===String(port),
    ticketValid:/^[0-9a-f-]{36}$/.test(ticket || ""), leaked:url.includes(owner) || url.includes(sshPassword) ||
      (desktopMode && url.includes(vncPassword))});
});
async function waitEvent(kind, connection, predicate = () => true) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    let events = [];
    try { events = readFileSync(fixture + "/rfb-events.jsonl", "utf8").trim().split("\n")
      .filter(Boolean).map(line => JSON.parse(line)); } catch {}
    if (events.some(e => e.kind === kind && e.connection === connection && predicate(e))) return;
    await new Promise(r => setTimeout(r, 100));
  }
  throw Error("Missing fixture event: " + kind + " #" + connection);
}
async function button(selector, label) {
  const handle = await page.waitForFunction((sel, text) => [...document.querySelectorAll(sel+" button")]
    .find(b => b.textContent.trim()===text && !b.disabled), {}, selector, label);
  const el = handle.asElement();
  assert.ok(el, "Expected enabled action");
  await el.evaluate(node => node.scrollIntoView({block:"center", inline:"nearest"}));
  await el.click();
  await handle.dispose();
}
async function openTab() {
  step("open SSH activity");
  const activity = '.activity-item[title="SSH / File Transfer"]';
  await page.waitForSelector(activity, {visible:true});
  await page.click(activity);
  await page.waitForSelector(panel, {visible:true});
  step("load current owner's saved credentials");
  const listing = page.waitForResponse(r => r.url() === api+"/api/ssh/credentials" && r.request().method()==="GET");
  await button(panel, "重新整理我的憑證");
  const listed = await listing;
  assert.equal(listed.status(), 200);
  assert.ok((await listed.json()).credentials.some(item => item.id === credential), "Expected fixture credential missing");
  step("select exact saved credential");
  const selected = await page.waitForFunction((sel, name) => [...document.querySelectorAll(sel+" li")]
    .find(li => li.textContent.includes(name))?.querySelector("button:not([disabled])"), {}, panel, label);
  await selected.asElement().click();
  await selected.dispose();
  await page.waitForFunction((sel, name) => document.querySelector(sel)?.textContent.includes("已選取：" + name), {}, panel, label);
  step("probe pinned SSH host");
  const probing = page.waitForResponse(r => r.url()===api+"/api/ssh/host-key/probe" && r.request().method()==="POST");
  await button(panel, "檢查 SSH 主機指紋");
  const probed = await probing;
  assert.equal(probed.status(),200);
  const observed = await probed.json();
  assert.equal(observed.trust,"trusted");
  assert.equal(observed.fingerprint_sha256,fingerprint);
  await page.waitForFunction(sel => document.querySelector(sel)?.textContent.includes("已信任此 SSH 主機"), {}, panel);
  step("verify VNC build flag and edit port");
  const input = await page.waitForFunction(sel => [...document.querySelectorAll(sel+" label")]
    .find(l => l.textContent.includes("VNC Port（5900–5999）"))?.querySelector("input:not([disabled])"), {}, panel);
  const field = input.asElement();
  assert.ok(field);
  await field.click();
  await page.keyboard.down("Control");
  try { await page.keyboard.press("a"); }
  finally { await page.keyboard.up("Control"); }
  await page.keyboard.press("Backspace");
  assert.equal(await field.evaluate(el => el.value === ""), true, "VNC port did not clear");
  assert.equal(await field.evaluate(el => el.getAttribute("aria-invalid")), "true");
  await field.type(String(port));
  assert.equal(await field.evaluate((el, expected) => el.value === expected, String(port)), true, "VNC port edit failed");
  assert.equal(await field.evaluate(el => el.getAttribute("aria-invalid")), "false");
  await input.dispose();
  step("click enabled VNC tab action");
  await button(panel, "開啟 Rust VNC 分頁");
  step("wait for active Rust VNC tab");
  await page.waitForFunction(() => [...document.querySelectorAll(".tab-bar-scroll .tab.active")]
    .some(tab => tab.textContent.includes("(VNC:")));
  step("wait for visible Rust VNC viewer");
  await page.waitForSelector(view + " input[type=password]", {visible:true});
}
async function connect(label = "VNC Connect") {
  const response = page.waitForResponse(r => r.url() === api+"/api/auth/vnc-ticket" && r.request().method()==="POST");
  await button(view, label);
  const res = await response;
  assert.equal(res.status(), 200);
  const payload = JSON.parse(res.request().postData());
  assert.deepEqual(Object.keys(payload).sort(), ["credential_id","port","session_id"]);
  assert.equal(payload.credential_id, credential);
  assert.equal(payload.port, port);
}
async function connected(index) {
  await waitEvent("drawn", index);
  await page.waitForFunction(sel => {
    const el = document.querySelector(sel);
    const canvas = el?.querySelector("canvas");
    if (!canvas || el.querySelector(".vnc-overlay") || canvas.width !== 64 || canvas.height !== 48) return false;
    const data = canvas.getContext("2d")?.getImageData(10,10,1,1).data;
    return data && data[0] === 32 && data[1] === 96 && data[2] === 192 && data[3] === 255;
  }, {}, view);
}
async function tabClick(vnc) {
  const handle = await page.waitForFunction(wanted => [...document.querySelectorAll(".tab-bar-scroll .tab")]
    .find(t => t.textContent.includes("(VNC:") === wanted), {}, vnc);
  await handle.asElement().click();
  await handle.dispose();
}
async function desktopPixel(rgb) {
  await page.waitForFunction((sel, rgb) => {
    const el = document.querySelector(sel);
    const canvas = el?.querySelector("canvas");
    if (!canvas || el.querySelector(".vnc-overlay") || canvas.width !== 320 || canvas.height !== 240) return false;
    const p = canvas.getContext("2d")?.getImageData(40,40,1,1).data;
    // Actual VNC encoding may use lossy compression; check a distinct
    // color region with a small tolerance, not an exact codec assumption.
    return p && p[3] === 255 && rgb.every((v,i) => Math.abs(v-p[i]) <= 16);
  }, {}, view, rgb);
}

async function desktopConnect(expected) {
  const input = await page.waitForSelector(view + " input[type=password]", {visible:true});
  await input.type(vncPassword);
  await connect();
  await desktopPixel(expected);
  assert.equal(await page.$(view + " input[type=password]"), null);
}

async function desktopExercise() {
  step("real x11vnc password authentication and initial framebuffer");
  await desktopConnect([32,96,192]);
  step("real X11 pointer event changes window color");
  const canvas = await page.$(view+" canvas");
  const box = await canvas.boundingBox();
  assert.ok(box);
  await page.mouse.click(box.x+box.width/2, box.y+box.height/2);
  await desktopPixel([192,32,48]);
  step("real X11 keyboard event changes window color");
  await page.keyboard.press("a");
  await desktopPixel([32,160,64]);
  step("real X11 read-only pointer suppression");
  const readonly = view + ' [data-vnc-action="view-only"]';
  await page.click(readonly);
  assert.equal(await page.$eval(readonly,el=>el.getAttribute("aria-pressed")),"true");
  const readonlyBox = await canvas.boundingBox();
  await page.mouse.click(readonlyBox.x+readonlyBox.width/2,readonlyBox.y+readonlyBox.height/2);
  await new Promise(r=>setTimeout(r,750));
  await desktopPixel([32,160,64]);
  await page.click(readonly);
  const enabledBox = await canvas.boundingBox();
  await page.mouse.click(enabledBox.x+enabledBox.width/2,enabledBox.y+enabledBox.height/2);
  await desktopPixel([192,32,48]);
  await page.keyboard.press("a");
  await desktopPixel([32,160,64]);
  step("deactivate and reconnect authenticated desktop");
  await tabClick(false);
  await tabClick(true);
  await page.waitForSelector(view+" input[type=password]", {visible:true});
  assert.equal(seen.length,1,"Tab activation must not auto-connect");
  await desktopConnect([32,160,64]);
  step("no VNC password or capability in browser storage");
  const persisted = await page.evaluate((id, password, ssh) =>
    [localStorage,sessionStorage].some(s=>Object.values(s).some(v=>
      v.includes(id) || v.includes(password) || v.includes(ssh) || v.includes("rustVncCredentialId"))),
    credential,vncPassword,sshPassword);
  assert.equal(persisted,false);
  let deletes = 0;
  page.on("request", r => {if(r.method()==="DELETE" && new URL(r.url()).pathname.startsWith("/api/sessions/")) deletes++;});
  await page.click(".tab-bar-scroll .tab.active .tab-close");
  await page.waitForFunction(sel=>!document.querySelector(sel),{},view);
  assert.equal(deletes,0);
  assert.equal(seen.length,2);
  assert.equal(repeated,false);
  for (const info of seen) assert.deepEqual(info,{origin:"ws://127.0.0.1:8001",scope:true,
    keys:"credential_id,port,ticket",idMatches:true,portMatches:true,ticketValid:true,leaked:false});
  await page.reload({waitUntil:"load"});
  await page.waitForSelector(".tab-bar-scroll .tab",{visible:true});
  assert.equal(await page.$(view),null);
  console.log("PASS: real Xvfb/x11vnc password authentication, actual X11 pointer/key changes, canvas updates and manual reconnect");
}

const forbiddenLegacy = [];
const legacyPath = /^\/api\/(settings(?:\/|$)|app\/update\/|ssh\/connections(?:\/|$)|sessions\/stream$|codex\/|models\/)/;
page.on("request", request => {
  const u = new URL(request.url());
  if (u.origin === api && legacyPath.test(u.pathname)) forbiddenLegacy.push(u.pathname);
});
try {
  await page.evaluateOnNewDocument((key, backend, origin) => {
    if (location.origin !== origin) return;
    localStorage.setItem("winkterm-backend-url", backend);
    localStorage.setItem("winkterm-access-key", key);
    localStorage.setItem("winkterm-language", "en");
    localStorage.setItem("winkterm-theme", "dark");
    localStorage.setItem("winkterm-ai-visible", "false");
    // A legacy Python tab is intentionally present before startup. It must
    // not mount a legacy VNC viewer, and its original state stays untouched.
    localStorage.setItem("winkterm-split-state", JSON.stringify({
      layout:"single", panes:[{id:"pane-1",activeTabId:"tab-999",tabs:[
        {id:"tab-999",title:"Legacy fixture VNC",type:"vnc",sshConnectionId:"legacy-fixture",vncPort:5900,vncPassword:"fixture-not-real"}
      ]}]
    }));
  }, owner, api, new URL(web).origin);
  const status = page.waitForResponse(r => r.url()===api+"/api/auth/status" && r.request().method()==="GET");
  await page.goto(web, {waitUntil:"load"});
  assert.equal((await (await status).json()).user_id, "operator");
  step("backend-aware Rust workspace and legacy tab isolation");
  await page.waitForSelector(".tab-bar-scroll .tab",{visible:true});
  assert.equal(await page.evaluate(()=>document.body.textContent.includes("Legacy fixture VNC")),false);
  await page.click(".tab-bar-scroll .tab-add");
  await page.waitForSelector(".tab-add-dropdown",{visible:true});
  assert.equal(await page.$eval(".tab-add-dropdown",el=>el.textContent.includes("Open SSH/SFTP from the sidebar")),true);
  await page.click(".tab-bar-scroll .tab-add");
  assert.equal(await page.evaluate(()=>JSON.parse(localStorage.getItem("winkterm-split-state")).panes[0].tabs[0].id),"tab-999");
  assert.deepEqual(forbiddenLegacy,[]);
  step("saved credential and explicit VNC tab");
  await openTab();
  assert.equal(seen.length, 0, "Tab creation must not connect automatically");
  if (desktopMode) {
    await desktopExercise();
  } else {
  step("password-required negative handshake");
  await connect();
  await page.waitForSelector(view + " .vnc-overlay-error", {visible:true});
  await waitEvent("closed", 1);
  step("fresh ticket, RFB handshake and canvas pixel");
  await connect("Reconnect");
  await connected(2);
  step("real keyboard and pointer input");
  const canvas = await page.$(view+" canvas");
  const box = await canvas.boundingBox();
  await page.mouse.click(box.x+box.width/2, box.y+box.height/2);
  await page.keyboard.press("a");
  await waitEvent("pointer",2,e=>Boolean(e.mask & 1));
  await waitEvent("key",2,e=>e.down===1 && e.key===97);
  step("display scaling and view-only controls");
  const fit = view + ' [data-vnc-action="fit"]';
  const readonly = view + ' [data-vnc-action="view-only"]';
  const resize = view + ' [data-vnc-action="resize"]';
  assert.equal(await page.$eval(fit, el=>el.getAttribute("aria-pressed")), "true");
  await page.click(fit);
  await page.waitForFunction(sel=>document.querySelector(sel)?.getAttribute("aria-pressed")==="false",{},fit);
  await page.waitForFunction(sel=>Math.abs(document.querySelector(sel).getBoundingClientRect().width-64)<2,{},view+" canvas");
  await page.click(fit);
  await page.click(readonly);
  assert.equal(await page.$eval(resize, el=>el.disabled),true);
  await page.keyboard.press("b");
  await page.click(readonly);
  assert.equal(await page.$eval(resize, el=>el.disabled),false);
  step("explicit ExtendedDesktopSize request");
  await waitEvent("resize_advertised",2);
  await page.click(resize);
  await waitEvent("resize_requested",2,e=>e.width>64 && e.height>48);
  await page.waitForFunction(sel=>{
    const canvas=document.querySelector(sel);
    return canvas && canvas.width>64 && canvas.height>48;
  },{},view+" canvas");
  await page.click(readonly);
  assert.equal(await page.$eval(resize,el=>el.getAttribute("aria-pressed")),"false");
  await page.click(readonly);
  console.log("PASS: browser fit, view-only interlock and negotiated ExtendedDesktopSize");
  step("deactivate tab, then manual reconnect");
  await tabClick(false);
  await waitEvent("closed",2);
  await tabClick(true);
  await page.waitForSelector(view+" input[type=password]",{visible:true});
  assert.equal(seen.length,2,"Tab activation must not reconnect");
  await connect();
  await connected(3);
  step("password and Rust tab never persisted");
  assert.equal(await page.evaluate((id, secret) => [localStorage,sessionStorage].some(s =>
    Object.values(s).some(v => v.includes(id) || v.includes(secret) || v.includes("rustVncCredentialId"))),
    credential,sshPassword),false);
  // Close the active Rust tab, not a terminal session route.
  let deletes = 0;
  page.on("request", r => {if(r.method()==="DELETE" && new URL(r.url()).pathname.startsWith("/api/sessions/")) deletes++;});
  await page.click(".tab-bar-scroll .tab.active .tab-close");
  await page.waitForFunction(sel => !document.querySelector(sel),{},view);
  await waitEvent("closed",3);
  assert.equal(deletes,0);
  assert.equal(seen.length,3);
  assert.equal(repeated,false);
  for (const info of seen) assert.deepEqual(info,{origin:"ws://127.0.0.1:8001",scope:true,
    keys:"credential_id,port,ticket",idMatches:true,portMatches:true,ticketValid:true,leaked:false});
  await page.reload({waitUntil:"load"});
  await page.waitForSelector(".tab-bar-scroll .tab",{visible:true});
  assert.equal(await page.$(view),null);
  console.log("PASS: real Chromium/noVNC RFB pixels, keyboard/pointer, manual reconnect, fresh tickets and tab teardown");
  }
  assert.deepEqual(forbiddenLegacy, []);
  console.log("PASS: Rust workspace never calls legacy settings/updater/SSH/session APIs and preserves Python pane state");
} catch {
  // Puppeteer/network errors can contain request URLs or capability tokens.
  console.error("VNC browser E2E failed at stage: " + stage);
  process.exitCode = 1;
} finally {
  await context.close();
  await browser.close();
}
