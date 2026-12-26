"use client";
import {useAppDialog} from "@/lib/appConfirmation";
import React,{useState,useEffect,useRef} from "react";
import {getAccessKey} from "@/lib/auth";
import {getApiBaseUrl} from "@/lib/config";
import {FieldTag,ActionNeeds} from "./RequiredField";
import {modelRequirements} from "./requirements";

export class DesktopRequestError extends Error { constructor(readonly status:number){super("Desktop operation failed");} }
export async function desktopRequest<T>(path:string,method="GET",body?:unknown,signal?:AbortSignal):Promise<T>{
  const origin=window.location.origin;
  const resolved=new URL(getApiBaseUrl()||origin,origin);
  if(window.location.protocol!=="http:"||window.location.hostname!=="127.0.0.1"||resolved.origin!==origin||resolved.pathname!=="/"||!getAccessKey()||!/^\/api\/(desktop-ai\/|ai\/)/.test(path)||path.includes("\\")||path.includes(".."))throw new Error("Desktop only");
  const requestUrl=new URL(path,origin);
 if(requestUrl.origin!==origin||!/^\/api\/(desktop-ai\/|ai\/)/.test(requestUrl.pathname)||resolved.username||resolved.password||resolved.search||resolved.hash)throw new Error("Desktop route invalid");
 const token=getAccessKey();
  const res=await fetch(requestUrl.href,{method,redirect:"error",cache:"no-store",credentials:"same-origin",signal,headers:{"Content-Type":"application/json","X-Access-Key":token},body:body===undefined?undefined:JSON.stringify(body)});
  if(getAccessKey()!==token||new URL(getApiBaseUrl()||origin,origin).origin!==origin)throw new Error("Desktop identity changed");
  if(!res.ok)throw new DesktopRequestError(res.status);
  return await res.json() as T;
}
type Profile={id:string;provider:string;model:string;base_url:string;default:boolean;has_key:boolean};
type Inventory={revision:number;profiles:Profile[]};
type Draft={id?:string;provider:string;model:string;base_url:string;default:boolean;has_key:boolean};
function modelTarget(p:Draft){let endpoint="";try{const u=new URL(p.base_url);if(!u.username&&!u.password&&!u.search&&!u.hash)endpoint=u.origin+u.pathname;}catch{/* Invalid URL remains subject to server validation. */}return [p.provider+" / "+p.model,endpoint].filter(Boolean).join("\n");}
const blank:Draft={provider:"openai",model:"",base_url:"http://127.0.0.1:8080/v1",default:true,has_key:false};
export default function Models({zh,onChanged}:{zh:boolean;onChanged?:()=>void}){
 const t=(en:string,tw:string)=>zh?tw:en;
 const {confirm}=useAppDialog(zh?"zh":"en");
 const [registry,setRegistry]=useState<Inventory|null>(null),[draft,setDraft]=useState<Draft>({...blank});
 const [secret,setSecret]=useState(""),[action,setAction]=useState("retain"),[busy,setBusy]=useState(false),[status,setStatus]=useState(""),[available,setAvailable]=useState<string[]>([]),[customModel,setCustomModel]=useState(true);
 const mounted=useRef(true);const running=useRef(false);
 async function refresh(signal?:AbortSignal){const data=await desktopRequest<Inventory>("/api/desktop-ai/models","GET",undefined,signal);if(mounted.current&&!signal?.aborted)setRegistry(data);}
 useEffect(()=>{const c=new AbortController();mounted.current=true;void refresh(c.signal).catch(()=>{if(!c.signal.aborted)setStatus(t("Registry unavailable","模型管理無法使用"));});return()=>{mounted.current=false;c.abort();};},[]);// eslint-disable-line react-hooks/exhaustive-deps
 async function run(task:()=>Promise<void>){if(running.current)return;running.current=true;setBusy(true);setStatus("");try{await task();}catch{if(mounted.current)setStatus(t("Operation failed. Refresh before retrying; check the endpoint and native credential store.","操作失敗。請重新整理再試，並確認端點與系統憑證儲存。"));}finally{running.current=false;if(mounted.current)setBusy(false);}}
 function edit(p?:Profile){setFormOpen(true);setDraft(p?{...p}:{...blank});setAction(p?"retain":"remove");setSecret("");setAvailable([]);setCustomModel(true);}
 const [formOpen,setFormOpen]=useState(false);
 const formHeading=useRef<HTMLHeadingElement>(null);
 useEffect(()=>{if(formOpen)formHeading.current?.focus();},[formOpen,draft.id]);
 const original=registry?.profiles.find(p=>p.id===draft.id);
 const missing=modelRequirements(draft,original,action,secret);
 const needs:Record<string,string>={base:t("enter the base URL","輸入服務端點"),model:t("enter the model ID","輸入模型 ID"),rebind:t("an endpoint, provider or model changed; explicitly replace or remove its existing key","模型服務、端點或模型已變更，請明確更換或移除原金鑰"),anthropicKey:t("Anthropic requires an API key; select Set new native key","Anthropic 需要 API 金鑰，請選擇設定新系統金鑰"),newKey:t("enter the new API key","輸入新 API 金鑰")};
 async function save(){if(!registry||running.current||missing.length||!await confirm(t("Save this model and endpoint? Future Chat context may be sent to the chosen model.","儲存模型與端點？之後對話內容可能傳給所選模型。"),{title:t("Save model","儲存模型"),detail:modelTarget(draft),confirmLabel:t("Save model","確認儲存模型")}))return;
 const value={revision:registry.revision,provider:draft.provider,model:draft.model,base_url:draft.base_url,default:draft.default,secret_action:action,api_key:action==="replace"?secret:null};
 setSecret("");
 void run(async()=>{const r=await desktopRequest<{credential_cleanup:boolean}>("/api/desktop-ai/models"+(draft.id?"/"+encodeURIComponent(draft.id):""),draft.id?"PUT":"POST",value);await refresh();edit();setFormOpen(false);onChanged?.();setStatus(r.credential_cleanup?t("Saved","已儲存"):t("Saved. The obsolete native credential may require manual cleanup.","已儲存；舊的系統憑證可能需要手動清除。"));});
 }
 async function remove(p:Profile){if(!registry||running.current||!await confirm(t("Remove this profile and its stored credential?","移除此模型及其儲存的憑證？"),{title:t("Remove model","移除模型"),detail:modelTarget(p),confirmLabel:t("Remove model","確認移除模型"),danger:true}))return;void run(async()=>{const r=await desktopRequest<{credential_cleanup:boolean}>("/api/desktop-ai/models/"+encodeURIComponent(p.id),"DELETE",{revision:registry.revision});await refresh();onChanged?.();edit();setFormOpen(false);setStatus(r.credential_cleanup?t("Removed","已移除"):t("Removed profile. Clean up obsolete native credential manually.","已移除模型；請手動清理舊憑證。"));});}
 function discover(p:Profile){void run(async()=>{const r=await desktopRequest<{models:string[]}>("/api/desktop-ai/models/"+encodeURIComponent(p.id)+"/discover","POST");edit(p);setAvailable(r.models);setCustomModel(!r.models.includes(p.model));setStatus(t("Model list received; choose and save.","已取得模型清單，請選擇並儲存。"));});}
 const canDiscover=!!registry&&!!draft.base_url.trim()&&(action!=="replace"||!!secret.trim())&&
   (draft.provider!=="anthropic"||action==="replace"||(action==="retain"&&!!original?.has_key&&draft.base_url===original.base_url&&draft.provider===original.provider))&&
   !(action==="retain"&&original?.has_key&&(draft.base_url!==original.base_url||draft.provider!==original.provider));
 const endpoints=[...new Set([draft.provider==="ollama"?"http://127.0.0.1:11434":draft.provider==="anthropic"?"https://api.anthropic.com/v1":"http://127.0.0.1:8080/v1",...(registry?.profiles.filter(p=>p.provider===draft.provider).map(p=>p.base_url)||[])])];
 function setEndpoint(base_url:string){setDraft({...draft,base_url});setAvailable([]);setCustomModel(true);}
 async function discoverDraft(){
   if(!canDiscover||!registry||running.current||!await confirm(t("Request the model list from this endpoint? Any explicitly chosen API key will be sent only to this endpoint; no model prompt or profile is saved.","向此服務端點取得模型清單？明確選定的金鑰只會傳送至此端點，不會送出推理提示詞或儲存模型。"),{title:t("Discover available models","取得可用模型"),detail:[draft.provider,draft.base_url,action==="replace"?t("Use entered key","使用輸入的金鑰"):action==="retain"?t("Keep stored key if configured","沿用已設定的金鑰"):t("No key","免金鑰")].join("\n"),confirmLabel:t("Get models","確認取得模型")}))return;
   void run(async()=>{const r=await desktopRequest<{models:string[]}>("/api/desktop-ai/models/discover-draft","POST",{revision:registry.revision,provider:draft.provider,base_url:draft.base_url,profile_id:draft.id||null,secret_action:action,api_key:action==="replace"?secret:null,confirmed:true});
     if(mounted.current){setAvailable(r.models);setCustomModel(!r.models.length||!!draft.model&&!r.models.includes(draft.model));setStatus(r.models.length?t("Choose a returned model, then save.","請選擇取得的模型，再儲存。"):t("No models returned. Use a custom ID.","未取得模型，可輸入自訂 ID。"));}});
 }
 async function probe(p:Profile){if(running.current||!await confirm(t("Send a short test prompt to the selected provider? Charges may apply.","向此 Provider 送出簡短測試提示詞？可能產生費用。"),{title:t("Test model","測試模型"),detail:modelTarget(p),confirmLabel:t("Send test","確認測試")}))return;void run(async()=>{await desktopRequest("/api/ai/models/probe","POST",{provider:p.provider,model:p.model});setStatus(t("Model test passed","模型連線測試通過"));});}
 return <div className="rust-ai-content" aria-busy={busy} data-desktop-models>

 <p>{t("Local settings. HTTPS or explicit trusted numeric LAN IP; API keys require HTTPS or numeric loopback. Credentials live in the OS store, not WinkTerm settings. llama.cpp and other OpenAI-compatible servers use /v1; Ollama uses the root URL.","本機設定。使用 HTTPS 或明確信任的區網數字 IP；金鑰僅允許 HTTPS 或本機 loopback。金鑰保存在系統憑證儲存。llama.cpp 與 OpenAI 相容端點使用 /v1；Ollama 使用根網址。")}</p>
 {status&&<p role="status">{status}</p>}
 {!registry?<p>{t("Loading models…","讀取模型中…")}</p>:<>
 <div className="settings-inline-actions model-list-actions"><h3>{t("Configured models","已設定模型")}</h3><button type="button" data-model-add className="settings-btn settings-btn-primary" disabled={busy} onClick={()=>edit()}>{t("Add model","新增模型")}</button>
 <button className="settings-btn settings-btn-secondary" disabled={busy} onClick={()=>void run(()=>refresh())}>{t("Refresh","重新整理")}</button></div>
 {!registry.profiles.length&&<p>{t("No models yet. Add a model to connect a provider.","尚未加入模型。選擇「新增模型」以連接服務。")}</p>}
 {registry.profiles.map(p=><div className="rust-ai-row model-list-item" key={p.id}><strong>{p.provider} / {p.model}{p.default&&<span className="model-default-badge">{t("Default","預設")}</span>}</strong><small>{p.base_url} · {p.has_key?t("OS key reference","系統金鑰參照"):t("keyless","免金鑰")}</small>
 <div className="settings-inline-actions">
 <button className="settings-btn" disabled={busy} onClick={()=>edit(p)}>{t("Edit","編輯")}</button>
 <button className="settings-btn" disabled={busy} onClick={()=>discover(p)}>{t("Get models","取得模型")}</button>
 <button className="settings-btn" disabled={busy} onClick={()=>probe(p)}>{t("Test","測試")}</button>
 <button className="settings-btn" disabled={busy} onClick={()=>remove(p)}>{t("Delete","刪除")}</button></div></div>)}
 {formOpen&&<form className="rust-ai-row rust-model-form" onSubmit={e=>{e.preventDefault();save();}}>
 <h4 tabIndex={-1} ref={formHeading}>{draft.id?t("Edit model","編輯模型"):t("Add model","新增模型")}</h4>
 <label className="rust-field"><span>{t("Provider","模型服務")}<FieldTag zh={zh}/></span><select aria-required="true" className="settings-select" value={draft.provider} onChange={e=>{const provider=e.target.value;setDraft({...draft,provider,base_url:provider==="ollama"?"http://127.0.0.1:11434":provider==="anthropic"?"https://api.anthropic.com/v1":"http://127.0.0.1:8080/v1"});setAvailable([]);setCustomModel(true);}} disabled={busy}>
 <option value="openai">llama.cpp / OpenAI-compatible</option><option value="ollama">Ollama</option><option value="anthropic">Anthropic</option></select></label>
 <label className="rust-field"><span>{t("Choose endpoint","選擇服務端點")}<FieldTag zh={zh} kind="optional"/></span><select data-model-endpoint-select className="settings-select" disabled={busy} value={endpoints.includes(draft.base_url)?draft.base_url:""} onChange={e=>setEndpoint(e.target.value)}><option value="">{t("Custom endpoint","自訂端點")}</option>{endpoints.map(e=><option key={e} value={e}>{e}</option>)}</select></label>
 <label className="rust-field"><span>{t("Base URL","服務端點")}<FieldTag zh={zh}/></span><input className="settings-input" value={draft.base_url} onChange={e=>setEndpoint(e.target.value)} required maxLength={2048} disabled={busy}/></label>
 <button type="button" data-draft-model-discovery className="settings-btn settings-btn-secondary" disabled={busy||!canDiscover} onClick={()=>void discoverDraft()}>{t("Get models from endpoint","從端點取得模型")}</button>
 <p className="ai-field-hint">{t("Choose the endpoint and credential below, then get its actual model IDs before saving.","先選擇端點與下方金鑰，再從端點取得實際模型 ID，無須先儲存。")}</p>
 <label className="rust-field"><span>{t("Select model","選擇模型")}<FieldTag zh={zh}/></span><select data-model-id-select aria-required="true" className="settings-select" disabled={busy} value={customModel?"custom":available.includes(draft.model)?"model-"+available.indexOf(draft.model):""} onChange={e=>{if(e.target.value==="custom"){setCustomModel(true);return;}setCustomModel(false);setDraft({...draft,model:e.target.value.startsWith("model-")?available[Number(e.target.value.slice(6))]||"":""});}}><option value="">{available.length?t("Select…","選擇…"):t("Get model list first","先取得模型清單")}</option>{available.map((m,i)=><option key={m} value={"model-"+i}>{m}</option>)}<option value="custom">{t("Custom model ID","自訂模型 ID")}</option></select></label>
 {customModel&&<label className="rust-field"><span>{t("Custom model ID","自訂模型 ID")}<FieldTag zh={zh}/></span><input data-model-custom-id className="settings-input" value={draft.model} onChange={e=>setDraft({...draft,model:e.target.value})} required maxLength={160} disabled={busy}/></label>}

 <label className="rust-field"><span>{t("Credential","金鑰")}<FieldTag zh={zh} kind={draft.provider==="anthropic"||missing.includes("rebind")?"required":"optional"}/></span><select aria-describedby="model-auth-hint" className="settings-select" value={action} disabled={busy} onChange={e=>{setAction(e.target.value);setSecret("");setAvailable([]);setCustomModel(true);}}><option value="retain">{t("Keep existing or none","保留現有或無金鑰")}</option><option value="remove">{t("No key / remove","不使用／移除金鑰")}</option><option value="replace">{t("Set new native key","設定新系統金鑰")}</option></select></label>
 <p id="model-auth-hint" className="ai-field-hint">{draft.provider==="anthropic"?t("Anthropic needs a key. Keep a previously saved key only if its provider, endpoint and model are unchanged.","Anthropic 需要金鑰。只有模型服務、端點與模型都未變更時，才能保留原有金鑰。"):t("For llama.cpp, OpenAI-compatible or Ollama, a key is only needed if your server requires authentication.","llama.cpp、OpenAI 相容或 Ollama 只有在你的伺服器要求驗證時才需要金鑰。")}</p>
 {action==="replace"&&<label className="rust-field"><span>API key<FieldTag zh={zh}/></span><input className="settings-input" type="password" autoComplete="off" spellCheck={false} value={secret} disabled={busy} onChange={e=>{setSecret(e.target.value);setAvailable([]);setCustomModel(true);}} required maxLength={4096}/></label>}
 <label><input type="checkbox" checked={draft.default} disabled={busy} onChange={e=>setDraft({...draft,default:e.target.checked})}/>{t("Default model (Chat uses this unless an explicit route is selected)","預設模型（Chat 有明確路由時以其為準）")}<FieldTag zh={zh} kind="optional"/></label>
 <ActionNeeds zh={zh} action={t("save","儲存")} id="model-save-needs" items={missing.map(k=>needs[k])}/>
 <div><button className="settings-btn settings-btn-primary" type="submit" aria-describedby={missing.length?"model-save-needs":undefined} disabled={busy||!!missing.length}>{t("Save","儲存")}</button> <button className="settings-btn" type="button" disabled={busy} onClick={()=>{edit();setFormOpen(false);}}>{t("Cancel","取消")}</button></div>
 </form>}</>}
 </div>;
}
