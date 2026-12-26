"use client";

import {useAppDialog} from "@/lib/appConfirmation";
import { useEffect, useRef, useState } from "react";
import axios from "@/lib/axios";
import { getAccessKey } from "@/lib/auth";
import { getApiBaseUrl } from "@/lib/config";
import { useI18n } from "@/lib/i18n";
import { assertSafeTransport } from "@/components/RustSSHPanel/credentialAuth";
import { chatApiOrigin } from "@/lib/chatTransport";
import "@/components/SettingsPanel/SettingsPanel.css";
import "./RustAISettings.css";
import RustSessionInventory from "./RustSessionInventory";
import {findSettings,settingsSections,setupSection,type Section} from "./navigation";
import GeneralPreferences from "./GeneralPreferences";
import TerminalAppearance from "./TerminalAppearance";
import DesktopAI from "@/components/DesktopAI";
import ManagedProfilesEditor, { type ManagedRegistry, type ManagedProfile } from "./ManagedProfilesEditor";

type Model = { provider: string; model: string; is_default: boolean };
type Configured = { provider: string; model: string; approval: string };
type Route = { mode: string; implemented: boolean; configured: Configured | null;
  effective: { provider: string; model: string } | null; status: string };
type Inventory = { enabled: boolean; models: Model[]; routes: Route[] };
type Key = { id: string; provider: string; model: string; status: "missing" | "stored" | "conflict" | "orphaned" };
type Identity = { authenticated: boolean; role: string; rbac_enabled: boolean };
const modelValue = (m: { provider: string; model: string }) => JSON.stringify([m.provider, m.model]);
const policyFor = (mode: string) => mode === "reviewer" ? "read_only" : ["ask", "craft"].includes(mode) ? "ask" : null;

export default function RustAISettings({localSetup=0,modelSetup=0}:{localSetup?:number;modelSetup?:number}) {
  const { locale } = useI18n();
  const {confirm}=useAppDialog(locale);
  const zh = locale === "zh";
  const tr = (en: string, tw: string) => zh ? tw : en;
  const [inventory, setInventory] = useState<Inventory | null>(null);
  const [admin, setAdmin] = useState(false);
  const [desktopAvailable,setDesktopAvailable]=useState<boolean|null>(null);
  const [keys, setKeys] = useState<Key[] | null>(null);
  const [registry, setRegistry] = useState<ManagedRegistry | null>(null);
  const [busy, setBusy] = useState(true);
  const [message, setMessage] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const [secret, setSecret] = useState("");
  const scope = useRef<{ origin: string; token: string } | null>(null);
  const active = useRef(false);
  const running = useRef(false);

  const [section,setSection]=useState<Section>(()=>localSetup?"local":modelSetup?"routes":"general");
  const [query,setQuery]=useState("");
  const searchInput=useRef<HTMLInputElement>(null);
  const pane=useRef<HTMLDivElement>(null);
  const lastIntent=useRef({local:0,model:0});
  const target=useRef<Section|null>(null);
  function navigate(id:Section,focus=true) {
    setSecret("");setEditing(null);setMessage("");setSection(id);
    target.current=focus?id:null;
  }
  useEffect(()=>{
    const next={local:localSetup,model:modelSetup};
    const requested=setupSection(lastIntent.current,next);
    lastIntent.current=next;
    if(requested){setQuery("");navigate(requested);}
  },[localSetup,modelSetup]);
  useEffect(()=>{
    if(target.current!==section)return;
    const focus=section==="routes"&&modelSetup?document.getElementById("rust-route-chat"):
      section==="local"&&localSetup?pane.current?.querySelector<HTMLElement>("[data-local-provider]"):
      document.getElementById("rust-settings-title");
    if(focus){target.current=null;pane.current?.scrollTo(0,0);focus.focus({preventScroll:true});}
  },[section,localSetup,modelSetup,inventory,busy,desktopAvailable]);

  function guard() {
    const configured = getApiBaseUrl();
    const actual = axios.defaults.baseURL || "";
    assertSafeTransport(window.location.href, configured, actual);
    const origin = chatApiOrigin(window.location.href, configured, actual);
    if (!scope.current || scope.current.origin !== origin || scope.current.token !== getAccessKey())
      throw new Error("Backend or identity changed");
  }

  async function refresh(signal?: AbortSignal) {
    guard();
    const [auth, models] = await Promise.all([
      axios.get<Identity>("/api/auth/status", { signal }),
      axios.get<Inventory>("/api/ai/models", { signal }),
    ]);
    guard();
    if (!auth.data.authenticated) throw new Error("Authentication required");
    const isAdmin = auth.data.role === "admin";
    let nextKeys: Key[] | null = null;
    let nextRegistry: ManagedRegistry | null = null;
    if (isAdmin && auth.data.rbac_enabled) {
      const result = await axios.get<{ keys: Key[] }>("/api/ai/keys", {
        signal, validateStatus: status => status === 200 || status === 403,
      });
      if (result.status === 200) nextKeys = result.data.keys;
      guard();
      const managed = await axios.get<ManagedRegistry>("/api/ai/profiles", {
        signal, validateStatus: status => [200, 403, 409].includes(status),
      });
      if (managed.status === 200) nextRegistry = managed.data;
    }
    guard();
    if (active.current && !signal?.aborted) {
      setAdmin(isAdmin);
      setInventory(models.data);
      setKeys(nextKeys);
      setRegistry(nextRegistry);
    }
  }

  useEffect(() => {
    const controller = new AbortController();
    active.current = true;
    async function load() {
      try {
        scope.current = { origin: chatApiOrigin(window.location.href, getApiBaseUrl(), axios.defaults.baseURL || ""), token: getAccessKey() };
        await refresh(controller.signal);
      } catch {
        if (!controller.signal.aborted) setMessage(tr("Settings unavailable. Check authentication and HTTPS or loopback.", "無法讀取設定，請確認登入及 HTTPS 或本機連線。"));
      } finally {
        if (!controller.signal.aborted) setBusy(false);
      }
    }
    void load();
    return () => { active.current = false; controller.abort(); scope.current = null; };
    // Capture the backend and credentials once per mount; a change requires reopening settings.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function mutate(action: () => Promise<unknown>) {
    if (running.current || busy || !admin) return;
    running.current = true;
    setBusy(true);
    setMessage("");
    setSecret("");
    setEditing(null);
    try {
      guard();
      await action();
      await refresh();
      if (active.current) setMessage(tr("Saved.", "已儲存。"));
    } catch {
      if (active.current) {
        // A request may have committed before a failed refresh. Do not display stale state as current.
        setInventory(null);
        setKeys(null);
        setRegistry(null);
        setAdmin(false);
        setMessage(tr("Operation or refresh failed. Reopen settings to verify the current state.", "操作或重新讀取失敗，請重新開啟設定確認目前狀態。"));
      }
    } finally {
      running.current = false;
      if (active.current) setBusy(false);
    }
  }

  async function saveProfiles(profiles: ManagedProfile[]) {
    if (!registry || !admin || busy || running.current) return;
    if (!await confirm(tr("Save model configuration? Changing a model, endpoint or default may send subsequent conversation context to another provider. Removed or replaced keys remain in the vault.", "儲存模型設定？修改模型、端點或預設模型可能將後續對話傳送至其他 Provider。移除或替換的金鑰仍會保留在 Vault。"),{title:tr("Save model configuration","儲存模型設定"),confirmLabel:tr("Save","確認儲存")})) return;
    void mutate(() => axios.put("/api/ai/profiles", { revision: registry.revision, profiles }));
  }

  async function probe(model: Model) {
    if (running.current || busy || !admin) return;
    if (!await confirm(tr("Send a small test prompt to this model? Provider charges may apply.", "傳送測試提示詞至此模型？Provider 可能收費。"),{title:tr("Test model","測試模型"),detail:model.provider+" / "+model.model,confirmLabel:tr("Send test","確認測試")})) return;
    running.current = true;
    setBusy(true);
    setMessage("");
    setSecret("");
    setEditing(null);
    try {
      guard();
      await axios.post("/api/ai/models/probe", { provider: model.provider, model: model.model });
      guard();
      if (active.current) setMessage(tr("Model connection test passed.", "模型連線測試成功。"));
    } catch {
      if (active.current) setMessage(tr("Model connection test failed.", "模型連線測試失敗。"));
    } finally {
      running.current = false;
      if (active.current) setBusy(false);
    }
  }

  async function changeRoute(route: Route, value: string) {
    if (route.mode === "chat" && !await confirm(tr(
      "Changing Chat models may send existing conversation context to a different provider. Continue?",
      "變更 Chat 模型可能將現有對話傳送至其他 Provider，是否繼續？"),{title:tr("Change Chat model","變更 Chat 模型"),detail:inventory?.models.find(m=>modelValue(m)===value)?.model||tr("Default model","預設模型"),confirmLabel:tr("Change model","確認變更模型")})) return;
    const path = "/api/ai/routes/" + encodeURIComponent(route.mode);
    if (!value) { void mutate(() => axios.delete(path)); return; }
    const model = inventory?.models.find(m => modelValue(m) === value);
    if (!model) return;
    void mutate(() => axios.put(path, { mode: route.mode, provider: model.provider, model: model.model,
      approval: policyFor(route.mode) ? "deny" : route.configured?.approval || "deny" }));
  }

  async function changeToolApproval(route: Route, approval: string) {
    const enabledPolicy = policyFor(route.mode);
    if (busy || !admin || running.current || !route.configured || !enabledPolicy ||
        !["deny", enabledPolicy].includes(approval)) return;
    if (approval === enabledPolicy && !await confirm(route.mode === "reviewer" ? tr(
      "Enable read-only review with this model? Only explicitly submitted material and questions may be sent to the configured provider. Each review still requires sharing consent. No command execution is allowed.",
      "啟用此模型的唯讀審查？僅可將明確提交的內容及問題送至指定 Provider，每次審查仍須同意分享，不允許執行指令。") : tr(
      "Enable AI command proposals for this model? Each execution still requires explicit approval and backend permission. Prompts are sent to the configured provider.",
      "允許此模型產生 AI 指令提案？每次執行仍須明確核准及後端權限，提示詞會傳送至已設定的 Provider。"),{title:tr("Change AI permissions","變更 AI 權限"),detail:route.mode+" / "+route.configured.provider+" / "+route.configured.model,confirmLabel:tr("Enable","確認啟用")})) return;
    const { provider, model } = route.configured;
    void mutate(() => axios.put("/api/ai/routes/" + encodeURIComponent(route.mode), {
      mode: route.mode, provider, model, approval,
    }));
  }

  function saveKey(item: Key) {
    if (item.status === "orphaned" || !/^[!-~]{1,4096}$/.test(secret)) return;
    const value = secret;
    void mutate(() => axios.put("/api/ai/keys/" + encodeURIComponent(item.id), { api_key: value }));
  }

  async function deleteKey(item: Key) {
    if (!await confirm(tr("Delete this stored key? Future requests may fail.", "刪除這組金鑰？之後的推論可能失敗。"),{title:tr("Delete stored key","刪除金鑰"),detail:item.provider+" / "+item.model,confirmLabel:tr("Delete key","確認刪除金鑰"),danger:true})) return;
    void mutate(() => axios.delete("/api/ai/keys/" + encodeURIComponent(item.id)));
  }

  const statusLabel = (status: string) => ({
    default: tr("Default", "預設"), configured: tr("Configured", "已設定"),
    unavailable: tr("Unavailable", "無法使用"), unconfigured: tr("Not configured", "未設定"),
    disabled: tr("Disabled", "已停用"), missing: tr("Missing", "缺少金鑰"),
    stored: tr("Stored", "已儲存"), conflict: tr("Metadata conflict", "中繼資料衝突"),
    orphaned: tr("Orphaned", "無對應模型"),
  } as Record<string, string>)[status] || status;

  const options=findSettings(query,desktopAvailable===true);
  const current=settingsSections.find(s=>s.id===section)!;
  return <section className="settings-panel rust-ai-settings" aria-busy={busy}>
    <div className="settings-header"><span className="settings-header-title">{tr("Settings","設定")}</span></div>
    <div className="settings-shell rust-settings-shell">
      <nav className="rust-settings-nav" aria-label={tr("Settings categories","設定分類")}>
        <div className="rust-settings-search">
          <input ref={searchInput} type="search" className="settings-input" aria-label={tr("Search settings","搜尋設定")} placeholder={tr("Search settings…","搜尋設定…")} value={query} onChange={e=>setQuery(e.target.value)}/>
          {query && <button type="button" className="rust-settings-search-clear" aria-label={tr("Clear settings search","清除設定搜尋")}
            title={tr("Clear search","清除搜尋")} onClick={()=>{setQuery("");searchInput.current?.focus();}}>×</button>}
        </div>
        {(["app","ai","security"] as const).map(group=>{
          const items=options.filter(s=>s.group===group);
          return items.length>0&&<div key={group} className="rust-nav-group">
            <h3>{group==="app"?tr("Application","應用程式"):group==="ai"?tr("AI workspace","AI 工作區"):tr("Security","安全性")}</h3>
            {items.map(s=><button key={s.id} type="button" className={"settings-nav-item"+(section===s.id?" active":"")} data-settings-section={s.id}
              aria-current={section===s.id?"page":undefined} onClick={()=>navigate(s.id)}>{zh?s.zh:s.en}</button>)}
          </div>;
        })}
        {!options.length&&<p role="status">{tr("No matching settings.","沒有符合的設定。")}</p>}
      </nav>
      <div ref={pane} className="rust-ai-content rust-settings-pane" role="region" aria-labelledby="rust-settings-title">
        <p className="rust-breadcrumb">{tr("Settings","設定")} › {current.group==="app"?tr("Application","應用程式"):current.group==="ai"?tr("AI workspace","AI 工作區"):tr("Security","安全性")}</p>
        <h2 tabIndex={-1} id="rust-settings-title">{zh?current.zh:current.en}</h2>
        {section==="general"&&<GeneralPreferences />}
        {section==="appearance"&&<TerminalAppearance />}
        {section==="sessions"&&<RustSessionInventory />}
        <DesktopAI onNavigate={id=>navigate(id,false)} section={section} zh={zh} onAvailability={setDesktopAvailable} onChanged={()=>{void refresh().catch(()=>{});}}/>
        {(section==="local"||section==="cloud")&&desktopAvailable!==true&&<p role="status">{desktopAvailable===null?tr("Checking desktop availability…","正在檢查桌面功能…"):tr("Available only in a connected desktop app.","僅可在已連線的桌面應用程式中使用。")}</p>}
      {message && <p role="status" data-rust-ai-message>{message}</p>}
      {inventory && <>
        {section==="models"&&<>
        <p>{tr("Configuration status does not indicate live connectivity.", "配置狀態不代表已連線。")}</p>
        {registry ? <ManagedProfilesEditor key={registry.revision} registry={registry} busy={busy} zh={zh} onSave={saveProfiles} /> : admin && !desktopAvailable && <p>{tr("Model profiles are startup-managed or the managed registry is unavailable. Enable WINKTERM_AI_MANAGED=1 with RBAC and vault to edit profiles.", "模型由啟動設定管理，或管理模式無法使用。啟用 WINKTERM_AI_MANAGED=1、RBAC 及 Vault 後即可編輯。")}</p>}
        {!admin && <p>{tr("Read only", "唯讀")}</p>}
        {!inventory.enabled && <p>{tr("AI is disabled.", "AI 尚未啟用。")}</p>}
        <h3>{tr("Models", "模型清單")}</h3>
        <ul>{inventory.models.map(m => <li key={modelValue(m)}>{m.provider} / {m.model}{m.is_default && " — " + statusLabel("default")} {admin && <button className="settings-btn settings-btn-secondary rust-model-probe" disabled={busy} onClick={() => void probe(m)}>{tr("Test connection", "測試連線")}</button>}</li>)}</ul>
        </>}
        {section==="routes"&&<>
        {!admin&&<p>{tr("Read only","唯讀")}</p>}
        {!inventory.enabled&&<p>{tr("AI is disabled.","AI 尚未啟用。")}</p>}
        {inventory.routes.map(route => {
          const selected = route.configured ? modelValue(route.configured) : "";
          const unavailable = !!selected && !inventory.models.some(m => modelValue(m) === selected);
          const enabledPolicy = policyFor(route.mode);
          return <div className="rust-ai-row" key={route.mode} data-mode={route.mode}>
            <label htmlFor={"rust-route-" + route.mode}>{route.mode} — {statusLabel(route.status)}</label>
            <span>{route.effective && route.effective.provider + " / " + route.effective.model}
              {!route.implemented && " · " + (route.mode === "reviewer" ? tr("Review panel pending", "審查操作介面尚未完成") : tr("Not implemented yet", "功能尚未實作"))}</span>
            <select id={"rust-route-" + route.mode} className="settings-select" value={selected}
              disabled={busy || !admin || !inventory.enabled} onChange={e => changeRoute(route, e.target.value)}>
              <option value="">{route.mode === "chat" ? tr("Default model", "預設模型") : tr("Not configured", "未設定")}</option>
              {unavailable && <option value={selected} disabled>{route.configured?.provider} / {route.configured?.model} ({statusLabel("unavailable")})</option>}
              {inventory.models.map(m => <option key={modelValue(m)} value={modelValue(m)}>{m.provider} / {m.model}</option>)}
            </select>
            {enabledPolicy && route.configured && <>
              <label htmlFor={"rust-approval-" + route.mode}>{route.mode === "reviewer" ? tr("Reviewer policy", "審查政策") : tr("Command proposal policy", "指令提案政策")}</label>
              <select id={"rust-approval-" + route.mode} className="settings-select"
                value={route.configured.approval} disabled={busy || !admin || !inventory.enabled || unavailable}
                onChange={e => changeToolApproval(route, e.target.value)}>
                <option value="deny">{tr("Disabled", "停用")}</option>
                <option value={enabledPolicy}>{route.mode === "reviewer" ? tr("Read-only review", "唯讀審查") : tr("Require explicit approval", "要求明確核准")}</option>
                {!["deny", enabledPolicy].includes(route.configured.approval) &&
                  <option value={route.configured.approval} disabled>{tr("Unsupported policy (blocked)", "不支援的政策（已阻擋）")}</option>}
              </select>
              <span>{route.mode === "reviewer" ? tr("Selecting or changing a model disables review until explicitly enabled. Review cannot execute commands and requires per-request sharing consent.",
                "選擇或變更模型後會停用審查，須手動啟用。審查無法執行指令，每次請求仍須同意分享。") : tr("Selecting or changing a model disables proposals until explicitly enabled. Execution also requires backend permission.",
                "選擇或變更模型後會停用提案，須手動啟用。執行另須後端權限。")}</span>
            </>}
          </div>;
        })}
        </>}
        {section==="keys"&&<>
        {keys === null ? <p>{tr("Key management requires an administrator and enabled vault.", "金鑰管理需要管理員及已啟用的 Vault。")}</p>
          : keys.length === 0 ? <p>{tr("No vault-backed profiles.", "沒有使用 Vault 的模型。")}</p>
          : keys.map(item => <div className="rust-ai-row" key={item.id} data-key-id={item.id}>
            <span>{item.provider} / {item.model} — <span className="rust-key-status">{statusLabel(item.status)}</span></span>
            <div className="settings-inline-actions">
              {item.status !== "orphaned" && <button className="settings-btn settings-btn-secondary rust-key-edit" disabled={busy}
                onClick={() => { setSecret(""); setEditing(item.id); }}>{tr("Set key", "設定金鑰")}</button>}
              {item.status !== "missing" && <button className="settings-btn settings-btn-secondary rust-key-delete" disabled={busy}
                onClick={() => deleteKey(item)}>{tr("Delete key", "刪除金鑰")}</button>}
            </div>
            {editing === item.id && <form onSubmit={e => { e.preventDefault(); saveKey(item); }}>
              <label htmlFor="rust-api-key">{tr("New API key", "新 API Key")}</label>
              <input id="rust-api-key" className="settings-input" type="password" autoComplete="off"
                spellCheck={false} maxLength={4096} value={secret} onChange={e => setSecret(e.target.value)} disabled={busy}/>
              <button className="settings-btn settings-btn-primary rust-key-save" disabled={busy || !/^[!-~]{1,4096}$/.test(secret)}>{tr("Save key", "儲存金鑰")}</button>
              <button type="button" className="settings-btn settings-btn-secondary" onClick={() => { setSecret(""); setEditing(null); }}>{tr("Cancel", "取消")}</button>
            </form>}
          </div>)}
        </>}
      </>}
    </div></div>
  </section>;
}
