import assert from "node:assert/strict";
import puppeteer from "puppeteer-core";

// Only disposable loopback fixture credentials; no real provider calls.
const web = "http://127.0.0.1:3000/";
const api = "http://127.0.0.1:8001";
const timeout = 30000;
const operator = process.env.E2E_OPERATOR_TOKEN;
const admin = process.env.E2E_ADMIN_TOKEN;
const viewer = process.env.E2E_VIEWER_TOKEN;
for (const value of [operator, admin, viewer, process.env.CHROME_PATH]) {
  assert.ok(value, "Missing disposable chat browser fixture configuration");
}
let stage = "initialization";
let diagnosticRecord;
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME_PATH,
  headless: true,
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
  defaultViewport: { width: 1500, height: 1000 },
});
function step(name) {
  stage = name;
  console.log("Chat E2E: " + name);
}
async function apiCall(token, path, method = "GET", body) {
  const result = await fetch(api + path, {
    method,
    headers: { "X-Access-Key": token, "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  assert.equal(result.status, 200, "Fixture history API failed");
  return result.json();
}
async function openPage(token, userId) {
  const context = await browser.createBrowserContext();
  const page = await context.newPage();
  page.setDefaultTimeout(timeout);
  await page.evaluateOnNewDocument((key, backend, webOrigin) => {
    if (location.origin !== webOrigin) return;
    localStorage.setItem("winkterm-backend-url", backend);
    localStorage.setItem("winkterm-access-key", key);
    localStorage.setItem("winkterm-language", "en");
    localStorage.setItem("winkterm-theme", "dark");
    localStorage.setItem("winkterm-ai-visible", "true");
  }, token, api, new URL(web).origin);
  // Inspect only the structure of chat socket URLs, never print tickets or keys.
  const session = await page.createCDPSession();
  await session.send("Network.enable");
  const chatSockets = [];
  const forbiddenRequests = [];
  const chatRequestIds = new Set();
  const frameTypes = { sent: [], received: [] };
  const historyStatuses = [];
  session.on("Network.webSocketCreated", ({url, requestId}) => {
    const parsed = new URL(url);
    if (parsed.pathname === "/ws/chat") {
      chatRequestIds.add(requestId);
      chatSockets.push({
        origin: parsed.origin,
        keys: [...parsed.searchParams.keys()],
        ticketValid: /^[0-9a-f-]{36}$/i.test(parsed.searchParams.get("ticket") || ""),
        permanentKeyPresent: url.includes(token),
      });
    }
  });
  for (const [eventName, target] of [
    ["Network.webSocketFrameSent", frameTypes.sent],
    ["Network.webSocketFrameReceived", frameTypes.received],
  ]) {
    session.on(eventName, ({requestId, response}) => {
      if (!chatRequestIds.has(requestId) || response.opcode !== 1) return;
      try {
        const frame = JSON.parse(response.payloadData);
        const known = ["chat","stop","delete_conv","start","token","thinking","usage","end","stopped","error","mode_changed","model_changed","preview_tool","tool_decision","analyze_result","tool_preview_start","tool_preview","tool_approval","tool_approval_result","tool_execution_output","tool_execution_result","tool_analysis_start","tool_analysis_result"];
        if (target.length < 80) target.push(known.includes(frame.type) ? frame.type : "other");
      } catch { if (target.length < 80) target.push("invalid"); }
    });
  }
  page.on("response", response => {
    if (new URL(response.url()).pathname === "/api/chat/conversations") historyStatuses.push(response.status());
  });
  page.on("request", request => {
    const path = new URL(request.url()).pathname;
    if (["/api/chat/title", "/api/chat/suggestions", "/api/sessions/stream"].includes(path)) forbiddenRequests.push(path);
  });
  const status = page.waitForResponse(r => r.url() === api + "/api/auth/status" &&
    r.request().method() === "GET", { timeout });
  await page.goto(web, { waitUntil: "load" });
  const identity = await (await status).json();
  assert.equal(identity.authenticated, true);
  assert.equal(identity.user_id, userId);
  await page.waitForSelector(".ai-panel", { visible: true });
  const record = { context, page, chatSockets, forbiddenRequests, frameTypes, historyStatuses };
  diagnosticRecord = record;
  return record;
}
async function ready(page) {
  await page.waitForSelector(".ai-panel .ai-input:not([disabled])", { visible: true });
  await page.waitForFunction(() =>
    document.querySelector(".ai-model-selector .ai-mode-btn-text")?.textContent.trim() === "fixture");
  assert.equal(await page.$eval(".ai-model-selector button.ai-mode-btn", b => b.disabled), true);
  assert.equal(await page.$eval(".ai-mode-selector:not(.ai-model-selector) button.ai-mode-btn", b => b.disabled), true);
}
// Wait until the actual pointer target is the button or its SVG child.
// Unlike DOM .click(), this verifies an ordinary user can reach the control.
async function clickReachable(page, selector) {
  await page.waitForSelector(selector, { visible: true });
  await page.waitForFunction(sel => {
    const button = document.querySelector(sel);
    if (!button || button.disabled) return false;
    const box = button.getBoundingClientRect();
    const hit = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
    return !!hit && button.contains(hit);
  }, {}, selector);
  await page.click(selector);
}

async function send(page, prompt, keyboard = false) {
  await page.waitForSelector(".ai-input:not([disabled])", { visible: true });
  await page.click(".ai-input");
  await page.type(".ai-input", prompt);
  assert.equal(await page.$eval(".ai-input", (el, expected) => el.value === expected, prompt), true,
    "Composer did not receive the expected text");
  await page.waitForSelector(".ai-send-btn:not([disabled])", { visible: true });
  const count = diagnosticRecord.frameTypes.sent.filter(type => type === "chat").length;
  if (keyboard) {
    await page.focus(".ai-input");
    await page.keyboard.press("Enter");
  } else {
    await clickReachable(page, ".ai-send-btn");
  }
  // Distinguish a UI submission failure from provider/response rendering.
  const deadline = Date.now() + 5000;
  while (diagnosticRecord.frameTypes.sent.filter(type => type === "chat").length === count) {
    if (Date.now() >= deadline) throw new Error("Send button did not emit a chat WebSocket frame");
    await new Promise(resolve => setTimeout(resolve, 50));
  }
}
async function answer(page, count) {
  await page.waitForFunction(n =>
    [...document.querySelectorAll(".ai-message.assistant .md-content")]
      .filter(el => el.textContent.trim() === "你好").length === n &&
    !document.querySelector(".ai-stop-btn"), {}, count);
}
async function history(token) {
  return (await apiCall(token, "/api/chat/conversations")).conversations;
}
function assertSocket(record) {
  assert.ok(record.chatSockets.length > 0, "No real chat WebSocket");
  for (const socket of record.chatSockets) {
    assert.equal(socket.origin, "ws://127.0.0.1:8001");
    assert.deepEqual(socket.keys, ["ticket"]);
    assert.equal(socket.ticketValid, true);
    assert.equal(socket.permanentKeyPresent, false);
  }
  assert.equal(record.forbiddenRequests.length, 0, "Rust UI invoked a legacy inference endpoint");
}

try {
  step("authenticated Rust text mode and first answer");
  const record = await openPage(operator, "operator");
  const { context, page } = record;
  await ready(page);
  await send(page, "normal");
  await answer(page, 1);
  await page.click(".ai-thinking-header");
  await page.waitForFunction(() => document.querySelector(".ai-thinking-content")?.textContent === "思考");
  assertSocket(record);

  step("multi-turn and title persistence");
  await send(page, "followup", true);
  await answer(page, 2);
  const conversations = await history(operator);
  assert.equal(conversations.length, 1);
  const first = conversations[0];
  assert.deepEqual(first.messages.map(m => m.content), ["normal", "你好", "followup", "你好"]);
  page.once("dialog", dialog => void dialog.accept("CI chat title"));
  const rename = page.waitForResponse(r => r.url() === api + "/api/chat/conversations/" + first.id + "/title" &&
    r.request().method() === "POST", { timeout });
  await page.click(".ai-tab.active .ai-tab-regen");
  assert.equal((await rename).status(), 200);
  await page.waitForFunction(() => document.querySelector(".ai-tab.active .ai-tab-title")?.textContent === "CI chat title");

  step("stop isolated conversation and regenerate");
  await page.click(".ai-tab-new");
  await page.waitForFunction(() => document.querySelectorAll(".ai-tab").length === 2 &&
    document.querySelectorAll(".ai-message").length === 0);
  await send(page, "slow-stop");
  await page.waitForFunction(() => document.querySelector(".ai-message.assistant .md-content")?.textContent === "first");
  await clickReachable(page, ".ai-stop-btn");
  await page.waitForSelector(".ai-stop-btn", { hidden: true });
  await send(page, "fresh");
  await answer(page, 1);
  const saved = await history(operator);
  const second = saved.find(c => c.id !== first.id);
  assert.ok(second, "Second conversation missing");
  assert.deepEqual(second.messages.map(m => m.content), ["fresh", "你好"], "Cancelled turn must not be durable");
  assertSocket(record);

  step("reload durable history and delete");
  await page.reload({ waitUntil: "load" });
  await ready(page);
  await page.waitForFunction(() => document.querySelectorAll(".ai-tab").length === 2);
  const titleTab = await page.waitForFunction(() =>
    [...document.querySelectorAll(".ai-tab")].find(el => el.querySelector(".ai-tab-title")?.textContent === "CI chat title"));
  await titleTab.asElement().click();
  await titleTab.dispose();
  await answer(page, 2);
  assert.equal(await page.$eval(".ai-panel", el => el.textContent.includes("STALE")), false);
  assert.equal(await page.$(".ai-thinking-content"), null);
  const deletion = page.waitForResponse(r => r.url() === api + "/api/chat/conversations/" + first.id &&
    r.request().method() === "DELETE", { timeout });
  await page.click(".ai-tab.active .ai-tab-close");
  assert.equal((await deletion).status(), 200);
  await page.waitForFunction(() => document.querySelectorAll(".ai-tab").length === 1);
  assert.deepEqual((await history(operator)).map(c => c.id), [second.id]);
  assertSocket(record);
  await context.close();

  step("admin isolation and viewer denial");
  const other = await openPage(admin, "admin");
  await ready(other.page);
  assert.equal(await other.page.$(".ai-message"), null);
  assert.deepEqual(await history(admin), []);
  assertSocket(other);
  step("Rust command preview, explicit denial, local execution and selected output analysis");
  await apiCall(admin, "/api/ai/routes/ask", "PUT", {
    mode:"ask", provider:"openai", model:"fixture", approval:"ask",
  });
  const toolPage = other.page;
  await toolPage.click(".rust-tool-toggle");
  const requestTool = async () => {
    await toolPage.waitForSelector(".rust-tool-prompt", {visible:true});
    await toolPage.type(".rust-tool-prompt","browser-fixture-command");
    await toolPage.click(".rust-tool-preview");
  };
  await requestTool();
  await toolPage.waitForSelector('.rust-tool-state[data-phase="finished"] .rust-tool-command');
  assert.equal(await toolPage.$(".rust-tool-approve"), null);
  assert.equal(other.frameTypes.sent.filter(t=>t==="tool_decision").length,0);
  await toolPage.click(".rust-tool-clear");
  // Wait for the existing browser local terminal to be live, not just its tab.
  const deadline = Date.now() + 15000;
  let selected;
  while (!selected && Date.now() < deadline) {
    const sessions = (await apiCall(admin,"/api/sessions")).sessions;
    const options = await toolPage.evaluate(() =>
      Array.from(document.querySelectorAll(".rust-tool-target option"))
        .filter(o=>o.value).map(o=>JSON.parse(o.value)));
    selected = options.find(t=>t.type==="local" && sessions.some(s=>s.id===t.session_id));
    if (!selected) await new Promise(r=>setTimeout(r,200));
  }
  assert.ok(selected,"No live local terminal in browser fixture");
  const selectLocal = () => toolPage.select(".rust-tool-target",JSON.stringify(selected));
  await selectLocal();
  await requestTool();
  await toolPage.waitForSelector('.rust-tool-state[data-phase="approval"]');
  assert.equal(await toolPage.$eval(".ai-input",el=>el.disabled),true);
  await toolPage.click(".rust-tool-deny");
  await toolPage.waitForSelector('.rust-tool-state[data-phase="finished"]');
  assert.equal(await toolPage.$(".rust-tool-analysis"),null);
  await toolPage.click(".rust-tool-clear");
  await selectLocal();
  await requestTool();
  await toolPage.waitForSelector('.rust-tool-state[data-phase="approval"]');
  assert.match(await toolPage.$eval(".rust-tool-approve",el=>el.textContent),/Approve and execute/);
  await toolPage.click(".rust-tool-approve");
  await toolPage.waitForSelector('.rust-tool-state[data-phase="completed"] .rust-tool-analysis');
  assert.match(await toolPage.$eval(".rust-tool-state",el=>el.textContent),/Exit Code: 7/);
  assert.equal(await toolPage.$eval(".rust-tool-analyze",el=>el.disabled),true);
  await toolPage.focus('[aria-label="stderr output"]');
  await toolPage.evaluate(() => document.querySelector('[aria-label="stderr output"]').setSelectionRange(0,3));
  await toolPage.click('.rust-tool-select-highlight[data-stream="stderr"]');
  assert.equal(await toolPage.$eval('[aria-label="stderr start"]',el=>el.value),"0");
  assert.equal(await toolPage.$eval('[aria-label="stderr end"]',el=>el.value),"3");
  await toolPage.type(".rust-tool-question","What failed?");
  assert.equal(await toolPage.$eval(".rust-tool-analyze",el=>el.disabled),true);
  const sharing = JSON.parse(await toolPage.$eval(".rust-tool-share-preview pre",el=>el.textContent));
  assert.deepEqual(sharing,{question:"What failed?",exit_code:7,stdout:null,stderr:"bad"});
  await toolPage.click(".rust-tool-consent input");
  await toolPage.focus(".rust-tool-question");
  await toolPage.keyboard.press("End");
  await toolPage.keyboard.press("Space");
  assert.equal(await toolPage.$eval(".rust-tool-consent input",el=>el.checked),false);
  await toolPage.keyboard.press("Backspace");
  await toolPage.click(".rust-tool-consent input");
  await toolPage.click(".rust-tool-analyze");
  await toolPage.waitForSelector(".rust-tool-answer");
  assert.equal(await toolPage.$eval(".rust-tool-answer",el=>el.textContent),"Selected output analyzed");
  assert.deepEqual(await history(admin),[]);
  assert.equal(other.frameTypes.sent.filter(t=>t==="analyze_result").length,1);
  await toolPage.click(".rust-tool-clear");
  step("Rust AI settings route and vault operations");
  const keyId = "11111111-1111-4111-8111-111111111111";
  const keyRow = '[data-key-id="' + keyId + '"]';
  await other.page.click(".activity-bar-bottom .activity-item");
  await other.page.waitForSelector(".rust-ai-settings " + keyRow);
  other.page.once("dialog", dialog => void dialog.accept());
  await other.page.click(".rust-model-probe");
  await other.page.waitForFunction(() => document.querySelector(".rust-ai-settings [role=status]")?.textContent === "Model connection test passed." && document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy") === "false");
  assert.deepEqual(await history(admin), []);
  await other.page.select("#rust-route-craft", JSON.stringify(["openai", "fixture"]));
  await other.page.waitForFunction(() => document.querySelector("#rust-route-craft")?.value === JSON.stringify(["openai", "fixture"]) &&
    document.querySelector('[data-mode="craft"] label')?.textContent.includes("Configured") &&
    document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy") === "false");
  assert.equal((await apiCall(admin, "/api/ai/routes")).routes.find(r => r.mode === "craft").model, "fixture");
  await other.page.select("#rust-route-craft", "");
  await other.page.waitForFunction(() => document.querySelector('[data-mode="craft"] label')?.textContent.includes("Not configured") &&
    document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy") === "false");
  other.page.once("dialog", dialog => void dialog.accept());
  await other.page.click(keyRow + " .rust-key-delete");
  await other.page.waitForFunction(sel => document.querySelector(sel + " .rust-key-status")?.textContent === "Missing" &&
    document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy") === "false", {}, keyRow);
  await other.page.click(keyRow + " .rust-key-edit");
  await other.page.waitForSelector("#rust-api-key");
  assert.ok(process.env.E2E_PROVIDER_KEY);
  await other.page.type("#rust-api-key", process.env.E2E_PROVIDER_KEY);
  await other.page.click(keyRow + " .rust-key-save");
  await other.page.waitForFunction(sel => document.querySelector(sel + " .rust-key-status")?.textContent === "Stored" &&
    !document.querySelector("#rust-api-key") &&
    document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy") === "false", {}, keyRow);
  assert.equal((await apiCall(admin, "/api/ai/keys")).keys[0].status, "stored");
  step("managed profile create edit default and remove");
  const initialRegistry = await apiCall(admin, "/api/ai/profiles");
  assert.equal(initialRegistry.profiles.length, 1);
  const profilePage = other.page;
  const saveProfiles = async () => {
    const previous = (await apiCall(admin, "/api/ai/profiles")).revision;
    profilePage.once("dialog", dialog => void dialog.accept());
    await profilePage.click(".rust-managed-save");
    await profilePage.waitForFunction(() =>
      document.querySelector(".rust-ai-settings [role=status]")?.textContent === "Saved." &&
      document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy") === "false" &&
      document.querySelector(".rust-managed-save")?.disabled === true);
    const result = await apiCall(admin, "/api/ai/profiles");
    assert.equal(result.revision, previous + 1);
    return result.profiles;
  };
  await profilePage.click(".rust-managed-add");
  await profilePage.type("#managed-model-1", "fixture-secondary");
  await profilePage.type("#managed-url-1", process.env.E2E_PROVIDER_BASE);
  assert.equal((await apiCall(admin, "/api/ai/profiles")).profiles.length, 1, "Unsaved drafts must not alter the registry");
  let profiles = await saveProfiles();
  assert.equal(profiles.length, 2);
  assert.equal(profiles[1].model, "fixture-secondary");
  assert.match(profiles[1].api_key_vault_id, /^[0-9a-f-]{36}$/);
  const originalSecondaryId = profiles[1].api_key_vault_id;
  await profilePage.click('[data-profile-row="1"] .rust-managed-default');
  profiles = await saveProfiles();
  assert.equal(profiles[0].default, false);
  assert.equal(profiles[1].default, true);
  assert.equal(profiles[1].api_key_vault_id, originalSecondaryId, "Default change must preserve the key binding");
  await profilePage.focus("#managed-url-1");
  await profilePage.keyboard.press("End");
  await profilePage.type("#managed-url-1", "/changed");
  profiles = await saveProfiles();
  assert.equal(profiles[1].base_url, process.env.E2E_PROVIDER_BASE + "/changed");
  assert.notEqual(profiles[1].api_key_vault_id, originalSecondaryId, "Endpoint change needs a fresh key binding");
  await profilePage.click('[data-profile-row="0"] .rust-managed-default');
  await profilePage.click('[data-profile-row="1"] .rust-managed-remove');
  profiles = await saveProfiles();
  assert.deepEqual(profiles, initialRegistry.profiles);
  await profilePage.reload({ waitUntil: "load" });
  await ready(profilePage);
  await profilePage.click(".activity-bar-bottom .activity-item");
  await profilePage.waitForSelector(".rust-managed-row");
  assert.equal(await profilePage.$$eval(".rust-managed-row", rows => rows.length), 1);
  assert.equal(await profilePage.$eval("#managed-model-0", el => el.value), "fixture");
  await other.context.close();
  const denied = await openPage(viewer, "viewer");
  await denied.page.waitForSelector(".ai-error", { visible: true });
  assert.equal(await denied.page.$eval(".ai-input", el => el.disabled), true);
  assert.equal(denied.chatSockets.length, 0, "Viewer must not open a chat socket");
  await denied.page.click(".activity-bar-bottom .activity-item");
  await denied.page.waitForSelector(".rust-ai-settings #rust-route-chat");
  assert.equal(await denied.page.$eval("#rust-route-chat", el => el.disabled), true);
  assert.equal(await denied.page.$(".rust-key-edit"), null);
  assert.equal(await denied.page.$(".rust-model-probe"), null);
  assert.equal(await denied.page.$(".rust-managed-editor"), null);
  const deniedProbe = await fetch(api + "/api/ai/models/probe", {method:"POST", headers:{"X-Access-Key":viewer,"Content-Type":"application/json"}, body:JSON.stringify({provider:"openai",model:"fixture"})});
  assert.equal(deniedProbe.status, 403);
  await denied.context.close();
  console.log("PASS: real browser ticket, text/thinking, multi-turn, title, stop, reload, deletion and owner/role isolation");
} catch (error) {
  // No DOM, storage, URL, request body or credential dump.
  console.error("Chat browser E2E failed at stage: " + stage);
  if (diagnosticRecord) {
    const { page, frameTypes, historyStatuses } = diagnosticRecord;
    let ui;
    try {
      ui = await page.evaluate(() => ({
        connected: !!document.querySelector(".ai-status-dot:not(.disconnected)"),
        stopVisible: !!document.querySelector(".ai-stop-btn"),
        userCount: document.querySelectorAll(".ai-message.user").length,
        assistantCount: document.querySelectorAll(".ai-message.assistant").length,
        answerBlocks: document.querySelectorAll(".ai-message.assistant .md-content").length,
        expectedAnswerBlocks: [...document.querySelectorAll(".ai-message.assistant .md-content")]
          .filter(el => el.textContent.trim() === "你好").length,
        errorVisible: !!document.querySelector(".ai-error"),
        inputLength: document.querySelector(".ai-input")?.value.length ?? null,
        toastCount: document.querySelectorAll(".toast").length,
        sendHit: (() => {
          const button = document.querySelector(".ai-send-btn");
          if (!button) return "absent";
          const box = button.getBoundingClientRect();
          const hit = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
          return !hit ? "outside" : button.contains(hit) ? "button" :
            hit.closest(".toast") ? "toast" : hit.closest(".update-banner") ? "update-banner" : "other";
        })(),
      }));
    } catch { ui = { unavailable: true }; }
    // Only event kinds, HTTP statuses, counts and booleans; no payloads.
    console.error("Chat diagnostic: " + JSON.stringify({ frameTypes, historyStatuses, ui }));
  }
  throw error;
} finally {
  await browser.close();
}
