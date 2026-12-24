"use client";

import { useEffect, useRef, useState } from "react";
import axios from "@/lib/axios";
import { getApiBaseUrl } from "@/lib/config";
import { getAccessKey } from "@/lib/auth";
import { useI18n } from "@/lib/i18n";
import { chatApiOrigin } from "@/lib/chatTransport";
import { assertSafeTransport } from "@/components/RustSSHPanel/credentialAuth";
import { displayToolText } from "@/lib/rustToolProtocol";
import { reviewerDestination, sameReviewer, reviewPayload, reviewBytes, type ReviewerDestination } from "@/lib/rustReviewer";

type Scope = {origin:string; token:string};
function currentScope(): Scope {
  const configured = getApiBaseUrl(), actual = axios.defaults.baseURL || "";
  assertSafeTransport(window.location.href,configured,actual);
  return {origin:chatApiOrigin(window.location.href,configured,actual),token:getAccessKey()};
}
function checkScope(scope: Scope) {
  const now = currentScope();
  if (now.origin !== scope.origin || now.token !== scope.token) throw new Error("Backend or identity changed");
}
async function request(scope: Scope,path: string,signal: AbortSignal,body?: unknown): Promise<unknown> {
  checkScope(scope);
  const response = await fetch(scope.origin + path,{
    method:body === undefined ? "GET" : "POST",
    headers:{"X-Access-Key":scope.token,"Content-Type":"application/json"},
    cache:"no-store",credentials:"same-origin",redirect:"error",signal,
    ...(body === undefined ? {} : {body:JSON.stringify(body)}),
  });
  checkScope(scope);
  if (!response.ok) throw new Error("Reviewer request failed");
  return response.json();
}
export default function RustReviewerPanel() {
  const {locale} = useI18n();
  const tr = (en:string,zh:string,fr:string) => locale === "zh" ? zh : locale === "fr" ? fr : en;
  const [open,setOpen] = useState(false);
  const [destination,setDestination] = useState<ReviewerDestination|null>(null);
  const [question,setQuestion] = useState("");
  const [material,setMaterial] = useState("");
  const [consent,setConsent] = useState(false);
  const [busy,setBusy] = useState(false);
  const [answer,setAnswer] = useState("");
  const [status,setStatus] = useState<"idle"|"loading"|"ready"|"unavailable"|"running"|"done"|"failed"|"cancelled">("idle");
  const scopeRef = useRef<Scope|null>(null);
  const operation = useRef<AbortController|null>(null);
  const cancel = () => {
    operation.current?.abort();
    operation.current = null;
    setBusy(false);
    setConsent(false);
    setAnswer("");
  };
  useEffect(()=>()=>{operation.current?.abort(); operation.current=null; scopeRef.current=null;},[]);
  // Detect identity/backend edits even when this panel remains mounted.
  useEffect(()=>{
    if (!open) return;
    const timer = window.setInterval(()=>{
      if (!scopeRef.current) return;
      try { checkScope(scopeRef.current); }
      catch {
        operation.current?.abort(); operation.current=null; scopeRef.current=null;
        setBusy(false); setConsent(false); setDestination(null);
        setQuestion(""); setMaterial(""); setAnswer(""); setStatus("unavailable");
      }
    },500);
    return ()=>window.clearInterval(timer);
  },[open]);

  async function refresh() {
    if (operation.current) return;
    setConsent(false); setDestination(null); setAnswer(""); setBusy(true); setStatus("loading");
    const controller = new AbortController();
    operation.current = controller;
    const deadline = window.setTimeout(()=>controller.abort(),10000);
    try {
      const scope = currentScope();
      scopeRef.current = scope;
      const [identity,inventory] = await Promise.all([
        request(scope,"/api/auth/status",controller.signal),
        request(scope,"/api/ai/models",controller.signal),
      ]);
      if (operation.current !== controller) return;
      checkScope(scope);
      const who = identity as {authenticated?:boolean;role?:string};
      const next = who.authenticated && ["admin","operator"].includes(who.role || "") ? reviewerDestination(inventory) : null;
      setDestination(next); setStatus(next ? "ready" : "unavailable");
    } catch {
      if (operation.current === controller) setStatus("unavailable");
    } finally {
      window.clearTimeout(deadline);
      if (operation.current === controller) {operation.current=null; setBusy(false);}
    }
  }

  async function submit() {
    const scope = scopeRef.current;
    const payload = reviewPayload(destination,question,material,consent);
    if (!scope || !payload || operation.current) return;
    const controller = new AbortController();
    operation.current = controller;
    setBusy(true); setConsent(false); setAnswer(""); setStatus("running");
    const deadline = window.setTimeout(()=>controller.abort(),70000);
    try {
      // Recheck the canonical configured provider/model before sharing input.
      const next = reviewerDestination(await request(scope,"/api/ai/models",controller.signal));
      if (operation.current !== controller) return;
      if (!sameReviewer(destination,next)) {
        setDestination(null); setStatus("unavailable"); return;
      }
      const response = await request(scope,"/api/ai/reviewer",controller.signal,payload) as {content?:unknown};
      if (operation.current !== controller) return;
      checkScope(scope);
      if (typeof response.content !== "string" || !response.content.trim() || reviewBytes(response.content)>8192)
        throw new Error("Invalid reviewer result");
      setAnswer(response.content); setStatus("done");
    } catch {
      if (operation.current === controller) setStatus("failed");
    } finally {
      window.clearTimeout(deadline);
      if (operation.current === controller) {operation.current=null; setBusy(false);}
    }
  }

  function toggle() {
    if (open) {
      cancel(); scopeRef.current=null; setDestination(null);
      setQuestion(""); setMaterial(""); setStatus("idle"); setOpen(false);
    } else {setOpen(true); void refresh();}
  }
  const payload = reviewPayload(destination,question,material,true);
  const change = (setter:(value:string)=>void,value:string) => {
    setter(value); setConsent(false); setAnswer("");
    if (destination) setStatus("ready");
  };
  return <section className="rust-tool-panel rust-reviewer-panel" aria-label="Reviewer">
    <button className="rust-tool-toggle rust-reviewer-toggle" type="button" aria-expanded={open} onClick={toggle}>
      {tr("Reviewer (read only)","Reviewer 唯讀審查","Reviewer (lecture seule)")}
    </button>
    {open && <div aria-busy={busy} data-status={status} className="rust-reviewer-body">
      <p>{tr("Paste only the material you intend to share. No terminal access, execution or chat history.","僅貼上你要分享的內容。不會讀取終端、執行指令或使用聊天歷史。","Collez uniquement les données à partager. Aucun accès au terminal, exécution ou historique.")}</p>
      <button type="button" className="rust-reviewer-refresh" disabled={busy} onClick={()=>void refresh()}>
        {tr("Refresh model","重新讀取模型","Actualiser le modèle")}</button>
      {destination && <strong className="rust-reviewer-destination">{displayToolText(destination.provider+" / "+destination.model)}</strong>}
      <p role="status" className="rust-reviewer-status">{({
        idle:"",loading:tr("Loading model…","讀取模型中…","Chargement…"),ready:"",
        unavailable:tr("Reviewer unavailable or changed. Configure its read-only route and refresh.","審查模型未設定、已停用或已變更，請檢查設定並重新讀取。","Reviewer indisponible ou modifié. Vérifiez la configuration."),
        running:tr("Reviewing…","審查中…","Analyse…"),done:tr("Review complete","審查完成","Analyse terminée"),
        failed:tr("Review failed or timed out. Check the model and consent again.","審查失敗或逾時，請檢查模型並重新同意。","Échec ou délai dépassé. Vérifiez le modèle et renouvelez le consentement."),
        cancelled:tr("Cancelled locally; data already sent cannot be recalled.","已在本機取消；已傳送的資料無法收回。","Annulé localement ; les données envoyées ne peuvent pas être rappelées."),
      })[status]}</p>
      <label>{tr("Question","審查問題","Question")}
        <textarea className="rust-reviewer-question" value={question} disabled={busy} maxLength={2048} onChange={e=>change(setQuestion,e.target.value)}/>
        <span>{reviewBytes(question)} / 2048 bytes</span>
      </label>
      <label>{tr("Material","審查內容","Contenu")}
        <textarea className="rust-reviewer-material" value={material} disabled={busy} maxLength={8192} spellCheck={false} onChange={e=>change(setMaterial,e.target.value)}/>
        <span>{reviewBytes(material)} / 8192 bytes</span>
      </label>
      {payload && <div className="rust-tool-share-preview rust-reviewer-preview">
        <strong>{tr("Data to share (JSON)","將分享的資料（JSON）","Données à partager (JSON)")}</strong>
        <pre dir="ltr">{displayToolText(JSON.stringify({question,material},null,2))}</pre>
      </div>}
      <label className="rust-tool-consent">
        <input type="checkbox" className="rust-reviewer-consent" checked={consent} disabled={!payload||busy}
          onChange={e=>setConsent(e.target.checked)}/>
        {tr("I consent to sending this material and question to the displayed model. Provider retention and charges may apply.","我同意將上述問題與內容傳送給顯示的模型。Provider 可能保留資料及收費。","Je consens à envoyer ces données au modèle affiché. Des frais et une conservation sont possibles.")}
      </label>
      <button type="button" className="rust-reviewer-submit" disabled={!payload||!consent||busy} onClick={()=>void submit()}>
        {tr("Start review","開始審查","Analyser")}</button>
      {busy && <button type="button" className="rust-reviewer-cancel" onClick={()=>{cancel();setStatus("cancelled");}}>
        {tr("Cancel locally","取消（本機）","Annuler localement")}</button>}
      {!busy && <button type="button" className="rust-reviewer-clear" onClick={()=>{setQuestion("");setMaterial("");setAnswer("");setConsent(false);setStatus(destination?"ready":"unavailable");}}>
        {tr("Clear","清除","Effacer")}</button>}
      {answer && <pre className="rust-reviewer-answer" dir="ltr">{displayToolText(answer)}</pre>}
    </div>}
  </section>;
}
