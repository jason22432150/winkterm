import assert from "node:assert/strict";
import puppeteer from "puppeteer-core";

// Only disposable loopback fixture credentials; no real provider calls.
const web = "http://127.0.0.1:3000/";
const api = "http://127.0.0.1:8001";
const timeout = 30000;
const operator = process.env.E2E_OPERATOR_TOKEN;
const admin = process.env.E2E_ADMIN_TOKEN;
const viewer = process.env.E2E_VIEWER_TOKEN;
const sshPassword = process.env.WINKTERM_SSH_E2E_PASSWORD;
const sshFingerprint = process.env.WINKTERM_SSH_E2E_FINGERPRINT;
for (const value of [operator, admin, viewer, process.env.CHROME_PATH, sshPassword, sshFingerprint]) {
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
  const approvalStatuses = [];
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
        if (eventName === "Network.webSocketFrameReceived" && frame.type === "tool_approval_result" &&
          ["execution_started","execution_queued"].includes(frame.status)) approvalStatuses.push(frame.status);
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
  const record = { context, page, chatSockets, forbiddenRequests, frameTypes, historyStatuses, approvalStatuses };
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
  // Long tool results live inside the scrolling sidebar. Bring the control
  // into view before checking the real pointer target, without bypassing overlays.
  await page.$eval(selector, el => el.scrollIntoView({block:"center", inline:"nearest", behavior:"instant"}));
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
  assert.equal(first.title, "normal");
  await page.waitForFunction(() => document.querySelector(".ai-tab.active .ai-tab-title")?.textContent === "normal");
  assert.deepEqual(first.messages.map(m => m.content), ["normal", "你好", "followup", "你好"]);
  page.once("dialog", dialog => void dialog.accept("CI chat title"));
  const rename = page.waitForResponse(r => r.url() === api + "/api/chat/conversations/" + first.id + "/title" &&
    r.request().method() === "POST", { timeout });
  await page.click(".ai-tab.active .ai-tab-regen");
  assert.equal((await rename).status(), 200);
  await page.waitForFunction(() => document.querySelector(".ai-tab.active .ai-tab-title")?.textContent === "CI chat title");

  step("AI title suggestion consent and editable preview");
  const suggestionPath = api + "/api/chat/conversations/" + first.id + "/suggest-title";
  let suggestionRequests = 0;
  const countSuggestions = req => { if (req.url() === suggestionPath && req.method() === "POST") suggestionRequests++; };
  page.on("request", countSuggestions);
  page.once("dialog", dialog => void dialog.dismiss());
  await page.click("[data-ai-suggest-title]");
  assert.equal(suggestionRequests, 0);
  let dialogs = 0;
  const cancelPreview = async dialog => {
    if (++dialogs === 1) await dialog.accept();
    else await dialog.dismiss();
  };
  page.on("dialog", cancelPreview);
  const suggested = page.waitForResponse(r => r.url() === suggestionPath && r.request().method() === "POST", { timeout });
  await page.click("[data-ai-suggest-title]");
  assert.equal((await suggested).status(), 200);
  await page.waitForFunction(() => !document.querySelector("[data-ai-suggest-title]")?.disabled);
  page.off("dialog", cancelPreview);
  assert.equal(dialogs, 2);
  assert.equal((await history(operator))[0].title, "CI chat title");
  dialogs = 0;
  const acceptPreview = async dialog => {
    if (++dialogs === 1) await dialog.accept();
    else await dialog.accept("CI chat title");
  };
  page.on("dialog", acceptPreview);
  const savedTitle = page.waitForResponse(r => r.url() === api + "/api/chat/conversations/" + first.id + "/title" &&
    r.request().method() === "POST", { timeout });
  await page.click("[data-ai-suggest-title]");
  assert.equal((await savedTitle).status(), 200);
  await page.waitForFunction(() => !document.querySelector("[data-ai-suggest-title]")?.disabled);
  page.off("dialog", acceptPreview);
  page.off("request", countSuggestions);
  assert.equal(dialogs, 2);
  assert.equal(suggestionRequests, 2);
  assert.equal((await history(operator))[0].title, "CI chat title");

  step("two browser contexts reject a stale title edit and refresh the winner");
  const peer = await openPage(operator, "operator");
  try {
    await ready(peer.page);
    await peer.page.waitForFunction(() => document.querySelector(".ai-tab.active .ai-tab-title")?.textContent === "CI chat title");
    const titlePath = api + "/api/chat/conversations/" + first.id + "/title";
    const winner = peer.page.waitForResponse(r => r.url() === titlePath && r.request().method() === "POST", { timeout });
    peer.page.once("dialog", d => void d.accept("Concurrent winner"));
    await peer.page.click(".ai-tab.active .ai-tab-regen");
    assert.equal((await winner).status(), 200);
    const rejected = page.waitForResponse(r => r.url() === titlePath && r.request().method() === "POST", { timeout });
    const refreshed = page.waitForResponse(r => r.url() === titlePath.slice(0, -6) && r.request().method() === "GET", { timeout });
    page.once("dialog", d => void d.accept("Stale edit"));
    await page.click(".ai-tab.active .ai-tab-regen");
    assert.equal((await rejected).status(), 409);
    assert.equal((await refreshed).status(), 200);
    await page.waitForFunction(() => document.querySelector(".ai-tab.active .ai-tab-title")?.textContent === "Concurrent winner" &&
      document.querySelector(".ai-error")?.textContent.includes("Your edit was not saved."));
    assert.equal((await history(operator))[0].title, "Concurrent winner");
    const restored = page.waitForResponse(r => r.url() === titlePath && r.request().method() === "POST", { timeout });
    page.once("dialog", d => void d.accept("CI chat title"));
    await page.click(".ai-tab.active .ai-tab-regen");
    assert.equal((await restored).status(), 200);
    await page.waitForFunction(() => document.querySelector(".ai-tab.active .ai-tab-title")?.textContent === "CI chat title" &&
      !document.querySelector(".ai-error"));
  } finally {
    await peer.context.close();
    diagnosticRecord = record;
  }

  step("AI title preview cannot overwrite a concurrent browser edit");
  const previewPeer = await openPage(operator, "operator");
  try {
    await ready(previewPeer.page);
    await previewPeer.page.waitForFunction(() => document.querySelector(".ai-tab.active .ai-tab-title")?.textContent === "CI chat title");
    // Commit the peer edit after the suggestion has been requested and before
    // accepting its preview. A separate context remains independently usable.
    const titlePath = api + "/api/chat/conversations/" + first.id + "/title";
    const before = (await history(operator)).find(c => c.id === first.id);
    let previewDialog;
    let consent = false;
    const onDialog = async dialog => {
      if (!consent) { consent = true; await dialog.accept(); }
      else previewDialog = dialog;
    };
    page.on("dialog", onDialog);
    try {
      const suggestedAgain = page.waitForResponse(r => r.url() === suggestionPath && r.request().method() === "POST", { timeout });
      // The click may remain pending while the native preview dialog is open.
      const clicked = page.click("[data-ai-suggest-title]");
      assert.equal((await suggestedAgain).status(), 200);
      const deadline = Date.now() + 10000;
      while (!previewDialog && Date.now() < deadline) await new Promise(resolve => setTimeout(resolve, 50));
      assert.ok(previewDialog, "AI title preview did not open");
      const peerSaved = previewPeer.page.waitForResponse(r => r.url() === titlePath && r.request().method() === "POST", { timeout });
      previewPeer.page.once("dialog", d => void d.accept("AI preview concurrent winner"));
      await previewPeer.page.click(".ai-tab.active .ai-tab-regen");
      assert.equal((await peerSaved).status(), 200);
      const rejected = page.waitForResponse(r => r.url() === titlePath && r.request().method() === "POST", { timeout });
      const refreshed = page.waitForResponse(r => r.url() === titlePath.slice(0, -6) && r.request().method() === "GET", { timeout });
      await previewDialog.accept("Stale AI preview");
      previewDialog = undefined;
      await clicked;
      assert.equal((await rejected).status(), 409);
      assert.equal((await refreshed).status(), 200);
      await page.waitForFunction(() => document.querySelector(".ai-tab.active .ai-tab-title")?.textContent === "AI preview concurrent winner" &&
        document.querySelector(".ai-error")?.textContent.includes("Your edit was not saved.") &&
        !document.querySelector("[data-ai-suggest-title]")?.disabled);
      const after = (await history(operator)).find(c => c.id === first.id);
      assert.equal(after.title, "AI preview concurrent winner");
      assert.deepEqual(after.messages, before.messages);
    } finally {
      page.off("dialog", onDialog);
      if (previewDialog) await previewDialog.dismiss().catch(() => {});
    }
    const restored = page.waitForResponse(r => r.url() === titlePath && r.request().method() === "POST", { timeout });
    page.once("dialog", d => void d.accept("CI chat title"));
    await page.click(".ai-tab.active .ai-tab-regen");
    assert.equal((await restored).status(), 200);
    await page.waitForFunction(() => document.querySelector(".ai-tab.active .ai-tab-title")?.textContent === "CI chat title" &&
      !document.querySelector(".ai-error"));
  } finally {
    await previewPeer.context.close();
    diagnosticRecord = record;
  }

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
  assert.equal(second.title, "fresh");
  assert.equal(saved.find(c => c.id === first.id).title, "CI chat title");
  assertSocket(record);

  step("reload durable history and delete");
  await page.reload({ waitUntil: "load" });
  await ready(page);
  await page.waitForFunction(() => document.querySelectorAll(".ai-tab").length === 2);
  step("local conversation title filter");
  const search = ".ai-history-search input";
  await page.waitForSelector(search);
  await page.type(search, "CI CHAT TITLE");
  await page.waitForFunction(() => document.querySelectorAll(".ai-tab").length === 1 &&
    document.querySelector(".ai-tab-title")?.textContent === "CI chat title");
  await page.click(".ai-history-search button");
  await page.waitForFunction(() => document.querySelectorAll(".ai-tab").length === 2);
  await page.type(search, "no-such-title-fixture");
  await page.waitForSelector(".ai-history-empty");
  assert.equal(await page.$(".ai-tab"), null);
  assert.equal((await history(operator)).length, 2);
  await page.click(".ai-history-search button");
  await page.waitForFunction(() => document.querySelectorAll(".ai-tab").length === 2);
  const titleTab = await page.waitForFunction(() =>
    [...document.querySelectorAll(".ai-tab")].find(el => el.querySelector(".ai-tab-title")?.textContent === "CI chat title"));
  await titleTab.asElement().click();
  await titleTab.dispose();
  await answer(page, 2);
  assert.equal(await page.$eval(".ai-panel", el => el.textContent.includes("STALE")), false);
  assert.equal(await page.$(".ai-thinking-content"), null);
  step("conversation deletion requires confirmation");
  let deleteRequests = 0;
  const countDelete = req => { if (req.method() === "DELETE" && req.url() === api + "/api/chat/conversations/" + first.id) deleteRequests++; };
  page.on("request", countDelete);
  page.once("dialog", dialog => void dialog.dismiss());
  await page.click(".ai-tab.active .ai-tab-close");
  assert.equal((await history(operator)).length, 2);
  assert.equal(deleteRequests, 0);
  page.off("request", countDelete);
  page.once("dialog", dialog => void dialog.accept());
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
  step("Configure Ask and Craft approval from the real settings UI");
  const toolPage = other.page;
  await clickReachable(toolPage,".activity-bar-bottom .activity-item");
  await toolPage.click('[data-settings-section="routes"]');
  await toolPage.waitForSelector(".rust-ai-settings #rust-route-ask",{visible:true});
  await toolPage.waitForFunction(()=>document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy")==="false");
  for (const mode of ["ask","craft"]) {
    const modelSelector = "#rust-route-" + mode;
    const approvalSelector = "#rust-approval-" + mode;
    await toolPage.select(modelSelector,JSON.stringify(["openai","fixture"]));
    await toolPage.waitForFunction(sel=>document.querySelector(sel)?.value==="deny" &&
      document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy")==="false",{},approvalSelector);
    assert.equal((await apiCall(admin,"/api/ai/routes")).routes.find(r=>r.mode===mode).approval,"deny");
    const rejected = new Promise(resolve=>toolPage.once("dialog",async d=>{await d.dismiss();resolve();}));
    await Promise.all([rejected,toolPage.select(approvalSelector,"ask")]);
    assert.equal((await apiCall(admin,"/api/ai/routes")).routes.find(r=>r.mode===mode).approval,"deny");
    // Restore the controlled value after dismissing the confirmation.
    await toolPage.waitForFunction(sel=>document.querySelector(sel)?.value==="deny",{},approvalSelector);
    const accepted = new Promise(resolve=>toolPage.once("dialog",async d=>{await d.accept();resolve();}));
    await Promise.all([accepted,toolPage.select(approvalSelector,"ask")]);
    await toolPage.waitForFunction(sel=>document.querySelector(sel)?.value==="ask" &&
      document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy")==="false",{},approvalSelector);
    assert.equal((await apiCall(admin,"/api/ai/routes")).routes.find(r=>r.mode===mode).approval,"ask");
    assert.ok(await toolPage.$eval('[data-mode="'+mode+'"]',el=>!el.textContent.includes("Not implemented yet")));
  }
  step("Configure read-only Reviewer policy from the real settings UI");
  const reviewerModel = "#rust-route-reviewer";
  const reviewerPolicy = "#rust-approval-reviewer";
  const reviewerRoute = async () => (await apiCall(admin,"/api/ai/routes")).routes.find(r=>r.mode==="reviewer");
  const waitReviewerPolicy = async value => toolPage.waitForFunction((selector,expected)=>
    document.querySelector(selector)?.value===expected &&
    document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy")==="false",{},reviewerPolicy,value);
  await toolPage.select(reviewerModel,JSON.stringify(["openai","fixture"]));
  await waitReviewerPolicy("deny");
  assert.equal((await reviewerRoute()).approval,"deny");
  assert.deepEqual(await toolPage.evaluate(selector=>Array.from(document.querySelectorAll(selector+" option"),o=>o.value),reviewerPolicy),["deny","read_only"]);
  const rejectReview = new Promise(resolve=>toolPage.once("dialog",async d=>{await d.dismiss();resolve();}));
  await Promise.all([rejectReview,toolPage.select(reviewerPolicy,"read_only")]);
  await waitReviewerPolicy("deny");
  assert.equal((await reviewerRoute()).approval,"deny");
  const acceptReview = new Promise(resolve=>toolPage.once("dialog",async d=>{await d.accept();resolve();}));
  await Promise.all([acceptReview,toolPage.select(reviewerPolicy,"read_only")]);
  await waitReviewerPolicy("read_only");
  assert.equal((await reviewerRoute()).approval,"read_only");
  // Leave Craft unconfigured so the later route-management regression is unchanged.
  await toolPage.select("#rust-route-craft","");
  await toolPage.waitForFunction(()=>document.querySelector("#rust-route-craft")?.value==="" &&
    document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy")==="false");
  await clickReachable(toolPage,".activity-bar-bottom .activity-item");
  await ready(toolPage);
  step("Reviewer panel explicit input and consent");
  await clickReachable(toolPage,".rust-reviewer-toggle");
  await toolPage.waitForSelector(".rust-reviewer-destination");
  assert.equal(await toolPage.$eval(".rust-reviewer-destination",el=>el.textContent),"openai / fixture");
  await toolPage.type(".rust-reviewer-question","Review this");
  await toolPage.type(".rust-reviewer-material","fixture review material");
  assert.equal(await toolPage.$eval(".rust-reviewer-submit",el=>el.disabled),true);
  await clickReachable(toolPage,".rust-reviewer-consent");
  await toolPage.focus(".rust-reviewer-question");
  await toolPage.keyboard.press("End");
  await toolPage.keyboard.press("Space");
  assert.equal(await toolPage.$eval(".rust-reviewer-consent",el=>el.checked),false);
  await toolPage.keyboard.press("Backspace");
  await clickReachable(toolPage,".rust-reviewer-consent");
  await clickReachable(toolPage,".rust-reviewer-submit");
  await toolPage.waitForSelector(".rust-reviewer-answer");
  assert.equal(await toolPage.$eval(".rust-reviewer-answer",el=>el.textContent),"Review complete");
  assert.deepEqual(await history(admin),[]);
  step("Reviewer cancellation and stale response isolation");
  await toolPage.$eval(".rust-reviewer-question",el=>el.focus());
  await toolPage.$eval(".rust-reviewer-question",el=>el.select());
  await toolPage.keyboard.type("Review slow");
  await clickReachable(toolPage,".rust-reviewer-consent");
  const slowReview = toolPage.waitForRequest(r=>r.url()===api+"/api/ai/reviewer" && r.method()==="POST");
  await clickReachable(toolPage,".rust-reviewer-submit");
  await slowReview;
  await clickReachable(toolPage,".rust-reviewer-cancel");
  await toolPage.waitForSelector('.rust-reviewer-body[data-status="cancelled"]');
  assert.equal(await toolPage.$(".rust-reviewer-answer"),null);
  assert.equal(await toolPage.$eval(".rust-reviewer-consent",el=>el.checked),false);
  await toolPage.focus(".rust-reviewer-question");
  await toolPage.$eval(".rust-reviewer-question",el=>el.select());
  await toolPage.keyboard.type("Review this");
  await clickReachable(toolPage,".rust-reviewer-consent");
  await clickReachable(toolPage,".rust-reviewer-submit");
  await toolPage.waitForSelector(".rust-reviewer-answer");
  assert.equal(await toolPage.$eval(".rust-reviewer-answer",el=>el.textContent),"Review complete");
  await new Promise(resolve=>setTimeout(resolve,2200));
  assert.equal(await toolPage.$eval(".rust-reviewer-answer",el=>el.textContent),"Review complete");
  step("Reviewer route changes require refreshed consent");
  await clickReachable(toolPage,".rust-reviewer-consent");
  const savedReviewer = await reviewerRoute();
  await apiCall(admin,"/api/ai/routes/reviewer","PUT",{...savedReviewer,approval:"deny"});
  await clickReachable(toolPage,".rust-reviewer-submit");
  await toolPage.waitForSelector('.rust-reviewer-body[data-status="unavailable"]');
  assert.equal(await toolPage.$(".rust-reviewer-answer"),null);
  assert.equal(await toolPage.$eval(".rust-reviewer-submit",el=>el.disabled),true);
  await apiCall(admin,"/api/ai/routes/reviewer","PUT",savedReviewer);
  await clickReachable(toolPage,".rust-reviewer-refresh");
  await toolPage.waitForSelector(".rust-reviewer-destination");
  assert.equal(await toolPage.$eval(".rust-reviewer-consent",el=>el.checked),false);
  assert.ok(await toolPage.evaluate(()=>![localStorage,sessionStorage].some(store=>
    Object.values(store).some(value=>value.includes("fixture review material")||value.includes("Review complete")))));
  await clickReachable(toolPage,".rust-reviewer-toggle");
  step("Rust command preview, explicit denial, local execution and selected output analysis");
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
  step("SSH operator creates real terminal with pinned host");
  const host = {host:"127.0.0.1",port:23222};
  const trust = await apiCall(admin,"/api/ssh/host-key/trust","POST",{
    ...host,expected_fingerprint_sha256:sshFingerprint,
  });
  assert.equal(trust.trust,"trusted");
  const remote = await openPage(operator,"operator");
  const remotePage = remote.page;
  await ready(remotePage);
  const previousHistory = await history(operator);
  await remotePage.click('.activity-item[title="SSH / File Transfer"]');
  const sshPanel = 'section[aria-label="Rust SSH 測試面板"]';
  await remotePage.waitForSelector(sshPanel,{visible:true});
  async function sshField(label,value) {
    const handle = await remotePage.waitForFunction((selector,name)=>
      Array.from(document.querySelectorAll(selector+" label"))
        .find(el=>el.textContent.trim()===name)?.querySelector("input:not([disabled])"),{},sshPanel,label);
    const field = handle.asElement();
    assert.ok(field,"Missing SSH fixture field");
    await field.click();
    await remotePage.keyboard.down("Control");
    try { await remotePage.keyboard.press("a"); }
    finally { await remotePage.keyboard.up("Control"); }
    await remotePage.keyboard.press("Backspace");
    await field.type(value);
    // Never print the fixture password on an assertion failure.
    assert.ok(await field.evaluate((el,expected)=>el.value===expected,value),"SSH field mismatch");
    await handle.dispose();
  }
  async function sshButton(label) {
    const handle = await remotePage.waitForFunction((selector,name)=>
      Array.from(document.querySelectorAll(selector+" button"))
        .find(el=>el.textContent.trim()===name && !el.disabled),{},sshPanel,label);
    await handle.asElement().click();
    await handle.dispose();
  }
  await sshField("SSH 主機","127.0.0.1");
  await sshField("Port","23222");
  await sshButton("檢查 SSH 主機指紋");
  await remotePage.waitForFunction(sel=>document.querySelector(sel)?.textContent.includes("已信任此 SSH 主機"),{},sshPanel);
  await sshField("使用者名稱","winktermtest");
  await sshField("SSH 密碼",sshPassword);
  const sessionResponse = remotePage.waitForResponse(r=>
    r.url()===api+"/api/ssh/sessions" && r.request().method()==="POST");
  await sshButton("建立 Rust SSH 終端機");
  const created = await sessionResponse;
  assert.equal(created.status(),201);
  const remoteSession = await created.json();
  assert.ok(remoteSession.session_id && remoteSession.connection_id,"Missing SSH fixture session");
  await remotePage.waitForSelector(".ai-panel",{visible:true});
  await ready(remotePage);
  await remotePage.click(".rust-tool-toggle");
  const targetKey = JSON.stringify({type:"ssh",session_id:remoteSession.session_id,
    connection_id:remoteSession.connection_id});
  await remotePage.waitForFunction(key=>Array.from(document.querySelectorAll(".rust-tool-target option"))
    .some(o=>o.value===key),{},targetKey);
  const requestRemote = async () => {
    await remotePage.select(".rust-tool-target",targetKey);
    await remotePage.type(".rust-tool-prompt","browser-fixture-command");
    await clickReachable(remotePage,".rust-tool-preview");
    await remotePage.waitForSelector('.rust-tool-state[data-phase="approval"]');
    assert.ok(await remotePage.$eval(".rust-tool-state",el=>
      el.textContent.includes("Independent SSH channel") &&
      el.textContent.includes("Remote process termination is not guaranteed.")),
      "Missing independent SSH execution notice");
    assert.equal(await remotePage.$eval(".ai-input",el=>el.disabled),true);
    assert.match(await remotePage.$eval(".rust-tool-approve",el=>el.textContent),/Approve and execute/);
  };
  step("SSH denial cannot queue execution");
  await requestRemote();
  await clickReachable(remotePage,".rust-tool-deny");
  await remotePage.waitForSelector('.rust-tool-state[data-phase="finished"]');
  assert.deepEqual(remote.approvalStatuses,[]);
  assert.equal(await remotePage.$(".rust-tool-analysis"),null);
  await clickReachable(remotePage,".rust-tool-clear");

  step("SSH explicit approval, isolated output and selected analysis");
  await requestRemote();
  await clickReachable(remotePage,".rust-tool-approve");
  await remotePage.waitForSelector('.rust-tool-state[data-phase="completed"] .rust-tool-analysis');
  assert.deepEqual(remote.approvalStatuses,["execution_queued"]);
  assert.match(await remotePage.$eval(".rust-tool-state",el=>el.textContent),/Exit Code: 7/);
  assert.equal(await remotePage.$eval('[aria-label="stdout output"]',el=>el.value),"private-stdout");
  assert.equal(await remotePage.$eval('[aria-label="stderr output"]',el=>el.value),"bad private-stderr");
  assert.equal(remote.frameTypes.sent.filter(t=>t==="analyze_result").length,0);
  await remotePage.focus('[aria-label="stderr output"]');
  await remotePage.evaluate(()=>document.querySelector('[aria-label="stderr output"]').setSelectionRange(0,3));
  await clickReachable(remotePage,'.rust-tool-select-highlight[data-stream="stderr"]');
  await remotePage.type(".rust-tool-question","What failed?");
  assert.deepEqual(JSON.parse(await remotePage.$eval(".rust-tool-share-preview pre",el=>el.textContent)),
    {question:"What failed?",exit_code:7,stdout:null,stderr:"bad"});
  assert.equal(await remotePage.$eval(".rust-tool-analyze",el=>el.disabled),true);
  await remotePage.click(".rust-tool-consent input");
  await clickReachable(remotePage,".rust-tool-analyze");
  await remotePage.waitForSelector(".rust-tool-answer");
  assert.equal(await remotePage.$eval(".rust-tool-answer",el=>el.textContent),"Selected output analyzed");
  assert.equal(remote.frameTypes.sent.filter(t=>t==="analyze_result").length,1);
  assert.deepEqual(await history(operator),previousHistory);
  assertSocket(remote);
  await clickReachable(remotePage,".rust-tool-clear");
  assert.ok(await remotePage.evaluate(secret=>
    ![localStorage,sessionStorage].some(store=>Object.values(store).some(value=>
      value.includes(secret) || value.includes("private-stdout") || value.includes("private-stderr"))),sshPassword),
    "SSH fixture password or output persisted in browser storage");
  step("Cancel pending SSH approval and reconnect without reusing grants");
  await requestRemote();
  const decisionCount = remote.frameTypes.sent.filter(t=>t==="tool_decision").length;
  const socketCount = remote.chatSockets.length;
  await clickReachable(remotePage,".rust-tool-cancel");
  await remotePage.waitForSelector(".ai-error .ai-error-retry",{visible:true});
  assert.equal(await remotePage.$(".rust-tool-state"),null);
  assert.equal(await remotePage.$eval(".ai-input",el=>el.disabled),true);
  await clickReachable(remotePage,".ai-error-retry");
  await ready(remotePage);
  await remotePage.waitForFunction(()=>document.querySelector(".rust-tool-target")?.value==="");
  assert.equal(await remotePage.$(".rust-tool-approve"),null);
  assert.equal(remote.frameTypes.sent.filter(t=>t==="tool_decision").length,decisionCount);
  assert.deepEqual(remote.approvalStatuses,["execution_queued"]);
  assert.ok(remote.chatSockets.length>socketCount,"Expected a new authenticated chat socket");
  await remotePage.type(".rust-tool-prompt","browser-fixture-command");
  await clickReachable(remotePage,".rust-tool-preview");
  await remotePage.waitForSelector('.rust-tool-state[data-phase="finished"] .rust-tool-command');
  assert.equal(await remotePage.$(".rust-tool-approve"),null);
  await clickReachable(remotePage,".rust-tool-clear");
  assert.deepEqual(await history(operator),previousHistory);
  assertSocket(remote);
  step("Operator Reviewer isolation");
  await clickReachable(remotePage,".rust-reviewer-toggle");
  await remotePage.waitForSelector(".rust-reviewer-destination");
  assert.equal(await remotePage.$eval(".rust-reviewer-material",el=>el.value),"");
  await remotePage.type(".rust-reviewer-question","Review this");
  await remotePage.type(".rust-reviewer-material","fixture review material");
  await clickReachable(remotePage,".rust-reviewer-consent");
  await clickReachable(remotePage,".rust-reviewer-submit");
  await remotePage.waitForSelector(".rust-reviewer-answer");
  assert.equal(await remotePage.$eval(".rust-reviewer-answer",el=>el.textContent),"Review complete");
  assert.deepEqual(await history(operator),previousHistory);
  await remote.context.close();
  diagnosticRecord = other;
  step("Rust AI settings route and vault operations");
  const keyId = "11111111-1111-4111-8111-111111111111";
  const keyRow = '[data-key-id="' + keyId + '"]';
  await other.page.click(".activity-bar-bottom .activity-item");
  await other.page.click('[data-settings-section="keys"]');
  await other.page.waitForSelector(".rust-ai-settings " + keyRow);
  other.page.once("dialog", dialog => void dialog.accept());
  await other.page.click('[data-settings-section="models"]');
  await other.page.click(".rust-model-probe");
  await other.page.waitForFunction(() => document.querySelector(".rust-ai-settings [data-rust-ai-message]")?.textContent === "Model connection test passed." && document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy") === "false");
  assert.deepEqual(await history(admin), []);
  await other.page.click('[data-settings-section="routes"]');
  await other.page.select("#rust-route-craft", JSON.stringify(["openai", "fixture"]));
  await other.page.waitForFunction(() => document.querySelector("#rust-route-craft")?.value === JSON.stringify(["openai", "fixture"]) &&
    document.querySelector('[data-mode="craft"] label')?.textContent.includes("Configured") &&
    document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy") === "false");
  assert.equal((await apiCall(admin, "/api/ai/routes")).routes.find(r => r.mode === "craft").model, "fixture");
  await other.page.select("#rust-route-craft", "");
  await other.page.waitForFunction(() => document.querySelector('[data-mode="craft"] label')?.textContent.includes("Not configured") &&
    document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy") === "false");
  await other.page.click('[data-settings-section="keys"]');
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
      document.querySelector(".rust-ai-settings [data-rust-ai-message]")?.textContent === "Saved." &&
      document.querySelector(".rust-ai-settings")?.getAttribute("aria-busy") === "false" &&
      document.querySelector(".rust-managed-save")?.disabled === true);
    const result = await apiCall(admin, "/api/ai/profiles");
    assert.equal(result.revision, previous + 1);
    return result.profiles;
  };
  await profilePage.click('[data-settings-section="models"]');
  await profilePage.click(".rust-managed-add");
  await profilePage.type("#managed-model-1", "fixture-secondary");
  await profilePage.type("#managed-url-1", process.env.E2E_PROVIDER_BASE);
  assert.equal((await apiCall(admin, "/api/ai/profiles")).profiles.length, 1, "Unsaved drafts must not alter the registry");
  let profiles = await saveProfiles();
  assert.equal(profiles.length, 2);
  assert.equal(profiles[1].model, "fixture-secondary");
  assert.match(profiles[1].api_key_vault_id, /^[0-9a-f-]{36}$/);
  const originalSecondaryId = profiles[1].api_key_vault_id;
  step("Changing Reviewer model resets the policy to deny");
  await profilePage.click('[data-settings-section="routes"]');
  await profilePage.select(reviewerModel,JSON.stringify(["openai","fixture-secondary"]));
  await waitReviewerPolicy("deny");
  assert.equal((await reviewerRoute()).model,"fixture-secondary");
  assert.equal((await reviewerRoute()).approval,"deny");
  await profilePage.select(reviewerModel,JSON.stringify(["openai","fixture"]));
  await waitReviewerPolicy("deny");
  const reenableReview = new Promise(resolve=>profilePage.once("dialog",async d=>{await d.accept();resolve();}));
  await Promise.all([reenableReview,profilePage.select(reviewerPolicy,"read_only")]);
  await waitReviewerPolicy("read_only");
  await profilePage.click('[data-settings-section="models"]');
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
  await profilePage.click('[data-settings-section="models"]');
  await profilePage.waitForSelector(".rust-managed-row");
  assert.equal(await profilePage.$$eval(".rust-managed-row", rows => rows.length), 1);
  assert.equal(await profilePage.$eval("#managed-model-0", el => el.value), "fixture");
  await profilePage.click('[data-settings-section="routes"]');
  await waitReviewerPolicy("read_only");
  assert.equal((await reviewerRoute()).model,"fixture");
  assert.equal((await reviewerRoute()).approval,"read_only");
  await other.context.close();
  const denied = await openPage(viewer, "viewer");
  await denied.page.waitForSelector(".ai-error", { visible: true });
  assert.equal(await denied.page.$eval(".ai-input", el => el.disabled), true);
  assert.equal(denied.chatSockets.length, 0, "Viewer must not open a chat socket");
  assert.equal(await denied.page.$(".rust-reviewer-toggle"),null);
  await denied.page.click(".activity-bar-bottom .activity-item");
  await denied.page.click('[data-settings-section="routes"]');
  await denied.page.waitForSelector(".rust-ai-settings #rust-route-chat");
  assert.equal(await denied.page.$eval("#rust-route-chat", el => el.disabled), true);
  assert.equal(await denied.page.$eval("#rust-route-reviewer", el => el.disabled), true);
  assert.equal(await denied.page.$eval("#rust-approval-reviewer", el => el.disabled), true);
  await denied.page.click('[data-settings-section="keys"]');
  assert.equal(await denied.page.$(".rust-key-edit"), null);
  await denied.page.click('[data-settings-section="models"]');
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
