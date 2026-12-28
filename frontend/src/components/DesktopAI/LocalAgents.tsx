import {useAppDialog} from "@/lib/appConfirmation";
import { useCallback, useEffect, useRef, useState } from "react";
import { desktopRequest } from "./Models";
import { CodexAccountPanel,useCodexAccount } from "./CodexAccount";
import {FieldTag,ActionNeeds} from "./RequiredField";
import {localRequirements} from "./requirements";
import { getAccessKey } from "@/lib/auth";
import { Terminal as XTerm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";

type Provider = "codex" | "cursor" | "claude";
type ProviderInfo = { provider: Provider; chat_selection?:string|null;chat_capability?:string; names: string[]; candidates?:string[]; recent_models?:string[]; vendor_aliases?:string[]; available: boolean; version?: string; path?: string; run_supported: boolean; native_terminal_available?:boolean; mode: "read_only" | "interactive" };
type Project = { id: string; path: string };
type Task = { id: string; provider: Provider; project_id: string; model: string; state: string; answer?: string; can_resume: boolean; mode: "read_only" | "interactive" };
type Inventory = { native_picker?:boolean; providers: ProviderInfo[]; projects: Project[]; tasks: Task[] };
type Login = { executable: string; cwd: string; args: string[]; env: Record<string, string> };
const base = "/api/desktop-ai/agents";
const vendorDefault="__vendor_default__";
const labels: Record<Provider, string> = { codex: "Codex CLI", cursor: "Cursor CLI", claude: "Claude Code" };
function quote(value: string): string { return "'" + value.replace(/'/g, "'\\''") + "'"; }
export function manualLoginCommand(login: Login): string {
  return "cd " + quote(login.cwd) + " && env -i " +
    Object.entries(login.env).map(([key, value]) => quote(key + "=" + value)).join(" ") +
    " " + [login.executable, ...login.args].map(quote).join(" ");
}
type Request = <T>(path: string, method?: string, body?: unknown, signal?: AbortSignal) => Promise<T>;
type BoundIdentity = { origin: string; token: string };
type Frame = { offset: number; next: number; data: string; active: boolean; outcome: string };
/** True vendor PTY. Render with xterm, not HTML, no link/clipboard addons,
 * no automated permission answers. Only a user's terminal keystrokes enter. */
function VendorTerminal({ id, zh, request }: { id: string; zh: boolean; request: Request }) {
  const mount = useRef<HTMLDivElement>(null);
  const [error,setError] = useState(false);
  useEffect(() => {
    if (!mount.current) return;
    const term = new XTerm({ cols: 90, rows: 26, fontSize: 12, scrollback: 500, cursorBlink: true });
    term.open(mount.current);
    term.focus();
    let alive=true, active=true, offset=0;
    const controller=new AbortController();
    let timeout: ReturnType<typeof setTimeout>;
    let pending=Promise.resolve();
    let queued=0;
    const data=term.onData(text=>{
      if (!alive || !active) return;
      // No unbounded network/input queue or silent dropped keystrokes.
      if (new TextEncoder().encode(text).length>4096 || queued>=32) { setError(true); return; }
      queued++;
      pending=pending.then(async()=>{
        if (!alive || !active) return;
        try { await request(base+"/"+encodeURIComponent(id)+"/input","POST",{text},controller.signal); if (alive) setError(false); }
        catch { if (alive) setError(true); }
      }).finally(()=>{queued--;});
    });
    const poll=async()=>{
      try {
        const frame=await request<Frame>(base+"/"+encodeURIComponent(id)+"/terminal?offset="+offset,"GET",undefined,controller.signal);
        if (!alive)return;
        if (frame.offset>offset) { term.reset(); term.writeln("[Earlier terminal output expired]"); }
        const bytes=Uint8Array.from(atob(frame.data), c=>c.charCodeAt(0));
        if (bytes.length) term.write(bytes);
        offset=frame.next;
        active=frame.active;
        setError(false);
        if (!active) { term.options.disableStdin=true; return; }
      } catch { if (alive) setError(true); }
      if (alive)timeout=setTimeout(poll,250);
    };
    void poll();
    return()=>{alive=false;active=false;controller.abort();clearTimeout(timeout);data.dispose();term.dispose();};
  },[id,request]);
  return <div className="space-y-2">
    <p>{zh?"這是真實的官方 CLI 終端機。請等到輸入提示出現才貼上任務。登入、信任、寫入與指令核准都由你直接在官方介面確認；WinkTerm 不會代答。":"This is the real vendor CLI terminal. Paste your task only at its prompt. Sign-in, trust, writes and command approvals remain in your hands; WinkTerm never answers them automatically."}</p>
    <div ref={mount} className="overflow-x-auto border rounded" aria-label={zh?"官方 Agent 互動終端機":"Official interactive agent terminal"}/>
    {error && <p role="alert">{zh?"終端連線或輸入暫時失敗。先確認畫面狀態，不要重複送出可能的核准按鍵。":"Terminal connection or input failed. Check the displayed state before repeating any approval keystroke."}</p>}
  </div>;
}
export default function LocalAgents({ zh }: { zh: boolean }) {
  const tr = (english: string, chinese: string) => zh ? chinese : english;
  const {confirm}=useAppDialog(zh?"zh":"en");
  const identity=useRef<BoundIdentity|null>(null);
  const request=useCallback(async function<T>(path:string,method="GET",body?:unknown,signal?:AbortSignal):Promise<T> {
    const expected=identity.current;
    if (!expected || !expected.token || window.location.origin!==expected.origin || getAccessKey()!==expected.token) throw new Error("Desktop identity changed");
    const result=await desktopRequest<T>(path,method,body,signal);
    if (identity.current!==expected || getAccessKey()!==expected.token || window.location.origin!==expected.origin) throw new Error("Desktop identity changed");
    return result;
  },[]);
  const [inventory, setInventory] = useState<Inventory | null>(null);
  const [provider, setProvider] = useState<Provider>("codex");
  const [executable, setExecutable] = useState("");
  const [directory, setDirectory] = useState("");
  const [project, setProject] = useState("");
  const [model, setModel] = useState("");
  const [customModel,setCustomModel]=useState(false);
  const [catalog,setCatalog]=useState<string[]>([]);
  const [catalogNote,setCatalogNote]=useState("");
  const [prompt, setPrompt] = useState("");
  const [task, setTask] = useState<Task | null>(null);
  const [login, setLogin] = useState<Login | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [pollError, setPollError] = useState(false);
  const selected = inventory?.providers.find(p => p.provider === provider);
  const nativeOnly=selected?.native_terminal_available===true;
  const verified=!!selected?.available&&(!executable||executable===selected.path);
  const account=useCodexAccount(provider==="codex"&&verified&&selected?.chat_capability==="text_only"?selected.chat_selection:undefined);
  const accountConnected=provider!=="codex"||selected?.chat_capability!=="text_only"||account.state==="connected";
  const paths=[...new Set([...(selected?.path?[selected.path]:[]),...(selected?.candidates||[])])];
  const pathValue=executable||selected?.path||(nativeOnly?paths[0]:"")||"";
  const choices=[...new Set([...(selected?.vendor_aliases||[]),...catalog,...(selected?.recent_models||[])])];
  const modelLabel=(id:string)=>id===vendorDefault?tr("Vendor default (chosen by CLI)","使用官方 CLI 預設模型"):id;
  const changeExecutable=(value:string)=>{setExecutable(value);setLogin(null);setCatalog([]);setCatalogNote("");setModel("");setCustomModel(false);};

  const running = task?.state === "running" || task?.state === "cancelling";
  const refresh = useCallback(async (signal?:AbortSignal) => { const data=await request<Inventory>(base,"GET",undefined,signal); if (!signal?.aborted) setInventory(data); }, [request]);
  useEffect(() => {
    const controller=new AbortController();
    identity.current={origin:window.location.origin,token:getAccessKey()};
    void refresh(controller.signal).catch(() => {if(!controller.signal.aborted)setError(true);});
    return()=>{identity.current=null;controller.abort();};
  }, [refresh]);
  useEffect(() => {
    if (!task?.id || !running) return;
    let active = true;
    const controller=new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      try {
        const response=await request<Task>(base + "/" + encodeURIComponent(task.id),"GET",undefined,controller.signal);
        if (active) { setPollError(false); setTask(response); }
      } catch { if (active) setPollError(true); }
      if (active) timer=setTimeout(poll, 1000);
    };
    timer=setTimeout(poll, 1000);
    return () => { active=false;controller.abort();clearTimeout(timer); };
  }, [task?.id, running,request]);
  async function perform(fn: () => Promise<void>) {
    if (busy) return;
    setBusy(true); setError(false);
    try { await fn(); } catch { setError(true); } finally { setBusy(false); }
  }
  const disabled = busy || running;
  const missing=localRequirements(selected?{...selected,available:verified}:undefined,project,model,prompt);
  if(verified&&!accountConnected)missing.push("account");
  const needs:Record<string,string>={account:tr("connect to Codex","連接 Codex 帳號"),verified:tr("verify the installed CLI","驗證已安裝的 CLI"),unsupported:tr("choose a supported provider","選擇此平台支援的提供者"),project:tr("select an approved project","選取已授權的專案"),model:tr("select a model or enter a custom ID","選取模型或輸入自訂模型 ID"),prompt:tr("enter the task","輸入任務內容")};
  return <section className="ai-required-panel ai-local-agent-panel">


    <fieldset className="rust-step"><legend>{tr("1 · Connect an agent","1 · 連接代理")}</legend>
    <label className="block rust-field"><span>{tr("Provider", "提供者")}<FieldTag zh={zh}/></span>
      <select data-local-provider className="settings-select" value={provider} aria-required="true" disabled={disabled}
        onChange={event => { setProvider(event.target.value as Provider);changeExecutable(""); }}>
        {Object.entries(labels).map(([id, text]) => <option key={id} value={id}>{text}</option>)}
      </select>
    </label>
    <label className="block rust-field"><span>{tr("Installed CLI location", "已安裝 CLI 位置")}<FieldTag zh={zh} kind="verify"/></span>
      <select data-cli-path-select className="settings-select" value={paths.includes(pathValue)?pathValue:""} onChange={e=>changeExecutable(e.target.value)} disabled={disabled||!paths.length}>
        <option value="">{paths.length?tr("Choose a detected path", "選擇偵測到的路徑"):tr("No automatically detected CLI", "沒有自動偵測到 CLI")}</option>
        {paths.map(path=><option key={path} value={path}>{path}{path===selected?.path&&selected.available?tr(" · verified"," · 已驗證"):""}</option>)}
      </select>
    </label>
    <div className="settings-inline-actions">
      <button type="button" className="settings-btn settings-btn-secondary" disabled={disabled||!inventory} onClick={()=>void perform(()=>refresh())}>{tr("Rescan installed CLI","重新偵測已安裝 CLI")}</button>
      <button type="button" data-browse-executable className="settings-btn settings-btn-secondary" disabled={disabled||!inventory?.native_picker}
        onClick={()=>void perform(async()=>{const result=await request<{path:string|null}>(base+"/pick-path","POST",{kind:"executable",provider,confirmed:true});if(result.path)changeExecutable(result.path);})}>{tr("Browse executable…","瀏覽執行檔…")}</button>
    {!nativeOnly&&<button className="settings-btn settings-btn-secondary" disabled={disabled || !executable.trim()} onClick={async()=>{
      if (disabled||nativeOnly||!await confirm(tr("Run --version on this trusted executable? Only choose the official CLI you installed.", "確認在這個信任的程式執行 --version？請只選你安裝的官方 CLI。"),{title:tr("Verify installed CLI","驗證已安裝 CLI"),detail:labels[provider]+"\n"+executable,confirmLabel:tr("Verify","確認驗證")})) return;
      void perform(async()=>{ const result=await request<{path:string}>(base+"/discover","POST",{provider,path:executable,confirmed:true});changeExecutable(result.path);await refresh();window.dispatchEvent(new Event("winkterm:cli-verified")); });
    }}>{tr("Verify installed CLI", "驗證已安裝 CLI")}</button>}
    </div>
    {!nativeOnly&&!inventory?.native_picker&&<p className="ai-field-hint">{tr("Native browsing is not available on this platform. Choose a detected path or enter an absolute path below.","此平台沒有原生瀏覽功能；可選擇偵測到的路徑或手動輸入絕對路徑。")}</p>}
    {!nativeOnly&&<details className="rust-advanced" open={!inventory?.native_picker||undefined}><summary>{tr("Enter a CLI path manually","手動輸入 CLI 路徑")}</summary>
    <label className="block rust-field"><span>{tr("Manual CLI path (if not listed)", "手動 CLI 路徑（清單沒有時）")}<FieldTag zh={zh} kind="optional"/></span>
      <input data-cli-path-input className="settings-input" value={executable} disabled={disabled}
        aria-describedby="cli-path-hint" placeholder={selected?.path || "/path/to/" + (selected?.names[0] || provider)} onChange={event=>changeExecutable(event.target.value)} />
    </label>
    </details>}
    {executable&&!paths.includes(executable)&&<p className="ai-field-hint">{tr("Selected path: ","已選路徑：")}{executable}</p>}
    <p id="cli-path-hint" className="ai-field-hint">{nativeOnly?tr("Detected locations are not verified or executed. Use your own trusted CLI from the local terminal.","偵測僅顯示路徑，並未驗證或執行。請從本機終端使用你信任的 CLI。"):tr("Selecting a path does not trust or run it. Verify the exact official executable before starting.","選擇路徑不會自動信任或執行；啟動前仍須驗證確切的官方執行檔。")}</p>

    <p className="rust-agent-status">{nativeOnly?(paths.length?tr("Launcher location detected · uses the existing local terminal and CLI account","已偵測到啟動檔位置 · 使用本機終端機及現有 CLI 帳號"):tr("No launcher found; check agent --version in a local shell","尚未偵測到啟動檔，請在本機終端確認 agent --version")):verified?(selected?.version?tr("Verified · version ","已驗證 · 版本 ")+selected.version:tr("Verified executable","執行檔已驗證")):tr("Selected executable not verified", "所選執行檔尚未驗證")}</p>
    {provider==="codex"&&verified&&selected?.chat_capability==="text_only"&&<CodexAccountPanel account={account} zh={zh} disabled={disabled}/>}
    {verified && selected?.run_supported && <details>
      <summary>{tr("Advanced login options","進階登入選項")}</summary>
      <button type="button" className="settings-btn settings-btn-secondary" disabled={disabled} onClick={()=>void perform(async()=>{
        const response=await request<Login>(base+"/login","POST",{provider});setLogin(response);
      })}>{tr("Show isolated manual login", "顯示獨立帳戶手動登入指令")}</button>
    {login && <div>
      <p>{tr("Run this in your trusted local terminal if you want to sign in. This keeps credentials in the app-specific home. WinkTerm never reads the login files. Vendor keychain behavior may vary.", "若要登入，請自行在信任的本機終端執行以下指令。它使用 App 專用家目錄，WinkTerm 不會讀取登入檔案；各廠商鑰匙圈行為可能不同。")}</p>
      <pre className="whitespace-pre-wrap break-all border rounded p-2 select-text">{manualLoginCommand(login)}</pre>
      <button className="settings-btn settings-btn-secondary" onClick={()=>void perform(async()=>{await navigator.clipboard.writeText(manualLoginCommand(login));})}>{tr("Copy command", "複製指令")}</button>
    </div>}
    </details>}
    {selected && !selected.run_supported && <p role="status">{nativeOnly?tr("Use right Chat → Cursor CLI → select your local terminal. No separate sign-in is needed if the CLI is already authenticated.","請在右側 Chat 選擇 Cursor CLI，再選擇本機終端機。若 CLI 已登入，不必另外登入。"):tr("This platform does not support starting this native adapter.", "此平台暫不支援啟動這個本機 Agent。")}</p>}
    </fieldset>
    <fieldset className="rust-step"><legend>{tr("2 · Select project and model","2 · 選擇專案與模型")}</legend>
    <label className="block rust-field"><span>{tr("Approved project", "已授權專案")}<FieldTag zh={zh}/></span>
      <select data-project-select className="settings-select" aria-required="true" disabled={disabled} value={project} onChange={event=>setProject(event.target.value)}>
        <option value="">{inventory?.projects.length?tr("Choose project…","選取專案…"):tr("No approved project yet","尚未授權專案")}</option>
        {inventory?.projects.map(p=><option key={p.id} value={p.id}>{p.path}</option>)}
      </select>
    </label>
    <div className="settings-inline-actions">
    <button type="button" data-browse-project className="settings-btn settings-btn-secondary" disabled={disabled||!inventory?.native_picker}
      onClick={()=>void perform(async()=>{const result=await request<{path:string|null}>(base+"/pick-path","POST",{kind:"project",provider:null,confirmed:true});if(result.path)setDirectory(result.path);})}>{tr("Browse project folder…","瀏覽專案資料夾…")}</button>
    <button className="settings-btn settings-btn-secondary" disabled={disabled || !directory.trim()} onClick={async()=>{
      if (disabled||!await confirm(tr("Allow the selected official read-only agent to inspect this project's contents? Model requests may send project content to the provider.", "允許所選的官方唯讀 Agent 檢視此專案內容？模型請求可能傳送專案內容至提供者。"),{title:tr("Select project","選擇專案"),detail:directory,confirmLabel:tr("Allow project","確認授權專案")})) return;
      void perform(async()=>{const response=await request<Project>(base+"/project","POST",{path:directory,confirmed:true});setProject(response.id);await refresh();});
    }}>{tr("Approve selected folder", "授權所選資料夾")}</button>
    </div>
    <details className="rust-advanced" open={!inventory?.native_picker||undefined}><summary>{tr("Enter a project path manually","手動輸入專案路徑")}</summary>
    <label className="block rust-field"><span>{tr("New project location (manual fallback)", "新專案位置（亦可手動輸入）")}<FieldTag zh={zh} kind="register"/></span>
      <input data-project-path-input className="settings-input" value={directory} disabled={disabled} onChange={event=>setDirectory(event.target.value)} aria-describedby="project-path-hint" placeholder="/path/to/project" />
    </label>
    </details>
    {directory&&<p className="ai-field-hint">{tr("Folder to approve: ","待授權資料夾：")}{directory}</p>}
    <p id="project-path-hint" className="ai-field-hint">{tr("Browse or enter the directory, then explicitly approve it. Cancel leaves your selection unchanged.","瀏覽或輸入資料夾後，仍須明確授權。取消不會變更目前選擇。")}</p>

    <label className="block rust-field"><span>{tr("Model", "模型")}<FieldTag zh={zh}/></span>
      <select data-local-model-select className="settings-select" aria-required="true" disabled={disabled} value={customModel?"custom":model===vendorDefault?"default":choices.includes(model)?"model-"+choices.indexOf(model):""} onChange={event=>{
        const value=event.target.value;setCustomModel(value==="custom");setModel(value==="default"?vendorDefault:value.startsWith("model-")?choices[Number(value.slice(6))]||"":"");
      }}>
        <option value="">{tr("Select model…","選擇模型…")}</option>
        <option value="default">{modelLabel(vendorDefault)}</option>
        {choices.map((id,i)=><option key={id} value={"model-"+i}>{id}{selected?.vendor_aliases?.includes(id)?tr(" · official alias"," · 官方別名"):catalog.includes(id)?tr(" · vendor catalog"," · 官方清單"):tr(" · previously completed"," · 先前完成的任務")}</option>)}
        <option value="custom">{tr("Custom model ID","自訂模型 ID")}</option>
      </select>
    </label>
    {customModel&&<label>{tr("Exact custom model ID","確切自訂模型 ID")}<input data-custom-model className="settings-input" maxLength={128} aria-required="true" disabled={disabled} value={model} onChange={event=>setModel(event.target.value)}/></label>}
    <button type="button" className="settings-btn settings-btn-secondary" data-load-cli-models disabled={disabled||!verified||!accountConnected} onClick={async()=>{
      if(!await confirm(tr("Ask this verified official CLI for its model catalog? The vendor may contact its account service; no inference task will be submitted.","向已驗證官方 CLI 查詢模型清單？官方程式可能連線至帳戶服務，不會送出推理任務。"),{title:tr("Load model catalog","取得模型清單"),detail:labels[provider],confirmLabel:tr("Load models","確認取得模型")}))return;
      void perform(async()=>{const response=await request<{models:string[];source:string}>(base+"/model-catalog","POST",{provider,selection:provider==="codex"?selected?.chat_selection??undefined:undefined,confirmed:true});setCatalog(response.models);setCatalogNote(response.models.length?tr("Model catalog received. Access may depend on your account; select an ID.","已取得模型清單；實際可用性仍依帳戶權限，請選取 ID。"):tr("No confirmed model list available. Use vendor default or enter an exact custom ID.","未取得可確認的模型清單；可選官方預設或輸入確切自訂 ID。"));if(!customModel&&model!==vendorDefault&&!response.models.includes(model)&&!selected?.vendor_aliases?.includes(model)&&!selected?.recent_models?.includes(model))setModel("");});
    }}>{tr("Load official CLI models","取得官方 CLI 模型")}</button>
    <p role="status" className="ai-field-hint">{catalogNote||tr("The default is resolved by the verified CLI. Account access is checked by the vendor, not assumed by WinkTerm.","預設模型由已驗證 CLI 決定；實際帳戶權限由官方服務檢查。")}</p>
    </fieldset>
    <details className="rust-advanced"><summary>{tr("Permissions and how tasks run","權限與執行方式")}</summary>
    <p>{tr("Only inside the desktop app. Explicit project/model. Codex uses read-only sandbox and final-result polling; Cursor and Claude use their real interactive terminal, with vendor permissions. Sign-in requires your explicit action; installation and approvals are never automated.", "僅桌面版可使用。須選擇專案與模型。Codex 使用唯讀沙箱與結果輪詢；Cursor、Claude 使用真實官方互動終端機及其權限機制。登入需由你明確操作；不會自動安裝或核准。")}</p>
    </details>
    <fieldset className="rust-step"><legend>{tr("3 · Task and status","3 · 任務與狀態")}</legend>
    <label className="block rust-field"><span>{tr("Task", "任務")}<FieldTag zh={zh}/></span>
      <textarea aria-required="true" rows={4} maxLength={8192} className="settings-input ai-task-textarea" value={prompt} disabled={disabled} onChange={event=>setPrompt(event.target.value)}/>
    </label>
    <ActionNeeds zh={zh} id="local-start-needs" action={tr("start a task","啟動任務")} items={missing.map(k=>needs[k])}/>
    <button className="settings-btn settings-btn-primary" aria-describedby={missing.length?"local-start-needs":undefined} disabled={disabled || !!missing.length} onClick={async()=>{
      if (disabled||missing.length||!await confirm(selected?.mode==="interactive" ?
        tr("Open the genuine vendor terminal in Ask/plan mode? The CLI may request permission to execute commands or modify files. You must review each prompt yourself. Usage may incur cost.",
          "開啟官方 CLI 的 Ask／plan 模式？CLI 可能要求執行指令或修改檔案。你必須自行審核每個提示，且可能產生用量費用。") :
        tr("Start this read-only vendor model request? This can use your provider quota.", "開始這次唯讀模型請求？可能消耗提供者用量。"),{title:tr("Start task","啟動任務"),detail:[labels[provider],inventory?.projects.find(p=>p.id===project)?.path||project,modelLabel(model),prompt].join("\n"),confirmLabel:tr("Start task","確認啟動任務")})) return;
      void perform(async()=>{const response=await request<Task>(base+"/start","POST",{provider,project_id:project,model,prompt,mode:selected?.mode || "read_only",confirmed:true});setTask(response);await refresh();});
    }}>{selected?.mode==="interactive"?tr("Open official terminal","開啟官方終端機"):tr("Start read-only task","開始唯讀任務")}</button>
    {!!inventory?.tasks.length && <label className="block rust-field"><span>{tr("Recent tasks", "近期任務")}<FieldTag zh={zh} kind="optional"/></span>
      <select className="settings-select" value={task?.id || ""} disabled={disabled} onChange={event=>{
        setTask(inventory.tasks.find(t=>t.id===event.target.value)||null);
      }}><option value="">{tr("Select…","選取…")}</option>{inventory.tasks.map(t=><option key={t.id} value={t.id}>{labels[t.provider]} · {modelLabel(t.model)} · {t.state}</option>)}</select>
    </label>}
    {task && <div aria-live="polite" className="space-y-2">
      <p>{tr("Task status: ", "任務狀態：")}{({running:tr("Running","進行中"),cancelling:tr("Stopping","停止中"),cancelled:tr("Cancelled","已取消"),completed:tr("Completed","已完成"),failed:tr("Failed","失敗"),cleanup_failed:tr("Cleanup could not be verified","未能驗證程序清理"),disconnected:tr("Disconnected, stopped","已斷線停止"),timeout:tr("Timed out","已逾時")} as Record<string,string>)[task.state] || task.state}</p>
      {pollError && <p role="alert">{tr("Status unavailable; retrying. This does not mean the task has stopped.","暫時無法讀取狀態，正在重試。這不代表任務已停止。")}</p>}
      {running && <button className="settings-btn settings-btn-secondary" disabled={busy || task.state==="cancelling"} onClick={()=>void perform(async()=>{const response=await request<Task>(base+"/"+encodeURIComponent(task.id)+"/cancel","POST");setTask(response);})}>{tr("Cancel", "取消")}</button>}
      {task.mode==="interactive" && <>
        <button className="settings-btn settings-btn-secondary" disabled={!prompt.trim()} onClick={()=>void perform(async()=>{await navigator.clipboard.writeText(prompt);})}>{tr("Copy task for manual paste","複製任務以手動貼上")}</button>
        <VendorTerminal key={task.id} id={task.id} zh={zh} request={request}/>
        {task.provider==="cursor" && <p>{tr("Use the vendor's own /resume picker within this terminal when needed. WinkTerm does not guess a Cursor chat ID.", "需要時請在官方終端機使用 /resume 選單；WinkTerm 不會猜測 Cursor 對話 ID。")}</p>}
      </>}
      {task.answer && <pre className="whitespace-pre-wrap break-words border rounded p-2 select-text">{task.answer}</pre>}
      {task.can_resume && <button className="settings-btn settings-btn-secondary" disabled={disabled || !prompt.trim()} onClick={async()=>{
        if (disabled||!await confirm(tr("Resume the same project, model and approved CLI? Interactive tasks require manual input in the vendor terminal.", "以相同專案、模型與已驗證 CLI 繼續？互動式任務仍須在官方終端機手動輸入。"),{title:tr("Resume task","繼續任務"),detail:[labels[task.provider],inventory?.projects.find(p=>p.id===task.project_id)?.path||task.project_id,modelLabel(task.model),prompt].join("\n"),confirmLabel:tr("Resume task","確認繼續任務")})) return;
        void perform(async()=>{const response=await request<Task>(base+"/"+encodeURIComponent(task.id)+"/resume","POST",{prompt,confirmed:true});setTask(response);await refresh();});
      }}>{tr("Resume with task above", "以上方任務內容繼續")}</button>}
      {task.state==="failed" && <p>{tr("No complete safe result returned. Check your official CLI version, manual login, supported model and sandbox, or output/time limits.", "未收到完整結果。請檢查官方 CLI 版本、手動登入、支援的模型和沙箱，以及輸出／時間限制。")}</p>}
    </div>}
    </fieldset>
    {error && <p role="alert">{tr("Local agent request failed. Check desktop availability, exact selections, CLI compatibility and limits.", "本機 Agent 請求失敗。請檢查桌面功能、選取內容、CLI 相容性和限制。")}</p>}
  </section>;
}
