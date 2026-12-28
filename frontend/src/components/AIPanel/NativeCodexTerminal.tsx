"use client";
import {useEffect,useRef,useState,useSyncExternalStore} from "react";
import {nativeCliTerminal as registry,nativeLaunchHint} from "@/lib/nativeCliTerminal.mjs";
import type {ToolTargetOption} from "./RustToolPanel";

export default function NativeCodexTerminal({targets,zh,row}:{targets:ToolTargetOption[];zh:boolean;row:{available:boolean;path?:string;provider?:string;native_terminal_available?:boolean;candidates?:string[]}}){
  const [launcher,setLauncher]=useState("");
  const paths=row.candidates??[];
  const hint=nativeLaunchHint({...row,candidates:paths.includes(launcher)?[launcher]:paths});
  const cursor=row.provider==="cursor";
  const vendor=cursor?"Cursor":"Codex";
  const t=(en:string,tw:string)=>zh?tw:en;
  useSyncExternalStore(registry.subscribe,registry.snapshot,()=>0);
  const [selected,select]=useState(""),[attached,setAttached]=useState(false),[notice,setNotice]=useState("");
  const host=useRef<HTMLDivElement>(null), release=useRef<null|(()=>void)>(null);
  const available=targets.filter(target=>target.target.type==="local"&&registry.available(target.key));
  const key=available.some(x=>x.key===selected)?selected:(!selected&&available.length===1?available[0].key:"");
  useEffect(()=>()=>{release.current?.();},[]);
  function attach(){
    if(!key||!host.current)return;
    const end=registry.open(key,host.current,()=>{
      release.current=null;setAttached(false);
      setNotice(t("Terminal returned to its tab. No program was stopped.","終端機已回到原分頁，程式未被中止。"));
    });
    if(!end){setNotice(t("The selected terminal is unavailable. Select its active local tab.","選取的終端機無法使用，請切到該本機分頁。"));return;}
    release.current=end;setAttached(true);setNotice("");
  }
  return <section className="cli-chat native-codex" aria-label={t("Native "+vendor+" terminal","本機 "+vendor+" 終端機")}>
    <p>{t("This moves your existing terminal here. It does not copy chat history, open another shell, or start the CLI for you.","將目前的終端機移至此處，不複製對話紀錄、不另開 Shell，也不會自動執行 CLI。")}</p>
    <label>{t("Active local terminal","使用中的本機終端機")} <select value={key} onChange={e=>select(e.target.value)} disabled={attached}>
      <option value="">{t("Choose a local terminal","選擇本機終端機")}</option>
      {available.map(o=><option key={o.key} value={o.key}>{o.title}</option>)}
    </select></label>
    <button type="button" disabled={!attached&&!key} onClick={()=>attached?release.current?.():attach()}>
      {attached?t("Return terminal to tab","移回原終端分頁"):t("Show this terminal here","將這個終端機移到這裡")}
    </button>
    {!available.length&&<p>{t("Open a connected local terminal tab first. SSH tabs cannot use this computer’s CLI login.","請先開啟已連線的本機終端分頁；SSH 分頁無法沿用這台電腦的 CLI 登入。")}</p>}
    <details open={!attached}><summary>{t("How to use your existing login","如何沿用本機登入")}</summary>
    <p>{t("At a trusted local shell prompt (not inside SSH or another app), run the official CLI you installed:","先確認目前是本機 Shell，不是在 SSH 或其他程式內，再手動執行你安裝的官方 CLI：")}</p>
    {cursor&&paths.length>1&&<label>{t("Detected launcher","偵測到的啟動檔")} <select value={paths.includes(launcher)?launcher:paths[0]} onChange={e=>setLauncher(e.target.value)}>
      {paths.map(p=><option key={p} value={p}>{p}</option>)}
    </select></label>}
    <p>{hint.shell==="PATH"?t("If "+(cursor?"agent":"codex")+" is on PATH:","若 PATH 可找到 "+(cursor?"agent":"codex")+"："):(cursor?t("Detected launcher; review and run in ","偵測到啟動檔，請確認後使用 "):t("Verified path; run in ","已驗證路徑，請使用 "))+hint.shell+"："}</p>
    <code dir="ltr">{hint.command}</code>
    <button type="button" onClick={async()=>{
      try{await navigator.clipboard.writeText(hint.command);setNotice(t("Copied only. Review and run it yourself.","已複製，請自行確認後執行。"));}
      catch{setNotice(t("Select the command and copy it manually.","請選取指令並手動複製。"));}
    }}>{t("Copy launch command","複製啟動指令")}</button>
    <p>{t("The CLI uses its own account and settings. Type and review approval prompts in the terminal. Ctrl+C interrupts; use the CLI’s own exit command. Moving the terminal back does not stop it.","由 CLI 使用自己的帳戶與設定；直接在終端機輸入、檢視授權。Ctrl+C 中斷，使用 CLI 自己的離開指令。移回原分頁不會中止程式。")}</p>
    <p>{t("This is the official interactive CLI, not WinkTerm’s tool-free text chat. Only use your trusted CLI configuration. No previous WinkTerm messages are forwarded.","這是官方互動 CLI，不是 WinkTerm 的隔離純文字對話。請只使用可信任的 CLI 設定；WinkTerm 不會轉送既有對話。")}</p></details>
    {notice&&<p role="status">{notice}</p>}
    <div ref={host} className="terminal-container native-codex-host" data-attached={attached}/>
  </section>;
}
