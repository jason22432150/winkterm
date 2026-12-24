"use client";
import {useAppDialog} from "@/lib/appConfirmation";
import { useCallback, useEffect, useRef, useState } from "react";
import { getApiBaseUrl } from "@/lib/config";
import { getAccessKey } from "@/lib/auth";
import {FieldTag,ActionNeeds} from "./RequiredField";
import {cloudRequirements} from "./requirements";

type Agent={id:string;name:string;status:string};
type Run={id:string;status:string;durationMs:number|null};
type Launch={repo:string;branch:string;model:string|null;prompt:string};
type Preview={ticket:string;agent:string;request:Launch;expiresInSeconds:number};
type Usage={totalTokens:number;inputTokens:number|null;outputTokens:number|null};
type Scope={origin:string;key:string};
const active=(s:string)=>["CREATING","RUNNING","WAITING_FOR_BACKGROUND_WORK"].includes(s);
function current():Scope{
  const url=new URL(getApiBaseUrl()||location.origin,location.origin);
  if(url.origin!==location.origin||url.hostname!=="127.0.0.1"||url.protocol!=="http:"||url.username||url.password||url.pathname!=="/"||url.search||url.hash)throw Error("desktop_only");
  const key=getAccessKey();if(!key)throw Error("desktop_only");return {origin:url.origin,key};
}
const known=["browser_unavailable","invalid_input","provider_response","provider_unreachable","provider_denied","provider_not_found","provider_conflict","provider_rate_limit","preview_expired","credential_store","busy","missing_key","desktop_only"];
const errors:Record<string,[string,string]>={
 browser_unavailable:["Browser unavailable. Copy the task URL below instead.","無法開啟預設瀏覽器，請複製下方任務網址。"],invalid_input:["Invalid selection or input.","選擇或輸入格式不正確。"],provider_response:["Unexpected provider response. Check the task list before retrying a launch.","供應商回應異常。如果剛送出任務，請先查看任務清單，避免重複計費。"],
 provider_unreachable:["Provider unavailable. If you just launched, check the list before trying again.","無法確認供應商回應。如果剛啟動任務，請先更新清單，避免重複計費。"],provider_denied:["Check your Cursor API key and repository permissions.","請檢查 Cursor API 金鑰與儲存庫權限。"],provider_not_found:["Task not found.","找不到任務。"],provider_conflict:["Task state changed. Refresh before trying again.","任務狀態已變更，請重新整理。"],provider_rate_limit:["Rate limit reached. Wait before refreshing.","已達供應商頻率限制，請稍後重試。"],preview_expired:["Preview expired or already used. Review again before starting.","預覽已失效或已使用，請重新核對。"],credential_store:["System credential store unavailable; no plaintext fallback.","系統安全儲存服務無法使用；不會改用明文儲存。"],busy:["Too many requests. Try again shortly.","請求過多，請稍後再試。"],missing_key:["Save a Cursor Cloud API key first.","請先儲存 Cursor Cloud API 金鑰。"],desktop_only:["Requires an authorized local desktop session.","僅限已授權的本機桌面版。"]
};
const row="ai-field-row";
const field="settings-input";
const button="settings-btn settings-btn-secondary";
export default function CloudAgents({zh}:{zh:boolean}){
 const t=(en:string,zhText:string)=>zh?zhText:en;
 const {confirm}=useAppDialog(zh?"zh":"en");
 const [token,setToken]=useState(""),[configured,config]=useState(false),[busy,setBusy]=useState(false),[error,err]=useState(""),[note,info]=useState("");
 const [repo,setRepo]=useState(""),[branch,setBranch]=useState("main"),[prompt,setPrompt]=useState(""),[model,setModel]=useState(""),[repos,setRepos]=useState<string[]>([]),[models,setModels]=useState<string[]>([]),[customModel,setCustomModel]=useState(false);
 const [preview,setPreview]=useState<Preview|null>(null),[agents,setAgents]=useState<Agent[]>([]),[selection,select]=useState(""),[runs,setRuns]=useState<Run[]>([]),[usage,setUsage]=useState<Usage|null>(null),[live,setLive]=useState(false),[stopping,stop]=useState("");
 const scope=useRef<Scope|null>(null), lock=useRef(false), control=useRef<AbortController|null>(null);
 const api=useCallback(async<T,>(action:string,data:unknown={}):Promise<T>=>{
   const captured=scope.current;
   function guard(){const next=current();if(!captured||scope.current!==captured||captured.origin!==next.origin||captured.key!==next.key)throw Error("desktop_only");}
   guard();
   const ctrl=new AbortController();control.current=ctrl;const timer=window.setTimeout(()=>ctrl.abort(),41000);
   try{const res=await fetch(new URL("/api/desktop-ai/cloud/"+action,captured!.origin),{method:"POST",headers:{"Content-Type":"application/json","X-Access-Key":captured!.key},credentials:"same-origin",cache:"no-store",redirect:"error",signal:ctrl.signal,body:JSON.stringify(data)});
     guard();const out=await res.json().catch(()=>null);guard();if(!res.ok)throw Error(known.includes(out?.code)?out.code:(res.status===401||res.status===403||res.status===404?"desktop_only":"provider_response"));return out as T;
   }finally{window.clearTimeout(timer);if(control.current===ctrl)control.current=null;}
 },[]);
 const work=useCallback(async(f:()=>Promise<void>)=>{if(lock.current)return;lock.current=true;setBusy(true);err("");info("");try{await f();}catch(e){setLive(false);if(scope.current)err(e instanceof Error&&known.includes(e.message)?e.message:"provider_unreachable");}finally{lock.current=false;setBusy(false);}},[]);
 useEffect(()=>{const reset=()=>{scope.current=null;control.current?.abort();setLive(false);setToken("");config(false);setPreview(null);setAgents([]);select("");setRuns([]);setUsage(null);setRepos([]);setModels([]);setCustomModel(false);setModel("");setRepo("");setPrompt("");info("");err("desktop_only");};
   const changed=(e:StorageEvent)=>{if(e.key===null||e.key==="winkterm-backend-url"||e.key==="winkterm-access-key")reset();};
   try{scope.current=current();void work(async()=>{config((await api<{configured:boolean}>("key-status")).configured);});}catch{err("desktop_only");}
   window.addEventListener("storage",changed);return()=>{scope.current=null;control.current?.abort();window.removeEventListener("storage",changed)};
 },[api,work]);
 useEffect(()=>{if(!live||!selection)return;const id=window.setInterval(()=>{if(document.hidden)return;void work(async()=>{const result=await api<{items:Run[]}>("runs",{agent:selection});setRuns(result.items);if(result.items.length&&!result.items.some(r=>active(r.status)))setLive(false);});},8000);return()=>clearInterval(id);},[api,live,selection,work]);
 const clearAccount=()=>{stop("");setAgents([]);select("");setRuns([]);setUsage(null);setRepos([]);setModels([]);setCustomModel(false);setPreview(null);setLive(false);setRepo("");setModel("");setPrompt("");};
 const inspect=async(a:string)=>{stop("");select(a);setLive(false);setRuns([]);setUsage(null);if(a)setRuns((await api<{items:Run[]}>("runs",{agent:a})).items);};
 const refresh=async()=>{setAgents((await api<{items:Agent[]}>("agents")).items);};
 const change=(f:()=>void)=>{setPreview(null);f();};
 const disabled=busy||!configured;
 const missing=cloudRequirements(configured,repo,branch,prompt);if(customModel&&!model.trim())missing.push("model");
 const needs:Record<string,string>={cloudKey:t("save the Cloud API key first","先儲存雲端 API 金鑰"),repo:t("enter the repository HTTPS URL","輸入儲存庫 HTTPS 網址"),branch:t("enter the starting branch","輸入起始分支"),prompt:t("enter the task","輸入任務內容"),model:t("enter the custom model ID","輸入自訂模型 ID")};
 return <section aria-label="Cursor Cloud Agents" className="ai-required-panel ai-cloud-agent-panel">
 <h3 className="font-semibold">Cursor Cloud Agents</h3>
 <p className="text-sm">{t("Run tasks in Cursor’s hosted environment. Only the repository, starting branch, model choice and prompt you approve are sent.", "任務在 Cursor 雲端執行。建立時只提交你核對的儲存庫、起始分支、模型選擇和提示詞。")}</p>
 <div className={row}><label>{t("Cloud API key","雲端 API 金鑰")}<FieldTag zh={zh} kind={configured?"replace":"setup"}/> <input aria-required={!configured} aria-describedby="cloud-key-hint" className={field} type="password" autoComplete="new-password" value={token} disabled={busy} onChange={e=>setToken(e.target.value)} /></label>
 <button className={button} disabled={busy||!token.trim()} onClick={()=>void work(async()=>{const k=token;setToken("");await api("save-key",{key:k});clearAccount();config(true);})}>{t("Save securely","安全儲存")}</button>
 <button className={button} disabled={disabled} onClick={async()=>{if(!await confirm(t("Remove the saved Cursor Cloud API key from native storage? This does not cancel any cloud tasks.","從系統憑證儲存移除 Cursor Cloud API 金鑰？不會取消任何雲端任務。"),{title:t("Forget cloud key","移除雲端金鑰"),confirmLabel:t("Remove key","確認移除金鑰"),danger:true}))return;void work(async()=>{await api("forget-key");clearAccount();config(false);setToken("");});}}>{t("Forget key","移除金鑰")}</button><span>{configured?t("Key saved","已儲存金鑰"):t("Not configured","尚未設定")}</span></div>
 <p id="cloud-key-hint" className="ai-field-hint">{configured?t("A key is already saved. Leave the field blank unless replacing it.","金鑰已儲存；不更換時請保留空白。"):t("Save your Cursor Cloud API key before creating or tracking tasks.","建立或追蹤任務前，請先儲存 Cursor Cloud API 金鑰。")}</p>
 <fieldset className="ai-cloud-group" disabled={disabled}><legend>{t("Create task","建立任務")}</legend>
 <div className={row}><label>{t("Repository HTTPS URL","儲存庫 HTTPS 網址")}<FieldTag zh={zh}/> <input aria-required="true" className={field} list="wink-cloud-repos" value={repo} placeholder="https://github.com/owner/repo" onChange={e=>change(()=>setRepo(e.target.value))}/></label><datalist id="wink-cloud-repos">{repos.map(r=><option key={r} value={r}/>)}</datalist><button className={button} onClick={()=>void work(async()=>{const list=(await api<{items:string[]}>("repositories")).items;setRepos(list);info(list.length?t("Choose a repository in the URL field.","請從網址欄選擇儲存庫。"):t("No GitHub repositories listed. Enter the HTTPS URL directly.","清單沒有 GitHub 儲存庫，可直接輸入 HTTPS 網址。"));})}>{t("Load GitHub repositories","取得 GitHub 儲存庫")}</button></div>
 <div className={row}><label>{t("Starting branch","起始分支")}<FieldTag zh={zh}/> <input aria-required="true" className={field} value={branch} onChange={e=>change(()=>setBranch(e.target.value))}/></label>
 <label>{t("Model","模型")}<FieldTag zh={zh} kind="optional"/> <select className="settings-select" value={customModel?"custom":model?models.includes(model)?"model-"+models.indexOf(model):"custom":""} onChange={e=>change(()=>{const value=e.target.value;setCustomModel(value==="custom");setModel(value.startsWith("model-")?models[Number(value.slice(6))]||"":"");})}><option value="">{t("Cursor account default","Cursor 帳戶預設")}</option>{models.map((m,i)=><option key={m} value={"model-"+i}>{m}</option>)}<option value="custom">{t("Custom model ID","自訂模型 ID")}</option></select></label>{customModel&&<label>{t("Exact custom model ID","確切自訂模型 ID")}<input aria-label={t("Exact custom model ID","確切自訂模型 ID")} className={field} maxLength={128} value={model} onChange={e=>change(()=>setModel(e.target.value))}/></label>}<button className={button} onClick={()=>void work(async()=>{const items=(await api<{items:string[]}>("models")).items;setModels(items);if(!customModel&&model&&!items.includes(model)){setModel("");setPreview(null);}info(items.length?t("Model list loaded; choose one or keep account default.","已取得模型清單；可選擇模型或沿用帳戶預設。"):t("No models listed. Keep account default or enter an exact known ID.","未取得模型；可沿用帳戶預設或輸入確切已知 ID。"));})}>{t("Load models","取得模型清單")}</button></div>
 <label className="block">{t("Task","任務內容")}<FieldTag zh={zh}/><textarea aria-required="true" className={field+" ai-task-textarea"} rows={3} maxLength={8192} value={prompt} onChange={e=>change(()=>setPrompt(e.target.value))}/></label>
 <ActionNeeds zh={zh} id="cloud-preview-needs" action={t("preview","預覽")} items={missing.map(k=>needs[k])}/>
 <button className="settings-btn settings-btn-primary" aria-describedby={missing.length?"cloud-preview-needs":undefined} disabled={!!missing.length} onClick={()=>void work(async()=>{setPreview(await api<Preview>("preview",{repo,branch,model:model||null,prompt}));})}>{t("Preview (no charge)","預覽（不計費）")}</button>
 {preview&&<div className="ai-cloud-preview"><strong>{t("Confirm paid cloud task","確認付費雲端任務")}</strong><p className="break-words">{preview.request.repo} · {preview.request.branch} · {preview.request.model||t("Account default","帳戶預設")}</p><p className="whitespace-pre-wrap break-words">{preview.request.prompt}</p><p>{t("Cursor may charge your account and push to a new branch. Starting branch will not be targeted; automatic PR creation is off. Preview expires in two minutes.","Cursor 可能向帳戶計費並推送到新分支；不指定寫入起始分支，且不自動開 PR。請在兩分鐘內確認。")}</p>
 <button className="settings-btn settings-btn-primary" onClick={()=>void work(async()=>{const p=preview;setPreview(null);const result=await api<{agent:Agent;run:Run}>("launch",{ticket:p.ticket,acceptCostAndBranch:true});setAgents(a=>[result.agent,...a.filter(x=>x.id!==result.agent.id)]);select(result.agent.id);setUsage(null);setRuns([result.run]);info(t("Submitted to Cursor.","已提交給 Cursor。"));})}>{t("Confirm charge and launch","確認計費與建立分支，啟動")}</button> <button className={button} onClick={()=>setPreview(null)}>{t("Discard","取消預覽")}</button></div>}
 </fieldset>
 <fieldset className="ai-cloud-group" disabled={disabled}><legend>{t("Track tasks","追蹤任務")}</legend>
 <div className={row}><button className={button} onClick={()=>void work(refresh)}>{t("List recent tasks","取得近期任務")}</button>
 <label>{t("Agent","任務")}<FieldTag zh={zh} kind="select"/> <select className="settings-select" value={selection} onChange={e=>{const a=e.target.value;void work(()=>inspect(a));}}><option value="">{t("Select a task","選擇任務")}</option>{agents.map(a=><option key={a.id} value={a.id}>{a.name||a.id} · {a.status}</option>)}</select></label></div>
 {selection&&<><div className={row}><button className={button} onClick={()=>void work(async()=>{await api("open-task",{agent:selection});})}>{t("Open original task","開啟原始工作頁面")}</button><input className={field} readOnly aria-label={t("Task URL","任務網址")} value={"https://cursor.com/agents/"+encodeURIComponent(selection)} onFocus={e=>e.target.select()}/><button className={button} onClick={()=>void work(()=>inspect(selection))}>{t("Refresh runs","更新執行狀態")}</button>
 <label><input type="checkbox" checked={live} onChange={e=>setLive(e.target.checked)}/> {t("Poll every 8 seconds","每 8 秒更新")}</label>
 <button className={button} onClick={()=>void work(async()=>setUsage(await api<Usage>("usage",{agent:selection})))}>{t("Token usage","查詢 Token 用量")}</button></div>
 {usage&&<p>{t("Total tokens","Token 總數")}：{usage.totalTokens.toLocaleString()} · {t("Input","輸入")} {usage.inputTokens??"?"} · {t("Output","輸出")} {usage.outputTokens??"?"}</p>}
 {runs.length===0&&<p>{t("No runs listed.","沒有執行紀錄。")}</p>}
 <ul>{runs.map(r=><li key={r.id} className={row}><code>{r.id.slice(0,12)}</code><span>{r.status}</span>{r.durationMs!==null&&<span>{Math.round(r.durationMs/1000)} s</span>}
 {active(r.status)&&(stopping!==r.id?<button className={button} onClick={()=>stop(r.id)}>{t("Cancel run","停止執行")}</button>:<span className={row} role="group" aria-label={t("Confirm stop","確認停止")}><span>{t("Work or charges already incurred are not undone.","已完成的工作與已產生的費用不會撤銷。")}</span><button className={button} onClick={()=>void work(async()=>{stop("");await api("cancel",{agent:selection,run:r.id,confirm:true});await inspect(selection);})}>{t("Confirm stop","確認停止")}</button><button className={button} onClick={()=>stop("")}>{t("Keep running","繼續執行")}</button></span>)}</li>)}</ul></>}
 </fieldset>
 {error&&<p role="alert">{(errors[error]||errors.provider_response)[zh?1:0]}</p>}{note&&<p role="status">{note}</p>}
 <p className="text-sm">{t("Cloud management here supports Cursor only. Use the local Agent tab for Codex or Claude; this panel does not access their web sessions.","此雲端管理面板只支援 Cursor。Codex 與 Claude 請使用本機 Agent 頁籤；不會讀取它們的網頁登入狀態。")}</p></section>;
}
