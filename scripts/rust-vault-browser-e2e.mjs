import assert from "node:assert/strict";
import puppeteer from "puppeteer-core";
import { createHash } from "node:crypto";

// All credentials and the SSH server are disposable, loopback-only CI fixtures.
const web = "http://127.0.0.1:3000/";
const api = "http://127.0.0.1:8001";
const password = process.env.WINKTERM_SSH_E2E_PASSWORD;
const fingerprint = process.env.WINKTERM_SSH_E2E_FINGERPRINT;
const keyFile = process.env.WINKTERM_SSH_E2E_CLIENT_KEY;
for (const value of [password, fingerprint, keyFile, process.env.CHROME_PATH,
  process.env.E2E_ADMIN_TOKEN, process.env.E2E_OPERATOR_TOKEN, process.env.E2E_VIEWER_TOKEN]) {
  assert.ok(value, "Missing disposable browser fixture configuration");
}

const panel = 'section[aria-label="Rust SSH 測試面板"]';
const timeout = 45000;
let stage = "initialization";
function step(name) {
  stage = name;
  console.log("E2E: " + name);
}
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME_PATH,
  headless: true,
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
  defaultViewport: { width: 1500, height: 1000 },
});
async function authenticatedNavigation(page, userId, navigate) {
  // Match the status endpoint even on the wrong origin, so a routing
  // regression reports its cause instead of timing out on the activity bar.
  const status = page.waitForResponse(r =>
    new URL(r.url()).pathname === "/api/auth/status" &&
    r.request().method() === "GET", { timeout });
  const [response] = await Promise.all([status, navigate()]);
  assert.equal(response.url(), api + "/api/auth/status", "Auth status used wrong API origin");
  assert.equal(response.status(), 200, "Rust auth status failed");
  const data = await response.json();
  assert.equal(data.authenticated, true, "Fixture authentication failed");
  assert.equal(data.rbac_enabled, true, "Expected Rust RBAC");
  assert.equal(data.user_id, userId, "Unexpected authenticated fixture identity");
  assert.equal(data.role, userId, "Unexpected fixture role");
}
async function openPanel(token, userId) {
  const context = await browser.createBrowserContext();
  const page = await context.newPage();
  page.setDefaultTimeout(timeout);
  await page.evaluateOnNewDocument((key, backend, webOrigin) => {
    if (location.origin !== webOrigin) return;
    // Static exports intentionally prefer same-origin for desktop loopback
    // deployments. Select the separate Rust backend via the existing
    // runtime override, before Axios and WebSocket clients initialize.
    localStorage.setItem("winkterm-backend-url", backend);
    localStorage.setItem("winkterm-access-key", key);
    localStorage.setItem("winkterm-language", "en");
    localStorage.setItem("winkterm-theme", "dark");
  }, token, api, new URL(web).origin);
  await authenticatedNavigation(page, userId, () => page.goto(web, { waitUntil: "load" }));
  await enterPanel(page);
  return { context, page };
}
async function enterPanel(page) {
  const activity = '.activity-item[title="SSH / File Transfer"]';
  await page.waitForSelector(activity, { visible: true });
  await page.click(activity);
  await page.waitForSelector(panel, { visible: true });
}
async function button(page, title) {
  const handle = await page.waitForFunction((selector, label) =>
    [...document.querySelectorAll(selector + " button")].find(
      el => el.textContent.trim() === label && !el.disabled
    ), {}, panel, title);
  const el = handle.asElement();
  assert.ok(el, "Expected enabled button: " + title);
  await el.click();
  await handle.dispose();
}
async function text(page, expected) {
  await page.waitForFunction((selector, value) =>
    document.querySelector(selector)?.textContent.includes(value), {}, panel, expected);
}
async function field(page, title, value) {
  const handle = await page.waitForFunction((selector, label) =>
    [...document.querySelectorAll(selector + " label")].find(
      el => el.textContent.trim() === label
    )?.querySelector("input:not([disabled])"), {}, panel, title);
  const el = handle.asElement();
  assert.ok(el, "Expected input: " + title);
  await el.click();
  // Puppeteer accepts a single key per press, unlike Playwright shortcuts.
  await page.keyboard.down("Control");
  try {
    await page.keyboard.press("a");
  } finally {
    await page.keyboard.up("Control");
  }
  await page.keyboard.press("Backspace");
  assert.ok(await el.evaluate(input => input.value === ""), "Input could not be cleared: " + title);
  if (title === "Port") {
    assert.equal(await el.evaluate(input => input.getAttribute("aria-invalid")), "true");
    assert.equal(await page.evaluate(selector => [...document.querySelectorAll(selector + " button")]
      .find(button => button.textContent.trim() === "檢查 SSH 主機指紋")?.disabled, panel), true);
  }
  await el.type(value);
  const entered = await el.evaluate(input => input.value);
  assert.ok(entered === value, "Input did not retain expected value: " + title);
  await handle.dispose();
}
async function request(page, path, method, action, expected = 200) {
  const responsePromise = page.waitForResponse(r =>
    r.url() === api + path && r.request().method() === method, { timeout });
  const [response] = await Promise.all([responsePromise, action()]);
  assert.equal(response.status(), expected, method + " " + path + " failed");
  return response;
}
async function probe(page, initial = false) {
  await request(page, "/api/ssh/host-key/probe", "POST", () => button(page, "檢查 SSH 主機指紋"));
  if (initial) {
    await field(page, "已核對的完整 SHA-256 指紋", fingerprint);
    await request(page, "/api/ssh/host-key/trust", "POST", () => button(page, "確認並信任主機"));
  }
  await text(page, "已信任此 SSH 主機");
}
async function listSaved(page, expected = 200) {
  return request(page, "/api/ssh/credentials", "GET", () => button(page, "重新整理我的憑證"), expected);
}

async function generatedFile(page, name, size) {
  // Generate deterministic fixture bytes without sending a large CDP payload.
  await page.evaluate((selector, filename, length) => {
    const input = [...document.querySelectorAll(selector + ' input[type="file"]')]
      .find(el => el.closest("label")?.textContent.includes("選擇檔案（單檔最多 32 MiB）"));
    if (!input || input.disabled) throw Error("Unified upload picker is unavailable");
    const bytes = new Uint8Array(length);
    for (let i = 0; i < length; i += 1) bytes[i] = (i * 37 + 11) & 255;
    const transfer = new DataTransfer();
    transfer.items.add(new File([bytes], filename, { type: "application/octet-stream" }));
    input.files = transfer.files;
    input.dispatchEvent(new Event("change", { bubbles: true }));
  }, panel, name, size);
  await text(page, "已選擇：" + name);
}
function fixtureBytes(size) {
  const bytes = Buffer.alloc(size);
  for (let i = 0; i < size; i += 1) bytes[i] = (i * 37 + 11) & 255;
  return bytes;
}
async function entryAction(page, name, label) {
  const handle = await page.waitForFunction((target, action) => {
    const row = [...document.querySelectorAll("[data-sftp-entry]")]
      .find(el => el.getAttribute("data-sftp-entry") === target);
    return [...(row?.querySelectorAll("button") || [])]
      .find(el => el.textContent.trim() === action && !el.disabled);
  }, {}, name, label);
  assert.ok(handle.asElement(), "Missing enabled SFTP action: " + label);
  try {
    await handle.asElement().click();
  } finally {
    await handle.dispose();
  }
}

function assertReference(response, id) {
  const data = JSON.parse(response.request().postData());
  assert.equal(data.credential_id, id);
  for (const name of ["auth_type", "password", "private_key", "passphrase"]) {
    assert.equal(Object.hasOwn(data, name), false, "Saved request contains inline authentication");
  }
}
async function save(page, name) {
  await field(page, "憑證名稱", name);
  const response = await request(page, "/api/ssh/credentials", "POST",
    () => button(page, "加密儲存並選取登入憑證"), 201);
  const item = (await response.json()).credential;
  assert.ok(item.id);
  for (const name of ["password", "private_key", "passphrase"]) {
    assert.equal(Object.hasOwn(item, name), false, "Vault returned a secret");
  }
  await text(page, "已選取：" + name);
  assert.equal(await page.$(panel + ' input[type="password"]'), null);
  return item.id;
}
async function verify(page, id) {
  const response = await request(page, "/api/ssh/sftp/list", "POST",
    () => button(page, "驗證憑證並讀取 SFTP 目錄"));
  assertReference(response, id);
  await text(page, "ci-test-file.txt");
}
async function remove(page, id) {
  page.once("dialog", dialog => void dialog.accept());
  await request(page, "/api/ssh/credentials/" + id, "DELETE", () => button(page, "刪除"));
  await text(page, "已刪除加密憑證");
}
async function assertNotPersisted(page) {
  const leaked = await page.evaluate((secret) => {
    const stores = [localStorage, sessionStorage];
    return stores.some(store => Object.values(store).some(value => value.includes(secret) ||
      value.includes("PRIVATE KEY-----")));
  }, password);
  assert.equal(leaked, false, "SSH secret persisted in browser storage");
}

try {
  step("administrator host-key pin");
  // Only an administrator may establish a new host-key pin.
  const admin = await openPanel(process.env.E2E_ADMIN_TOKEN, "admin");
  await field(admin.page, "SSH 主機", "127.0.0.1");
  await field(admin.page, "Port", "23222");
  await probe(admin.page, true);
  await admin.context.close();

  step("operator password credential and SFTP");
  const { context, page } = await openPanel(process.env.E2E_OPERATOR_TOKEN, "operator");
  await listSaved(page);
  await text(page, "已儲存 0 / 12");
  await field(page, "SSH 主機", "127.0.0.1");
  await field(page, "Port", "23222");
  await probe(page);
  await field(page, "使用者名稱", "winktermtest");
  await field(page, "SSH 密碼", password);
  let id = await save(page, "CI password");
  step("rename saved SSH credential without resubmitting secret");
  const renamePath = "/api/ssh/credentials/" + id + "/label";
  await button(page, "重新命名");
  await field(page, "新憑證名稱", "CI renamed password");
  const renamed = await request(page, renamePath, "PUT", () => button(page, "儲存新名稱"));
  assert.deepEqual(JSON.parse(renamed.request().postData()), {expected_label:"CI password",label:"CI renamed password"});
  const metadata = (await renamed.json()).credential;
  assert.equal(metadata.id,id);
  assert.equal(metadata.label,"CI renamed password");
  assert.equal(metadata.host,"127.0.0.1");
  assert.equal(metadata.username,"winktermtest");
  assert.equal(metadata.port,23222);
  for (const name of ["password","private_key","passphrase"]) assert.ok(!Object.hasOwn(metadata,name));
  await text(page,"已選取：CI renamed password");
  const renameStatus = async (token, body, status) => {
    const response = await fetch(api+renamePath,{method:"PUT",redirect:"error",
      headers:{"X-Access-Key":token,"Content-Type":"application/json"},body:JSON.stringify(body)});
    assert.equal(response.status,status,"Rename authorization or validation mismatch");
  };
  await renameStatus(process.env.E2E_ADMIN_TOKEN,{expected_label:"CI renamed password",label:"foreign"},404);
  await renameStatus(process.env.E2E_VIEWER_TOKEN,{expected_label:"CI renamed password",label:"viewer"},403);
  await renameStatus(process.env.E2E_OPERATOR_TOKEN,{expected_label:"CI password",label:"stale"},409);
  await renameStatus(process.env.E2E_OPERATOR_TOKEN,{expected_label:"CI renamed password",label:"new",host:"other.invalid"},422);
  await renameStatus(process.env.E2E_OPERATOR_TOKEN,{expected_label:"CI renamed password",label:" "},400);
  await verify(page, id);
  step("atomic saved profile replacement");
  const oldId = id;
  await button(page,"更換連線設定");
  await text(page,"正在替換：CI renamed password");
  await probe(page);
  await field(page,"SSH 密碼",password);
  await field(page,"憑證名稱","CI replacement password");
  page.once("dialog",dialog=>void dialog.accept());
  const replaced = await request(page,"/api/ssh/credentials/"+oldId+"/replace","POST",
    ()=>button(page,"確認替換加密憑證"));
  const newInfo = (await replaced.json()).credential;
  assert.notEqual(newInfo.id,oldId);
  assert.equal(newInfo.label,"CI replacement password");
  for (const name of ["password","private_key","passphrase"]) assert.ok(!Object.hasOwn(newInfo,name));
  id=newInfo.id;
  await text(page,"已選取：CI replacement password");
  const current=await listSaved(page);
  assert.deepEqual((await current.json()).credentials.map(x=>x.id),[id]);
  await verify(page,id);
  step("create remote directory from the real browser using saved credential");
  const folder = "browser-dir-" + crypto.randomUUID();
  await field(page,"新資料夾名稱",folder);
  const created = await request(page,"/api/ssh/sftp/mkdir","POST",()=>button(page,"建立資料夾"),201);
  assertReference(created,id);
  assert.deepEqual(await created.json(),{directory:{relative_path:folder,created:true}});
  await text(page,"已建立遠端資料夾");
  await text(page,folder);
  await field(page,"新資料夾名稱",folder);
  const duplicate = await request(page,"/api/ssh/sftp/mkdir","POST",()=>button(page,"建立資料夾"),502);
  assertReference(duplicate,id);
  await text(page,"無法確認資料夾是否建立");
  await verify(page,id);
  await text(page,folder);
  step("browse remote directory, create nested folder and navigate breadcrumbs");
  const enterFolder = async(name,path) => {
    const handle=await page.waitForFunction(n=>{
      const row=[...document.querySelectorAll("[data-sftp-entry]")].find(el=>el.getAttribute("data-sftp-entry")===n);
      return [...(row?.querySelectorAll("button")||[])].find(el=>el.textContent.trim()==="📁 "+n&&!el.disabled);
    },{},name);
    const result=await request(page,"/api/ssh/sftp/list","POST",()=>handle.asElement().click());
    await handle.dispose();
    assertReference(result,id);
    assert.equal((await result.json()).directory.relative_path,path);
    await text(page,"目錄："+path+"（");
  };
  await enterFolder(folder,folder);
  const child="nested";
  await field(page,"新資料夾名稱",child);
  const nested=await request(page,"/api/ssh/sftp/mkdir","POST",()=>button(page,"建立資料夾"),201);
  assertReference(nested,id);
  assert.equal((await nested.json()).directory.relative_path,folder+"/"+child);
  await text(page,"已建立遠端資料夾");
  await enterFolder(child,folder+"/"+child);
  const up=await request(page,"/api/ssh/sftp/list","POST",()=>button(page,"返回上層目錄"));
  assert.equal((await up.json()).directory.relative_path,folder);
  await text(page,"目錄："+folder+"（");
  const nestedDelete=await page.waitForFunction(()=>[...document.querySelectorAll('[data-sftp-entry="nested"] button')].find(el=>el.textContent==="刪除遠端項目"&&!el.disabled));
  await nestedDelete.asElement().click();await nestedDelete.dispose();
  await field(page,"輸入完整相對路徑確認刪除",folder+"/"+child);
  await request(page,"/api/ssh/sftp/delete","POST",()=>button(page,"永久刪除遠端項目"));
  await text(page,"已刪除遠端項目");
  const home=await request(page,"/api/ssh/sftp/list","POST",()=>button(page,"家目錄"));
  assert.equal((await home.json()).directory.relative_path,".");
  await text(page,"目錄：.（");
  await field(page,"搜尋目前目錄",folder);
  await page.waitForFunction(n=>{
    const rows=[...document.querySelectorAll("[data-sftp-entry]")];
    return rows.length===1&&rows[0].getAttribute("data-sftp-entry")===n;
  },{},folder);
  await page.evaluate(()=>{
    const input=[...document.querySelectorAll("label")].find(el=>el.textContent.trim()==="搜尋目前目錄")?.querySelector("input");
    if(!input)throw Error("Search input missing");
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(input,"");
    input.dispatchEvent(new Event("input",{bubbles:true}));
  });
  await page.waitForFunction(()=>document.querySelectorAll("[data-sftp-entry]").length>1);
  await button(page,"升冪");
  await text(page,"降冪");
  await button(page,"降冪");
  step("rename remote directory from real browser");
  const renamedFolder = folder + "-renamed";
  const rowButton = await page.waitForFunction((name)=>{
    const row=[...document.querySelectorAll("[data-sftp-entry]")].find(el=>el.getAttribute("data-sftp-entry")===name);
    return [...(row?.querySelectorAll("button")||[])].find(el=>el.textContent.trim()==="重新命名遠端項目"&&!el.disabled);
  },{},folder);
  await rowButton.asElement().click();await rowButton.dispose();
  await field(page,"遠端項目新名稱",renamedFolder);
  page.once("dialog",dialog=>void dialog.accept());
  const renamedRemote = await request(page,"/api/ssh/sftp/rename","POST",()=>button(page,"確認遠端重新命名"));
  assertReference(renamedRemote,id);
  assert.deepEqual(await renamedRemote.json(),{entry:{old_path:folder,relative_path:renamedFolder,is_dir:true}});
  await text(page,"已重新命名遠端項目");
  assert.equal(await page.evaluate((oldName,newName)=>{
    const names=[...document.querySelectorAll("[data-sftp-entry]")].map(el=>el.getAttribute("data-sftp-entry"));
    return !names.includes(oldName)&&names.includes(newName);
  },folder,renamedFolder),true);
  step("delete empty remote directory from real browser with exact confirmation");
  const deleteButton = await page.waitForFunction((name)=>{
    const row=[...document.querySelectorAll("[data-sftp-entry]")].find(el=>el.getAttribute("data-sftp-entry")===name);
    return [...(row?.querySelectorAll("button")||[])].find(el=>el.textContent.trim()==="刪除遠端項目"&&!el.disabled);
  },{},renamedFolder);
  await deleteButton.asElement().click();await deleteButton.dispose();
  await field(page,"輸入完整相對路徑確認刪除","wrong");
  assert.equal(await page.evaluate(()=>[...document.querySelectorAll("button")].find(el=>el.textContent.trim()==="永久刪除遠端項目")?.disabled),true);
  await field(page,"輸入完整相對路徑確認刪除",renamedFolder);
  const deleted = await request(page,"/api/ssh/sftp/delete","POST",()=>button(page,"永久刪除遠端項目"));
  assertReference(deleted,id);
  assert.deepEqual(await deleted.json(),{entry:{relative_path:renamedFolder,is_dir:true,deleted:true}});
  await text(page,"已刪除遠端項目");
  assert.equal(await page.evaluate(name=>[...document.querySelectorAll("[data-sftp-entry]")].some(el=>el.getAttribute("data-sftp-entry")===name),renamedFolder),false);
  await assertNotPersisted(page);

  step("unified transfer entry and real small upload");
  const uploadName=folder+"-upload.txt";
  await page.evaluate((selector,name)=>{
    const input=[...document.querySelectorAll(selector+' input[type="file"]')].find(el=>el.closest("label")?.textContent.includes("選擇檔案（單檔最多 32 MiB）"));
    if(!input||input.disabled)throw Error("Unified file picker unavailable");
    const files=new DataTransfer();
    files.items.add(new File(["winkterm browser upload"],name,{type:"text/plain"}));
    input.files=files.files;
    input.dispatchEvent(new Event("change",{bubbles:true}));
  },panel,uploadName);
  await text(page,"單次上傳（SHA-256 校驗）");
  await field(page,"遠端相對檔名（同名檔案會拒絕）","../forbidden");
  await page.waitForFunction(selector=>[...document.querySelectorAll(selector+" button")].find(el=>el.textContent.trim()==="上傳新檔案")?.disabled===true,{},panel);
  await field(page,"遠端相對檔名（同名檔案會拒絕）",uploadName);
  const uploaded=await request(page,"/api/ssh/sftp/upload","POST",()=>button(page,"上傳新檔案"));
  assertReference(uploaded,id);
  const uploadedFile=(await uploaded.json()).file;
  assert.equal(uploadedFile.relative_path,uploadName);
  assert.equal(uploadedFile.created,true);
  assert.equal(uploadedFile.size,23);
  await text(page,"上傳完成。");
  await request(page,"/api/ssh/sftp/list","POST",()=>button(page,"重新整理目前目錄"));
  await page.waitForFunction(name=>[...document.querySelectorAll("[data-sftp-entry]")].some(el=>el.getAttribute("data-sftp-entry")===name),{},uploadName);
  await assertNotPersisted(page);


  step("interrupted browser chunk upload retains the confirmed checkpoint");
  const chunkName = folder + "-chunk.bin";
  const chunkSize = 1024 * 1024 + 19;
  const sourceBytes = fixtureBytes(chunkSize);
  const sourceSha = createHash("sha256").update(sourceBytes).digest("hex");
  await generatedFile(page, chunkName, chunkSize);
  await text(page, "分段上傳（256 KiB，可續傳）");
  await field(page, "遠端相對檔名（同名檔案會拒絕）", chunkName);
  let writes = 0;
  const interruptSecondWrite = intercepted => {
    if (intercepted.url() === api + "/api/ssh/sftp/chunk/write" &&
        intercepted.method() === "POST") {
      writes += 1;
      if (writes === 2) {
        void intercepted.abort("failed");
        return;
      }
    }
    void intercepted.continue();
  };
  await page.setRequestInterception(true);
  page.on("request", interruptSecondWrite);
  let stagedId;
  try {
    const firstWritePromise = page.waitForResponse(r =>
      r.url() === api + "/api/ssh/sftp/chunk/write" &&
      r.request().method() === "POST" && r.status() === 200, { timeout });
    const started = await request(page, "/api/ssh/sftp/chunk/start", "POST",
      () => button(page, "上傳新檔案"));
    assertReference(started, id);
    stagedId = (await started.json()).upload.upload_id;
    assert.ok(/^[-0-9a-f]{32,36}$/i.test(stagedId), "Missing staged upload ID");
    const written = await firstWritePromise;
    assertReference(written, id);
    assert.equal((await written.json()).upload.offset, 256 * 1024);
    await text(page, "分段上傳中斷");
  } finally {
    page.off("request", interruptSecondWrite);
    await page.setRequestInterception(false);
  }
  assert.equal(writes, 2, "Fixture did not interrupt the second chunk write");
  const pending = await request(page, "/api/ssh/sftp/chunk/list", "POST",
    () => button(page, "查看本 SSH 帳號的未完成上傳"));
  assertReference(pending, id);
  const staged = (await pending.json()).uploads.find(item => item.upload_id === stagedId);
  assert.ok(staged, "Server lost interrupted upload checkpoint");
  assert.equal(staged.relative_path, chunkName);
  assert.equal(staged.offset, 256 * 1024);
  assert.equal(staged.total_bytes, chunkSize);
  assert.equal(staged.expected_sha256, sourceSha);
  await assertNotPersisted(page);

  step("reload and recover the exact original SFTP upload");
  await authenticatedNavigation(page, "operator", () => page.reload({ waitUntil: "load" }));
  await enterPanel(page);
  await listSaved(page);
  await button(page, "選取");
  await probe(page);
  await verify(page, id);
  await generatedFile(page, chunkName, chunkSize);
  await field(page, "遠端相對檔名（同名檔案會拒絕）", chunkName);
  const recovered = await request(page, "/api/ssh/sftp/chunk/list", "POST",
    () => button(page, "登入 SSH 並搜尋可續傳的暫存上傳"));
  assertReference(recovered, id);
  await text(page, "已找回 SQLite 上傳進度");
  await text(page, "已確認 " + Math.floor(256 * 1024 * 100 / chunkSize) + "%");
  const status = await request(page, "/api/ssh/sftp/chunk/status", "POST",
    () => button(page, "查詢進度並續傳"));
  assertReference(status, id);
  const checkpoint = (await status.json()).upload;
  assert.equal(checkpoint.upload_id, stagedId);
  assert.equal(checkpoint.offset, 256 * 1024);
  await text(page, "分段上傳與 SHA-256 完整性驗證完成");
  await request(page, "/api/ssh/sftp/list", "POST",
    () => button(page, "重新整理目前目錄"));
  await page.waitForFunction(name =>
    [...document.querySelectorAll("[data-sftp-entry]")]
      .some(el => el.getAttribute("data-sftp-entry") === name), {}, chunkName);
  const noPending = await request(page, "/api/ssh/sftp/chunk/list", "POST",
    () => button(page, "查看本 SSH 帳號的未完成上傳"));
  assert.equal((await noPending.json()).uploads.some(item => item.upload_id === stagedId), false,
    "Completed checkpoint remained in server upload list");

  step("browser ranged download verifies every chunk before reporting success");
  const firstRange = await request(page, "/api/ssh/sftp/download/range", "POST",
    () => entryAction(page, chunkName, "分段下載"));
  assertReference(firstRange, id);
  const first = (await firstRange.json()).range;
  assert.equal(first.relative_path, chunkName);
  assert.equal(first.total_bytes, chunkSize);
  assert.equal(first.offset, 0);
  assert.equal(first.length, 256 * 1024);
  const firstBytes = Buffer.from(first.data_base64, "base64");
  assert.equal(createHash("sha256").update(firstBytes).digest("hex"), first.sha256);
  assert.deepEqual(firstBytes, sourceBytes.subarray(0, first.length));
  await text(page, "分段下載完成：全部區塊 SHA-256 校驗通過");
  await assertNotPersisted(page);

  step("small-file browser download and full remote file lifecycle");
  const smallDownloaded = await request(page, "/api/ssh/sftp/download", "POST",
    () => entryAction(page, uploadName, "下載"));
  assertReference(smallDownloaded, id);
  const smallFile = (await smallDownloaded.json()).file;
  assert.equal(smallFile.relative_path, uploadName);
  assert.equal(Buffer.from(smallFile.data_base64, "base64").toString(), "winkterm browser upload");
  assert.equal(createHash("sha256").update(Buffer.from(smallFile.data_base64, "base64")).digest("hex"),
    smallFile.sha256);
  await text(page, "下載完成，SHA-256 校驗通過");
  const renamedChunk = chunkName + "-renamed";
  await entryAction(page, chunkName, "重新命名遠端項目");
  await field(page, "遠端項目新名稱", renamedChunk);
  page.once("dialog", dialog => void dialog.accept());
  const fileRename = await request(page, "/api/ssh/sftp/rename", "POST",
    () => button(page, "確認遠端重新命名"));
  assertReference(fileRename, id);
  assert.equal((await fileRename.json()).entry.relative_path, renamedChunk);
  await page.waitForFunction(name =>
    [...document.querySelectorAll("[data-sftp-entry]")]
      .some(el => el.getAttribute("data-sftp-entry") === name), {}, renamedChunk);
  for (const name of [renamedChunk, uploadName]) {
    await entryAction(page, name, "刪除遠端項目");
    await field(page, "輸入完整相對路徑確認刪除", name);
    const removed = await request(page, "/api/ssh/sftp/delete", "POST",
      () => button(page, "永久刪除遠端項目"));
    assertReference(removed, id);
    assert.equal((await removed.json()).entry.deleted, true);
    await page.waitForFunction(deletedName =>
      ![...document.querySelectorAll("[data-sftp-entry]")]
        .some(el => el.getAttribute("data-sftp-entry") === deletedName), {}, name);
  }
  await assertNotPersisted(page);

  step("abandon a distinct pending upload without creating its final file");
  const abortName = folder + "-aborted.bin";
  const startBody = { credential_id: id, host: "127.0.0.1", port: 23222,
    username: "winktermtest", path: abortName, total_bytes: 1024,
    sha256: createHash("sha256").update(Buffer.alloc(1024)).digest("hex") };
  const abortStart = await fetch(api + "/api/ssh/sftp/chunk/start", {
    method: "POST", redirect: "error",
    headers: { "X-Access-Key": process.env.E2E_OPERATOR_TOKEN,
      "Content-Type": "application/json" }, body: JSON.stringify(startBody),
  });
  assert.equal(abortStart.status, 200);
  const abortId = (await abortStart.json()).upload.upload_id;
  const pendingAbort = await request(page, "/api/ssh/sftp/chunk/list", "POST",
    () => button(page, "查看本 SSH 帳號的未完成上傳"));
  const pendingAbortItems = (await pendingAbort.json()).uploads;
  assert.equal(pendingAbortItems.length, 1);
  assert.equal(pendingAbortItems[0].upload_id, abortId);
  page.once("dialog", dialog => void dialog.accept());
  const aborted = await request(page, "/api/ssh/sftp/chunk/abort", "POST",
    () => button(page, "清理此暫存檔"));
  assertReference(aborted, id);
  assert.equal((await aborted.json()).aborted, true);
  const afterAbort = await request(page, "/api/ssh/sftp/chunk/list", "POST",
    () => button(page, "查看本 SSH 帳號的未完成上傳"));
  assert.deepEqual((await afterAbort.json()).uploads, []);
  const finalListing = await request(page, "/api/ssh/sftp/list", "POST",
    () => button(page, "重新整理目前目錄"));
  assert.equal((await finalListing.json()).directory.entries.some(item =>
    [chunkName, renamedChunk, uploadName, abortName].includes(item.name)), false);
  await assertNotPersisted(page);

  step("owner isolation and viewer denial");
  const other = await openPanel(process.env.E2E_ADMIN_TOKEN, "admin");
  const otherList = await listSaved(other.page);
  assert.equal((await otherList.json()).credentials.length, 0, "Admin saw another owner's credential");
  await other.context.close();

  const viewer = await openPanel(process.env.E2E_VIEWER_TOKEN, "viewer");
  await listSaved(viewer.page, 403);
  await text(viewer.page, "憑證庫未啟用，或目前帳號沒有使用權限");
  await viewer.context.close();

  step("reload, saved selection and deletion");
  // Reselect after reload: host trust must be re-probed before saved use.
  await authenticatedNavigation(page, "operator", () => page.reload({ waitUntil: "load" }));
  await enterPanel(page);
  await listSaved(page);
  await text(page, "CI replacement password");
  await button(page, "選取");
  assert.equal(await page.evaluate(selector =>
    [...document.querySelectorAll(selector + " button")].some(el =>
      el.textContent.trim() === "建立 Rust SSH 終端機"), panel), false);
  await probe(page);
  await verify(page, id);
  await remove(page, id);
  assert.equal(await page.$(panel + ' input[type="password"]') !== null, true);
  const remaining = await listSaved(page);
  assert.equal((await remaining.json()).credentials.length, 0);

  step("PEM credential and SSH session");
  await page.select(panel + " select", "key");
  const pem = await page.$(panel + ' input[type="file"][accept=".pem,.key,.rsa,.txt"]');
  assert.ok(pem, "PEM picker unavailable");
  await pem.uploadFile(keyFile);
  await text(page, "已在瀏覽器記憶體讀取私鑰");
  const keyId = await save(page, "CI PEM");
  await verify(page, keyId);
  await assertNotPersisted(page);

  const shell = await request(page, "/api/ssh/sessions", "POST",
    () => button(page, "建立 Rust SSH 終端機"), 201);
  assertReference(shell, keyId);
  const shellData = await shell.json();
  assert.ok(shellData.connection_id);
  step("session inventory: operator and viewer role boundaries");
  const inventory = "[data-rust-session-inventory]";
  async function refreshInventory(target, expectedStatus, expectedState) {
    await target.click('.activity-item[title="Settings"]');
    await target.click('[data-settings-section="sessions"]');
    await target.waitForSelector(inventory, {visible:true});
    const response = await request(target, "/api/sessions", "GET",
      () => target.click(inventory + " button"), expectedStatus);
    await target.waitForSelector(inventory + '[data-status="' + expectedState + '"]');
    return response;
  }
  const operatorInventory = await refreshInventory(page, 200, "ready");
  const visible = (await operatorInventory.json()).sessions;
  assert.ok(visible.length > 0, "Operator must see a live SSH session");
  assert.ok(visible.every(item => item.type === "ssh" && !Object.hasOwn(item, "connection_id")));
  const rendered = await page.evaluate(selector =>
    Array.from(document.querySelectorAll(selector + " [data-session-id]"),
      el => el.getAttribute("data-session-id")).sort(), inventory);
  assert.deepEqual(rendered, visible.map(item => item.id).sort());
  const deniedViewer = await openPanel(process.env.E2E_VIEWER_TOKEN, "viewer");
  await refreshInventory(deniedViewer.page, 403, "denied");
  assert.equal(await deniedViewer.page.$(inventory + " [data-session-id]"), null);
  await deniedViewer.context.close();
  await context.close();
  console.log("PASS: browser vault, resumable SFTP interruption/recovery/range download/cleanup, ownership and SSH");
} catch (error) {
  // Report the stage only; never dump DOM, storage, request bodies or keys.
  console.error("Browser E2E failed at stage: " + stage);
  throw error;
} finally {
  await browser.close();
}
