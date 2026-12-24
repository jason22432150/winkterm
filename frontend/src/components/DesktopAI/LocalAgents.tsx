import {useAppDialog} from "@/lib/appConfirmation";
import { useCallback, useEffect, useRef, useState } from "react";
import { desktopRequest } from "./Models";
import {FieldTag,ActionNeeds} from "./RequiredField";
import {localRequirements} from "./requirements";
import { getAccessKey } from "@/lib/auth";
import { Terminal as XTerm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";

type Provider = "codex" | "cursor" | "claude";
type ProviderInfo = { provider: Provider; names: string[]; candidates?:string[]; available: boolean; version?: string; path?: string; run_supported: boolean; mode: "read_only" | "interactive" };
type Project = { id: string; path: string };
type Task = { id: string; provider: Provider; project_id: string; model: string; state: string; answer?: string; can_resume: boolean; mode: "read_only" | "interactive" };
type Inventory = { providers: ProviderInfo[]; projects: Project[]; tasks: Task[] };
type Login = { executable: string; cwd: string; args: string[]; env: Record<string, string> };
const base = "/api/desktop-ai/agents";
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
  const [prompt, setPrompt] = useState("");
  const [task, setTask] = useState<Task | null>(null);
  const [login, setLogin] = useState<Login | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [pollError, setPollError] = useState(false);
  const selected = inventory?.providers.find(p => p.provider === provider);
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
  const missing=localRequirements(selected,project,model,prompt);
  const needs:Record<string,string>={verified:tr("verify the installed CLI","驗證已安裝的 CLI"),unsupported:tr("choose a supported provider","選擇此平台支援的提供者"),project:tr("select an approved project","選取已授權的專案"),model:tr("enter the exact model ID","輸入確切模型 ID"),prompt:tr("enter the task","輸入任務內容")};
  return <section className="ai-required-panel ai-local-agent-panel">
    <h3 className="font-semibold">{tr("Official local agent CLI", "本機官方 Agent CLI")}</h3>
    <p>{tr("Only inside the desktop app. Explicit project/model. Codex uses read-only sandbox and final-result polling; Cursor and Claude use their real interactive terminal, with vendor permissions. No automatic installation, login or approvals.", "僅桌面版可使用。須選擇專案與模型。Codex 使用唯讀沙箱與結果輪詢；Cursor、Claude 使用真實官方互動終端機及其權限機制。不會自動安裝、登入或核准。")}</p>
    <label className="block">{tr("Provider", "提供者")}<FieldTag zh={zh}/>
      <select className="settings-select" value={provider} aria-required="true" disabled={disabled}
        onChange={event => { setProvider(event.target.value as Provider);setExecutable("");setLogin(null); }}>
        {Object.entries(labels).map(([id, text]) => <option key={id} value={id}>{text}</option>)}
      </select>
    </label>
    <label className="block">{tr("Trusted installed CLI absolute path", "已安裝且信任的 CLI 絕對路徑")}<FieldTag zh={zh} kind="verify"/>
      <input className="settings-input" value={executable} disabled={disabled}
        aria-describedby="cli-path-hint" placeholder={selected?.path || "/path/to/" + (selected?.names[0] || provider)} onChange={event=>setExecutable(event.target.value)} />
    </label>
    <p id="cli-path-hint" className="ai-field-hint">{tr("Enter or choose this path to verify the CLI. An already verified CLI does not need to be entered again.","驗證 CLI 時請輸入或選取路徑；已驗證的 CLI 啟動任務時不用重填。")}</p>
    {!!selected?.candidates?.length && <label>{tr("Detected executable paths (verify before use)", "偵測到的執行檔（使用前驗證）")}<FieldTag zh={zh} kind="optional"/>
      <select className="settings-select" value={selected.candidates.includes(executable)?executable:""} onChange={e=>setExecutable(e.target.value)} disabled={disabled}>
        <option value="">{tr("Choose a path", "選擇路徑")}</option>
        {selected.candidates.map(path=><option key={path}>{path}</option>)}
      </select>
    </label>}
    <button className="settings-btn settings-btn-secondary" disabled={disabled || !executable.trim()} onClick={async()=>{
      if (disabled||!await confirm(tr("Run --version on this trusted executable? Only choose the official CLI you installed.", "確認在這個信任的程式執行 --version？請只選你安裝的官方 CLI。"),{title:tr("Verify installed CLI","驗證已安裝 CLI"),detail:labels[provider]+"\n"+executable,confirmLabel:tr("Verify","確認驗證")})) return;
      void perform(async()=>{ await request(base+"/discover","POST",{provider,path:executable,confirmed:true}); await refresh();setLogin(null); });
    }}>{tr("Verify installed CLI", "驗證已安裝 CLI")}</button>
    <p>{selected?.available ? tr("Version: ", "版本：")+selected.version : tr("Not verified", "尚未驗證")}</p>
    {selected?.available && <button className="settings-btn settings-btn-secondary" disabled={disabled} onClick={()=>void perform(async()=>{
      const response=await request<Login>(base+"/login","POST",{provider});setLogin(response);
    })}>{tr("Show isolated manual login", "顯示獨立帳戶手動登入指令")}</button>}
    {login && <div>
      <p>{tr("Run this in your trusted local terminal if you want to sign in. This keeps credentials in the app-specific home. WinkTerm never reads the login files. Vendor keychain behavior may vary.", "若要登入，請自行在信任的本機終端執行以下指令。它使用 App 專用家目錄，WinkTerm 不會讀取登入檔案；各廠商鑰匙圈行為可能不同。")}</p>
      <pre className="whitespace-pre-wrap break-all border rounded p-2 select-text">{manualLoginCommand(login)}</pre>
      <button className="settings-btn settings-btn-secondary" onClick={()=>void perform(async()=>{await navigator.clipboard.writeText(manualLoginCommand(login));})}>{tr("Copy command", "複製指令")}</button>
    </div>}
    {selected && !selected.run_supported && <p role="status">{tr("This platform does not support starting this native adapter.", "此平台暫不支援啟動這個本機 Agent。")}</p>}
    <label className="block">{tr("Project absolute path", "專案絕對路徑")}<FieldTag zh={zh} kind="register"/>
      <input className="settings-input" value={directory} disabled={disabled} onChange={event=>setDirectory(event.target.value)} aria-describedby="project-path-hint" placeholder="/path/to/project" />
    </label>
    <p id="project-path-hint" className="ai-field-hint">{tr("Enter a path to add a project, or select a previously approved one below.","輸入路徑新增專案，或直接從下方選擇已授權的專案。")}</p>
    <button className="settings-btn settings-btn-secondary" disabled={disabled || !directory.trim()} onClick={async()=>{
      if (disabled||!await confirm(tr("Allow the selected official read-only agent to inspect this project's contents? Model requests may send project content to the provider.", "允許所選的官方唯讀 Agent 檢視此專案內容？模型請求可能傳送專案內容至提供者。"),{title:tr("Select project","選擇專案"),detail:directory,confirmLabel:tr("Allow project","確認授權專案")})) return;
      void perform(async()=>{const response=await request<Project>(base+"/project","POST",{path:directory,confirmed:true});setProject(response.id);await refresh();});
    }}>{tr("Select project", "選擇專案")}</button>
    <label className="block">{tr("Selected project", "已選取專案")}<FieldTag zh={zh}/>
      <select className="settings-select" aria-required="true" disabled={disabled} value={project} onChange={event=>setProject(event.target.value)}>
        <option value="">{tr("Select…","選取…")}</option>
        {inventory?.projects.map(p=><option key={p.id} value={p.id}>{p.path}</option>)}
      </select>
    </label>
    <label className="block">{tr("Exact model ID", "確切模型 ID")}<FieldTag zh={zh}/>
      <input className="settings-input" maxLength={128} aria-required="true" disabled={disabled} value={model} onChange={event=>setModel(event.target.value)}/>
    </label>
    <label className="block">{tr("Task", "任務")}<FieldTag zh={zh}/>
      <textarea aria-required="true" rows={4} maxLength={8192} className="settings-input ai-task-textarea" value={prompt} disabled={disabled} onChange={event=>setPrompt(event.target.value)}/>
    </label>
    <ActionNeeds zh={zh} id="local-start-needs" action={tr("start a task","啟動任務")} items={missing.map(k=>needs[k])}/>
    <button className="settings-btn settings-btn-primary" aria-describedby={missing.length?"local-start-needs":undefined} disabled={disabled || !!missing.length} onClick={async()=>{
      if (disabled||missing.length||!await confirm(selected?.mode==="interactive" ?
        tr("Open the genuine vendor terminal in Ask/plan mode? The CLI may request permission to execute commands or modify files. You must review each prompt yourself. Usage may incur cost.",
          "開啟官方 CLI 的 Ask／plan 模式？CLI 可能要求執行指令或修改檔案。你必須自行審核每個提示，且可能產生用量費用。") :
        tr("Start this read-only vendor model request? This can use your provider quota.", "開始這次唯讀模型請求？可能消耗提供者用量。"),{title:tr("Start task","啟動任務"),detail:[labels[provider],inventory?.projects.find(p=>p.id===project)?.path||project,model,prompt].join("\n"),confirmLabel:tr("Start task","確認啟動任務")})) return;
      void perform(async()=>{const response=await request<Task>(base+"/start","POST",{provider,project_id:project,model,prompt,mode:selected?.mode || "read_only",confirmed:true});setTask(response);await refresh();});
    }}>{selected?.mode==="interactive"?tr("Open official terminal","開啟官方終端機"):tr("Start read-only task","開始唯讀任務")}</button>
    {!!inventory?.tasks.length && <label className="block">{tr("Recent tasks", "近期任務")}<FieldTag zh={zh} kind="optional"/>
      <select className="settings-select" value={task?.id || ""} disabled={disabled} onChange={event=>{
        setTask(inventory.tasks.find(t=>t.id===event.target.value)||null);
      }}><option value="">{tr("Select…","選取…")}</option>{inventory.tasks.map(t=><option key={t.id} value={t.id}>{labels[t.provider]} · {t.model} · {t.state}</option>)}</select>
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
        if (disabled||!await confirm(tr("Resume the same project, model and approved CLI? Interactive tasks require manual input in the vendor terminal.", "以相同專案、模型與已驗證 CLI 繼續？互動式任務仍須在官方終端機手動輸入。"),{title:tr("Resume task","繼續任務"),detail:[labels[task.provider],inventory?.projects.find(p=>p.id===task.project_id)?.path||task.project_id,task.model,prompt].join("\n"),confirmLabel:tr("Resume task","確認繼續任務")})) return;
        void perform(async()=>{const response=await request<Task>(base+"/"+encodeURIComponent(task.id)+"/resume","POST",{prompt,confirmed:true});setTask(response);await refresh();});
      }}>{tr("Resume with task above", "以上方任務內容繼續")}</button>}
      {task.state==="failed" && <p>{tr("No complete safe result returned. Check your official CLI version, manual login, supported model and sandbox, or output/time limits.", "未收到完整結果。請檢查官方 CLI 版本、手動登入、支援的模型和沙箱，以及輸出／時間限制。")}</p>}
    </div>}
    {error && <p role="alert">{tr("Local agent request failed. Check desktop availability, exact selections, CLI compatibility and limits.", "本機 Agent 請求失敗。請檢查桌面功能、選取內容、CLI 相容性和限制。")}</p>}
  </section>;
}
