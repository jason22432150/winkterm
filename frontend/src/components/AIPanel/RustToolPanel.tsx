"use client";

import { useEffect, useRef, useState } from "react";
import type { useChatWs } from "@/lib/chatWs";
import { useI18n } from "@/lib/i18n";
import { selectedOutput, displayToolText as visibleText, displayedOutputRange, type AnalysisSelection, type ByteRange, type ToolMode,
  type ToolTarget, type RustToolState } from "@/lib/rustToolProtocol";

export type ToolTargetOption = { key: string; title: string; target: ToolTarget };
type Chat = ReturnType<typeof useChatWs>;
type Tr = (en: string, zh: string, fr: string) => string;

function decode(bytes: Uint8Array) {
  try { return visibleText(new TextDecoder("utf-8", {fatal:true, ignoreBOM:true}).decode(bytes)); }
  catch { return null; }
}
function range(start: string, end: string): ByteRange | null {
  if (!start && !end) return null;
  if (!/^\d+$/.test(start) || !/^\d+$/.test(end)) throw new Error("Invalid byte range");
  return {start:Number(start),end:Number(end)};
}
function OutputAnalysis({ state, chat, tr, seconds }: {
  state: RustToolState; chat: Chat; tr: Tr; seconds: number;
}) {
  const [outStart, setOutStart] = useState("");
  const [outEnd, setOutEnd] = useState("");
  const [errStart, setErrStart] = useState("");
  const [errEnd, setErrEnd] = useState("");
  const [question, setQuestion] = useState("");
  const [consent, setConsent] = useState(false);
  const [selectionError, setSelectionError] = useState("");
  const stdoutRef = useRef<HTMLTextAreaElement>(null);
  const stderrRef = useRef<HTMLTextAreaElement>(null);
  let selection: AnalysisSelection | null = null;
  let previewOut: string | null = null, previewErr: string | null = null;
  let invalid = false;
  try {
    const stdout = range(outStart,outEnd), stderr = range(errStart,errEnd);
    previewOut = stdout ? selectedOutput(state.stdout,stdout) : null;
    previewErr = stderr ? selectedOutput(state.stderr,stderr) : null;
    if (stdout || stderr) selection = {stdout,stderr,question,consent};
  } catch { invalid = true; }
  const stream = (name: "stdout" | "stderr", bytes: Uint8Array | undefined,
    start: string, end: string, setStart: (s:string)=>void, setEnd: (s:string)=>void) => {
    const count = bytes?.length ?? 0;
    const decoded = bytes ? decode(bytes) : null;
    const outputRef = name === "stdout" ? stdoutRef : stderrRef;
    return <div className="rust-tool-stream">
      <strong>{name} ({count} bytes)</strong>
      {decoded !== null && count > 0 ?
        <textarea ref={outputRef} className="rust-tool-output" aria-label={name+" output"}
          value={decoded} readOnly spellCheck={false} dir="ltr" wrap="soft" /> :
        <pre dir="ltr">{decoded === null ? tr("Non-UTF-8 output","非 UTF-8 輸出","Sortie non UTF-8") : tr("(empty)","（空白）","(vide)")}</pre>}
      <button className="rust-tool-select-highlight" data-stream={name} type="button"
        disabled={!count || decoded===null || !seconds}
        onClick={()=>{
          setConsent(false);
          try {
            if (!bytes || !outputRef.current) throw new Error("No output");
            const chosen = displayedOutputRange(bytes,outputRef.current.selectionStart,outputRef.current.selectionEnd);
            setStart(String(chosen.start));setEnd(String(chosen.end));setSelectionError("");
          } catch {
            setStart("");setEnd("");setSelectionError(name);
          }
        }}>{tr("Use highlighted text","使用反白選取","Utiliser le texte sélectionné")}</button>
      <div className="rust-tool-range">
        <label>{tr("Start byte","起始位元組","Octet initial")}<input aria-label={name+" start"} inputMode="numeric" value={start} disabled={!count}
          onChange={e=>{setStart(e.target.value);setConsent(false);setSelectionError("");}} /></label>
        <label>{tr("End (exclusive)","結束位置（不含）","Fin exclue")}<input aria-label={name+" end"} inputMode="numeric" value={end} disabled={!count}
          onChange={e=>{setEnd(e.target.value);setConsent(false);setSelectionError("");}} /></label>
      </div>
      <button type="button" disabled={!count || count>8192 || decoded===null}
        onClick={()=>{setStart("0");setEnd(String(count));setConsent(false);setSelectionError("");}}>{tr("Select entire stream","選取全部","Tout sélectionner")}</button>
      <button type="button" onClick={()=>{setStart("");setEnd("");setConsent(false);setSelectionError("");}}>{tr("Clear selection","清除選取","Effacer")}</button>
    </div>;
  };
  const validQuestion = question.trim().length > 0 && new TextEncoder().encode(question).length <= 2048;
  return <div className="rust-tool-analysis">
    <strong>{tr("Analyze selected output","分析選取的輸出","Analyser la sélection")} · {seconds}s</strong>
    <p>{tr("Highlight text and apply the selection, or enter exact byte ranges (up to 8192 bytes each). Nothing is selected by default.",
      "反白文字後套用選取，或輸入精確位元組範圍（每個最多 8192 bytes）；預設不分享任何輸出。",
      "Surlignez le texte et appliquez la sélection, ou saisissez les plages exactes (8192 octets maximum chacune). Aucune sélection par défaut.")}</p>
    {stream("stdout",state.stdout,outStart,outEnd,setOutStart,setOutEnd)}
    {stream("stderr",state.stderr,errStart,errEnd,setErrStart,setErrEnd)}
    {selectionError && <p role="alert">{selectionError}: {tr("Highlight complete characters, then apply the selection.","請反白完整字元，再套用選取。","Sélectionnez des caractères complets, puis appliquez.")}</p>}
    {invalid && <p role="alert">{tr("Invalid range or incomplete UTF-8 character","範圍無效或切到不完整 UTF-8 字元","Plage ou caractère UTF-8 invalide")}</p>}
    <label>{tr("Question","分析問題","Question")}<textarea className="rust-tool-question" value={question}
      onChange={e=>{setQuestion(e.target.value);setConsent(false);}} maxLength={2048} /></label>
    {selection && !invalid && <div className="rust-tool-share-preview">
      <strong>{tr("Data to share with AI","即將分享給 AI 的資料","Données à transmettre")}: {state.provider} / {state.model}</strong>
      <pre dir="ltr">{visibleText(JSON.stringify({question,exit_code:state.exitCode,stdout:previewOut,stderr:previewErr},null,2))}</pre>
    </div>}
    <label className="rust-tool-consent"><input type="checkbox" checked={consent} disabled={!selection || invalid || !!selectionError || !validQuestion || !seconds}
      onChange={e=>setConsent(e.target.checked)} />{tr("I consent to send only these selected bytes, the question and exit code to the AI provider.",
      "我同意將上述選取內容、問題及結束代碼傳送給 AI 服務商。",
      "J’accepte de transmettre uniquement cette sélection, la question et le code de sortie au fournisseur IA.")}</label>
    <button className="rust-tool-analyze" type="button" disabled={!selection || invalid || !!selectionError || !validQuestion || !consent || !seconds}
      onClick={()=>{if(selection && !selectionError && !invalid && validQuestion && state.approvalId && consent && seconds) chat.analyzeRustTool(state.approvalId,selection);}}>
      {tr("Analyze","開始分析","Analyser")}</button>
  </div>;
}
export default function RustToolPanel({ chat, targets }: { chat: Chat; targets: ToolTargetOption[] }) {
  const { locale } = useI18n();
  const tr: Tr = (en,zh,fr)=>locale==="zh"?zh:locale==="fr"?fr:en;
  const [open,setOpen] = useState(false);
  const [mode,setMode] = useState<ToolMode>("ask");
  const [prompt,setPrompt] = useState("");
  const [targetKey,setTargetKey] = useState("");
  const [now,setNow] = useState(()=>Date.now());
  const state = chat.rustTool;
  const busy = chat.rustToolBusy;
  const chosen = targets.find(t=>t.key===targetKey);
  const deadline = state?.phase==="approval"?state.expiresAt:state?.phase==="completed"?state.resultExpiresAt:undefined;
  const seconds = deadline ? Math.max(0,Math.ceil((deadline-now)/1000)) : 0;
  useEffect(()=>{
    if (!deadline) return;
    setNow(Date.now());
    const timer = window.setInterval(()=>setNow(Date.now()),250);
    return ()=>window.clearInterval(timer);
  },[deadline]);
  const targetPresent = !state?.target || targets.some(t=>t.key===JSON.stringify(state.target));
  const targetName = state?.target && targets.find(t=>t.key===JSON.stringify(state.target))?.title;
  const locked = !chat.isConnected || chat.isStreaming || busy;
  // A socket change invalidates the prior target choice, even if its tab
  // remains visible. Require an explicit selection after reconnecting.
  useEffect(()=>{
    if (!chat.isConnected) { setTargetKey(""); setPrompt(""); }
  },[chat.isConnected]);
  const start = () => {
    if(locked || !prompt.trim() || (targetKey && !chosen)) return;
    const target = chosen?.target ?? null;
    const scope = target===null?"preview_only":target.type==="local"?"independent_local":"independent_ssh";
    if(chat.previewRustTool(mode,prompt.trim(),target,scope)) setPrompt("");
  };
  return <section className="rust-tool-panel" aria-label={tr("Rust AI tools","Rust AI 工具","Outils IA Rust")}>
    <button type="button" className="rust-tool-toggle" aria-expanded={open || !!state}
      onClick={()=>setOpen(v=>!v)} disabled={!!state}>
      {tr("AI command tools","AI 指令工具","Outils de commande IA")} {open || state ? "−" : "+"}</button>
    {(open || state) && <>
      <p>{tr("Preview first. Execution requires explicit approval and backend permission.",
        "先預覽指令；執行必須明確核准，並通過後端權限檢查。",
        "Prévisualisation d’abord. Exécution soumise à approbation et autorisation serveur.")}</p>
      {!state && <div className="rust-tool-form">
        <label>{tr("Mode","模式","Mode")}<select className="rust-tool-mode" value={mode} disabled={locked}
          onChange={e=>setMode(e.target.value==="craft"?"craft":"ask")}><option value="ask">Ask</option><option value="craft">Craft</option></select></label>
        <label>{tr("Target","執行目標","Cible")}<select className="rust-tool-target" value={targetKey} disabled={locked}
          onChange={e=>setTargetKey(e.target.value)}>
          <option value="">{tr("Preview only (no execution)","僅預覽（不執行）","Aperçu sans exécution")}</option>
          {targetKey && !chosen && <option value={targetKey} disabled>{tr("Target unavailable","目標已失效","Cible indisponible")}</option>}
          {targets.map(t=><option key={t.key} value={t.key}>{t.target.type==="local"?"Local":"SSH"} — {t.title} ({t.target.session_id})</option>)}
        </select></label>
        <label>{tr("Request","操作需求","Demande")}<textarea className="rust-tool-prompt" value={prompt} disabled={locked}
          onChange={e=>setPrompt(e.target.value)} maxLength={32768}/></label>
        <button type="button" className="rust-tool-preview" disabled={locked || !prompt.trim() || (!!targetKey && !chosen)}
          onClick={start}>{tr("Generate preview","產生指令預覽","Générer l’aperçu")}</button>
      </div>}
      {state && <div className="rust-tool-state" data-phase={state.phase}>
        <div role="status">{tr("Status","狀態","État")}: {state.status || state.phase}</div>
        {state.provider && <div>{state.provider} / {state.model}</div>}
        {state.target && <div>{tr("Target","目標","Cible")}: {state.target.type} — {targetName || tr("Unavailable","已失效","Indisponible")} ({state.target.session_id})</div>}
        {state.command && <pre className="rust-tool-command" dir="ltr">{visibleText(state.command)}</pre>}
        {state.previewText && <pre>{visibleText(state.previewText)}</pre>}
        {state.phase==="approval" && <>
          <p>{state.available ? tr("This runs an independent shell, not the interactive terminal.",
            "將使用獨立 Shell 執行，不會輸入目前互動終端。","Commande indépendante, hors terminal interactif.") :
            tr("Execution disabled; acknowledgement only.","執行未啟用，僅可確認預覽。","Exécution désactivée ; confirmation uniquement.")}</p>
          {state.cwd && <p>{tr("Working directory (not a sandbox)","工作目錄（不是沙箱）","Répertoire de travail (pas un bac à sable)")}: <code>{visibleText(state.cwd)}</code></p>}
          {state.notice && <p>{visibleText(state.notice)} {tr("","SSH 互動終端會暫停，取消可能中斷連線，無法保證遠端程序停止。","")}</p>}
          <div>{tr("Approval remaining","核准剩餘時間","Approbation restante")}: {seconds}s</div>
          <div className="ai-approval-actions">
            <button type="button" className="rust-tool-deny ai-approval-deny" disabled={!seconds || !chat.isConnected}
              onClick={()=>state.approvalId && chat.decideRustTool(state.approvalId,false)}>{tr("Deny","拒絕","Refuser")}</button>
            <button type="button" className="rust-tool-approve ai-approval-approve" disabled={!seconds || !targetPresent || !chat.isConnected}
              onClick={()=>state.approvalId && chat.decideRustTool(state.approvalId,true)}>{state.available?tr("Approve and execute","核准並執行","Approuver et exécuter"):tr("Acknowledge only","僅確認","Confirmer uniquement")}</button>
          </div>
        </>}
        {state.phase==="completed" && <>
          <strong>Exit Code: {state.exitCode ?? "—"}</strong>
          <OutputAnalysis key={state.approvalId} state={state} chat={chat} tr={tr} seconds={seconds}/>
        </>}
        {state.answer && <pre className="rust-tool-answer">{visibleText(state.answer)}</pre>}
        {state.message && <p>{visibleText(state.message)}</p>}
        {busy ? <button type="button" className="rust-tool-cancel" onClick={chat.cancelRustTool}>
          {tr("Cancel (disconnect chat)","取消（中斷聊天連線）","Annuler (déconnecter le chat)")}</button> :
          <button type="button" className="rust-tool-clear" onClick={()=>{chat.clearRustTool();setTargetKey("");}}>
            {tr("Clear tool result","清除工具結果","Effacer le résultat")}</button>}
      </div>}
    </>}
  </section>;
}
