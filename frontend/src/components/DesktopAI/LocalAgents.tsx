import { useCallback, useEffect, useState } from "react";
import axios from "@/lib/axios";

type Provider = "codex" | "cursor" | "claude";
type ProviderInfo = { provider: Provider; names: string[]; available: boolean; version?: string; path?: string; run_supported: boolean };
type Project = { id: string; path: string };
type Task = { id: string; provider: Provider; project_id: string; model: string; state: string; answer?: string; can_resume: boolean };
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
export default function LocalAgents({ zh }: { zh: boolean }) {
  const tr = (english: string, chinese: string) => zh ? chinese : english;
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
  const refresh = useCallback(async () => { const response=await axios.get<Inventory>(base); setInventory(response.data); }, []);
  useEffect(() => { void refresh().catch(() => setError(true)); }, [refresh]);
  useEffect(() => {
    if (!task?.id || !running) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      try {
        const response=await axios.get<Task>(base + "/" + task.id);
        if (active) { setPollError(false); setTask(response.data); }
      } catch { if (active) setPollError(true); }
      if (active) timer=setTimeout(poll, 1000);
    };
    timer=setTimeout(poll, 1000);
    return () => { active=false;clearTimeout(timer); };
  }, [task?.id, running]);
  async function perform(fn: () => Promise<void>) {
    if (busy) return;
    setBusy(true); setError(false);
    try { await fn(); } catch { setError(true); } finally { setBusy(false); }
  }
  const disabled = busy || running;
  return <section className="space-y-3 p-3 text-sm">
    <h3 className="font-semibold">{tr("Official local agent CLI", "本機官方 Agent CLI")}</h3>
    <p>{tr("Only available inside the desktop app. Explicit project and model required. Read-only Codex sandbox; output is polled after completion, not live token streaming. No automatic installation, login, or shell commands.", "僅桌面版可使用。須明確選擇專案與模型。Codex 使用唯讀沙箱；完成後輪詢結果，不是即時逐字串流。不會自動安裝、登入或執行任意指令。")}</p>
    <label className="block">{tr("Provider", "提供者")}
      <select className="block w-full border rounded p-2 bg-transparent" value={provider} disabled={disabled}
        onChange={event => { setProvider(event.target.value as Provider);setExecutable("");setLogin(null); }}>
        {Object.entries(labels).map(([id, text]) => <option key={id} value={id}>{text}</option>)}
      </select>
    </label>
    <label className="block">{tr("Trusted installed CLI absolute path", "已安裝且信任的 CLI 絕對路徑")}
      <input className="block w-full border rounded p-2 bg-transparent" value={executable} disabled={disabled}
        placeholder={selected?.path || "/path/to/" + (selected?.names[0] || provider)} onChange={event=>setExecutable(event.target.value)} />
    </label>
    <button className="border rounded p-2" disabled={disabled || !executable.trim()} onClick={()=>{
      if (!window.confirm(tr("Run --version on this trusted executable? Only choose the official CLI you installed.", "確認在這個信任的程式執行 --version？請只選你安裝的官方 CLI。"))) return;
      void perform(async()=>{ await axios.post(base+"/discover",{provider,path:executable,confirmed:true}); await refresh();setLogin(null); });
    }}>{tr("Verify installed CLI", "驗證已安裝 CLI")}</button>
    <p>{selected?.available ? tr("Version: ", "版本：")+selected.version : tr("Not verified", "尚未驗證")}</p>
    {selected?.available && <button className="border rounded p-2" disabled={disabled} onClick={()=>void perform(async()=>{
      const response=await axios.post<Login>(base+"/login",{provider});setLogin(response.data);
    })}>{tr("Show isolated manual login", "顯示獨立帳戶手動登入指令")}</button>}
    {login && <div>
      <p>{tr("Run this in your trusted local terminal if you want to sign in. This keeps credentials in the app-specific home. WinkTerm never reads the login files. Vendor keychain behavior may vary.", "若要登入，請自行在信任的本機終端執行以下指令。它使用 App 專用家目錄，WinkTerm 不會讀取登入檔案；各廠商鑰匙圈行為可能不同。")}</p>
      <pre className="whitespace-pre-wrap break-all border rounded p-2 select-text">{manualLoginCommand(login)}</pre>
      <button className="border rounded p-2" onClick={()=>void perform(async()=>{await navigator.clipboard.writeText(manualLoginCommand(login));})}>{tr("Copy command", "複製指令")}</button>
    </div>}
    {selected && !selected.run_supported && <p role="status">{tr("Unattended execution is not supported for this adapter. Use the official interactive CLI with its approval UI (Cursor Ask mode or Claude Code plan mode).", "此提供者暫不支援無人值守執行。請使用官方互動式 CLI 的核准介面（Cursor Ask 模式或 Claude Code plan 模式）。")}</p>}
    <label className="block">{tr("Project absolute path", "專案絕對路徑")}
      <input className="block w-full border rounded p-2 bg-transparent" value={directory} disabled={disabled} onChange={event=>setDirectory(event.target.value)} placeholder="/path/to/project" />
    </label>
    <button className="border rounded p-2" disabled={disabled || !directory.trim()} onClick={()=>{
      if (!window.confirm(tr("Allow the selected official read-only agent to inspect this project's contents? Model requests may send project content to the provider.", "允許所選的官方唯讀 Agent 檢視此專案內容？模型請求可能傳送專案內容至提供者。"))) return;
      void perform(async()=>{const response=await axios.post<Project>(base+"/project",{path:directory,confirmed:true});setProject(response.data.id);await refresh();});
    }}>{tr("Select project", "選擇專案")}</button>
    <label className="block">{tr("Selected project", "已選取專案")}
      <select className="block w-full border rounded p-2 bg-transparent" disabled={disabled} value={project} onChange={event=>setProject(event.target.value)}>
        <option value="">{tr("Select…","選取…")}</option>
        {inventory?.projects.map(p=><option key={p.id} value={p.id}>{p.path}</option>)}
      </select>
    </label>
    <label className="block">{tr("Exact model ID", "確切模型 ID")}
      <input className="block w-full border rounded p-2 bg-transparent" maxLength={128} disabled={disabled} value={model} onChange={event=>setModel(event.target.value)}/>
    </label>
    <label className="block">{tr("Task", "任務")}
      <textarea rows={4} maxLength={8192} className="block w-full border rounded p-2 bg-transparent" value={prompt} disabled={disabled} onChange={event=>setPrompt(event.target.value)}/>
    </label>
    <button className="border rounded p-2" disabled={disabled || !selected?.available || !selected.run_supported || !project || !model.trim() || !prompt.trim()} onClick={()=>{
      if (!window.confirm(tr("Start this read-only vendor model request? This can use your provider quota.", "開始這次唯讀模型請求？可能消耗提供者用量。"))) return;
      void perform(async()=>{const response=await axios.post<Task>(base+"/start",{provider,project_id:project,model,prompt,mode:"read_only",confirmed:true});setTask(response.data);await refresh();});
    }}>{tr("Start read-only task", "開始唯讀任務")}</button>
    {!!inventory?.tasks.length && <label className="block">{tr("Recent tasks", "近期任務")}
      <select className="block w-full border rounded p-2 bg-transparent" value={task?.id || ""} disabled={disabled} onChange={event=>{
        setTask(inventory.tasks.find(t=>t.id===event.target.value)||null);
      }}><option value="">{tr("Select…","選取…")}</option>{inventory.tasks.map(t=><option key={t.id} value={t.id}>{labels[t.provider]} · {t.model} · {t.state}</option>)}</select>
    </label>}
    {task && <div aria-live="polite" className="space-y-2">
      <p>{tr("Task status: ", "任務狀態：")}{({running:tr("Running","進行中"),cancelling:tr("Stopping","停止中"),cancelled:tr("Cancelled","已取消"),completed:tr("Completed","已完成"),failed:tr("Failed","失敗")} as Record<string,string>)[task.state] || task.state}</p>
      {pollError && <p role="alert">{tr("Status unavailable; retrying. This does not mean the task has stopped.","暫時無法讀取狀態，正在重試。這不代表任務已停止。")}</p>}
      {running && <button className="border rounded p-2" disabled={busy || task.state==="cancelling"} onClick={()=>void perform(async()=>{const response=await axios.post<Task>(base+"/"+task.id+"/cancel");setTask(response.data);})}>{tr("Cancel", "取消")}</button>}
      {task.answer && <pre className="whitespace-pre-wrap break-words border rounded p-2 select-text">{task.answer}</pre>}
      {task.can_resume && <button className="border rounded p-2" disabled={disabled || !prompt.trim()} onClick={()=>{
        if (!window.confirm(tr("Resume the same project, model and approved CLI with this task?", "以相同專案、模型與已驗證 CLI 繼續這個任務？"))) return;
        void perform(async()=>{const response=await axios.post<Task>(base+"/"+task.id+"/resume",{prompt,confirmed:true});setTask(response.data);await refresh();});
      }}>{tr("Resume with task above", "以上方任務內容繼續")}</button>}
      {task.state==="failed" && <p>{tr("No complete safe result returned. Check your official CLI version, manual login, supported model and sandbox, or output/time limits.", "未收到完整結果。請檢查官方 CLI 版本、手動登入、支援的模型和沙箱，以及輸出／時間限制。")}</p>}
    </div>}
    {error && <p role="alert">{tr("Local agent request failed. Check desktop availability, exact selections, CLI compatibility and limits.", "本機 Agent 請求失敗。請檢查桌面功能、選取內容、CLI 相容性和限制。")}</p>}
  </section>;
}
