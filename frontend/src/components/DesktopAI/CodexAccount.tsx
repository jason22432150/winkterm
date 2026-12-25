"use client";
import { useEffect, useCallback, useRef, useState } from "react";
import { getAccessKey } from "@/lib/auth";
import { parseAccountState,type AccountState } from "@/lib/codexAccount.mjs";
import { desktopRequest,DesktopRequestError } from "./Models";

const base="/api/desktop-ai/agents/account";
const WAIT_LIMIT=6*60*1000;
const STATUS_INTERVAL=1500;
type State=AccountState|"checking";
type Action="status"|"start"|"cancel";
type Flow={
  selection:string; token:string; origin:string; active:boolean;
  busy:boolean; queuedCancel?:boolean; last?:State; timer?:ReturnType<typeof setTimeout>;
  request?:AbortController; waitingUntil?:number;
};

/** A user may switch panels while authorization is in flight. The server
 * owns that bounded job. Reopening either panel rechecks the same selection.
 * No browser URL or account credential is stored or forwarded by React. */
export function useCodexAccount(selection:string|undefined|null) {
  const [snapshot,setSnapshot]=useState<{selection:string;state:State}>({selection:"",state:"checking"});
  const flow=useRef<Flow|null>(null);
  const authGeneration=getAccessKey();
  const perform=useCallback(async function run(action:Action) {
    const f=flow.current;
    if(!f||!f.active)return;
    if(f.busy){if(action==="cancel"&&f.last==="waiting")f.queuedCancel=true;return;}
    const valid=()=>f.active&&flow.current===f&&f.token!==""&&f.token===getAccessKey()&&f.origin===window.location.origin;
    if(!valid())return;
    f.busy=true;
    clearTimeout(f.timer);
    const c=new AbortController();
    f.request=c;
    if(action!=="status"||f.last!=="waiting")setSnapshot({selection:f.selection,state:"checking"});
    const watchdog=setTimeout(()=>c.abort(),30000);
    let next:State="failed";
    try{
      const value=await desktopRequest<unknown>(base+"/"+action,"POST",{
        selection:f.selection,...(action==="status"?{}:{confirmed:true}),
      },c.signal);
      next=parseAccountState(value);
    }catch(error){
      // Fixed, credential-free status; stale identity or forbidden requests
      // cannot enable Retry until the operator re-verifies their selection.
      if(error instanceof DesktopRequestError&&[401,403,409].includes(error.status))next="changed";
    }
    finally{
      clearTimeout(watchdog);
      if(!valid()){f.busy=false;return;}
      const previous=f.last;f.last=next;
      setSnapshot({selection:f.selection,state:next});
      if(next==="waiting"){
        f.waitingUntil??=Date.now()+WAIT_LIMIT;
        if(Date.now()<f.waitingUntil)f.timer=setTimeout(()=>void run("status"),STATUS_INTERVAL);
        else setSnapshot({selection:f.selection,state:"failed"});
      }else f.waitingUntil=undefined;
      // Wake the other mounted surface without sending any account data.
      // Keep this request marked busy while dispatching, avoiding self re-entry.
      if(action!=="status"||(previous==="waiting"&&next!=="waiting"))
        window.dispatchEvent(new Event("winkterm:codex-account"));
      f.busy=false;
      if(f.queuedCancel){
        f.queuedCancel=false;
        if(next==="waiting")void run("cancel");
      }
    }
  },[]);
  useEffect(()=>{
    if(!selection||!authGeneration)return;
    const f:Flow={selection,token:authGeneration,origin:window.location.origin,active:true,busy:false};
    flow.current=f;
    const focus=()=>void perform("status");
    const visible=()=>{if(document.visibilityState==="visible")focus();};
    const changed=()=>focus();
    window.addEventListener("focus",focus);
    window.addEventListener("winkterm:codex-account",changed);
    document.addEventListener("visibilitychange",visible);
    void perform("status");
    return()=>{
      f.active=false;
      f.request?.abort();
      clearTimeout(f.timer);
      if(flow.current===f)flow.current=null;
      window.removeEventListener("focus",focus);
      window.removeEventListener("winkterm:codex-account",changed);
      document.removeEventListener("visibilitychange",visible);
    };
  },[selection,authGeneration,perform]);
  const state:State=flow.current?.token===authGeneration&&snapshot.selection===selection?snapshot.state:"checking";
  return {state,
    check:()=>void perform("status"),
    start:()=>void perform("start"),
    cancel:()=>void perform("cancel")};
}

export function CodexAccountPanel({account,zh,disabled=false}:{account:ReturnType<typeof useCodexAccount>;zh:boolean;disabled?:boolean}){
  const t=(english:string,chinese:string)=>zh?chinese:english;
  const messages:Record<State,string>={
    checking:t("Checking Codex account…","正在檢查 Codex 帳號…"),
    connected:t("Connected to Codex","已連接 Codex"),
    not_connected:t("Not connected","尚未連接"),
    waiting:t("Waiting for browser authorization","等待瀏覽器授權"),
    failed:t("Could not verify sign-in","無法確認登入狀態"),
    expired:t("Sign-in expired","登入已過期"),
    cancelled:t("Sign-in cancelled","已取消登入"),
    changed:t("Account or selection changed","帳號或所選 CLI 已變更"),
  };
  const state=account.state;
  return <section data-codex-account className="cli-chat-help">
    <strong role="status" aria-live="polite">{messages[state]}</strong>
    {state==="waiting"?<p>{t("Complete the official ChatGPT sign-in in your browser, then return here. The app checks automatically.","請在瀏覽器完成官方 ChatGPT 登入，再返回此畫面。App 會自動檢查狀態。")}</p>:
      state==="changed"?<p>{t("Verify the intended Codex CLI again before continuing. The app will not automatically switch accounts.","請重新驗證要使用的 Codex CLI；App 不會自動切換帳號。")}</p>:
      state!=="connected"&&<p>{t("Use your own eligible ChatGPT account. The app opens the official browser sign-in only when you click below. No API key or manual command is needed.","使用你自己的合資格 ChatGPT 帳號。按下按鈕後才會開啟官方瀏覽器登入，不需要 API 金鑰或手動指令。")}</p>}
    <div className="settings-inline-actions">
      {state==="waiting"?<button type="button" className="settings-btn settings-btn-secondary" disabled={disabled} onClick={account.cancel}>{t("Cancel sign-in","取消登入")}</button>:
      !["connected","checking","changed"].includes(state)&&<button type="button" className="settings-btn settings-btn-primary" disabled={disabled} onClick={account.start}>{t("Sign in with ChatGPT","使用 ChatGPT 登入")}</button>}
      <button type="button" className="settings-btn settings-btn-secondary" disabled={disabled||state==="checking"} onClick={account.check}>{t("Check account status","檢查帳號狀態")}</button>
    </div>
  </section>;
}
