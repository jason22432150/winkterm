"use client";
import {useEffect,useRef,useState,useMemo} from "react";
import {desktopRequest,DesktopRequestError} from "../DesktopAI/Models";
import {CodexAccountPanel,useCodexAccount} from "../DesktopAI/CodexAccount";
import {getAccessKey} from "@/lib/auth";
import {buildCliMessages,CLI_DEFAULT,modelChoices,parseModelCatalog,cliFailureText,type CLIMessage,type CLIRow} from "@/lib/cliChat.mjs";

import NativeCodexTerminal from "./NativeCodexTerminal";
import SharedPtyPanel from "./SharedPtyPanel";
import type {ToolTargetOption} from "./RustToolPanel";
import {newChatId} from "@/lib/chatTransport";

const base="/api/desktop-ai/agents";
export const names={codex:"Codex CLI",claude:"Claude Code",cursor:"Cursor CLI"};
type Job={id:string;mode:string;state:string;answer?:string;failure_stage?:unknown;failure_reason?:unknown};
type Turn={id?:string;cancelled:boolean;cancelRequest?:Promise<unknown>;token:string;origin:string};
const taskID=(x:unknown):x is string=>typeof x==="string"&&/^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/i.test(x);
function sameIdentity(t:Turn){return !!t.token&&t.token===getAccessKey()&&t.origin===location.origin;}
async function cancelJob(t:Turn){
  t.cancelled=true;
  if(!t.id||!sameIdentity(t))return;
  // Share an in-flight cancellation instead of reporting it as confirmed early.
  t.cancelRequest??=desktopRequest(base+"/"+t.id+"/cancel","POST");
  await t.cancelRequest;
}
const wait=(ms:number)=>new Promise(r=>setTimeout(r,ms));

type Props={row:CLIRow;zh:boolean;refresh:()=>void;onSetup:()=>void;targets?:ToolTargetOption[];allowNative?:boolean};
export default function CliChatPanel(props:Props){
  const [native,setNative]=useState(false),[busy,setBusy]=useState(false);
  const eligible=props.allowNative&&props.row.provider==="codex";
  // Windows Cursor uses the user's local ConPTY. It must never be sent to
  // an isolated /discover, /login, /chat or /start API.
  if(props.allowNative&&props.row.provider==="cursor"&&props.row.native_terminal_available===true)
    return <NativeCodexTerminal row={props.row} targets={props.targets||[]} zh={props.zh}/>;
  return <>{eligible&&<label className="cli-chat-source">
    {props.zh?"Codex 使用方式":"Codex session mode"}
    <select aria-label={props.zh?"Codex 使用方式":"Codex session mode"} value={native?"native":"isolated"} disabled={busy}
      onChange={e=>setNative(e.target.value==="native")}>
      <option value="isolated">{props.zh?"隔離文字對話（預設）":"Isolated text chat (default)"}</option>
      <option value="native">{props.zh?"本機 Codex 終端機（沿用登入）":"Native Codex terminal (existing login)"}</option>
    </select></label>}
    {eligible&&native?<NativeCodexTerminal row={props.row} targets={props.targets||[]} zh={props.zh}/>:<IsolatedCliChatPanel {...props} reportBusy={setBusy}/>}
  </>;
}
function IsolatedCliChatPanel({row,zh,refresh,onSetup,targets=[],reportBusy}:Props&{reportBusy:(busy:boolean)=>void}){
  const tr=(en:string,tw:string)=>zh?tw:en;
  const [model,setModel]=useState(CLI_DEFAULT),[catalog,setCatalog]=useState<string[]>([]),[defaultModel,setDefaultModel]=useState<string|null>(null),[loading,setLoading]=useState(false);
  const [draft,setDraft]=useState(""),[history,setHistory]=useState<CLIMessage[]>([]),[busy,setBusy]=useState(false);
  const [status,setStatus]=useState(""),[pending,setPending]=useState("");
  useEffect(()=>{reportBusy(busy);return()=>reportBusy(false);},[busy,reportBusy]);
  const account=useCodexAccount(row.usable&&row.provider==="codex"?row.chat_selection:undefined);
  const connected=account.state==="connected";
  const running=useRef<Turn|null>(null),alive=useRef(true),revision=useRef(0),end=useRef<HTMLDivElement>(null);
  const [sharedAnswer,setSharedAnswer]=useState<{id:string;text:string}|null>(null),[chatEpoch,setChatEpoch]=useState(0);
  const sharedScope=useMemo(()=>newChatId(),[model,chatEpoch,row.provider,row.chat_selection,row.chat_capability]);
  useEffect(()=>{revision.current++;alive.current=true;return()=>{alive.current=false;const t=running.current;if(t)void cancelJob(t).catch(()=>{});};},[]);
  useEffect(()=>{end.current?.scrollIntoView({block:"nearest"});},[pending,history,status]);
  useEffect(()=>{
    if(!["checking","connected","waiting"].includes(account.state)){
      revision.current++;setLoading(false);setCatalog([]);setDefaultModel(null);setHistory([]);setSharedAnswer(null);setChatEpoch(x=>x+1);
      const t=running.current;if(t)void cancelJob(t).catch(()=>{});
    }
  },[account.state]);
  const choices=modelChoices(row,catalog,model);
  const defaultLabel=tr("CLI default","官方 CLI 預設模型")+" ("+(defaultModel??tr("unknown until model list is loaded","尚未取得模型清單"))+")";
  function reset(m:string,keepDraft=false){revision.current++;setChatEpoch(x=>x+1);setSharedAnswer(null);setModel(m);setHistory([]);if(!keepDraft)setDraft("");setStatus("");setPending("");setLoading(false);}
  async function models(){
    if(loading||busy||!connected||running.current)return;
    const epoch=++revision.current;setLoading(true);setStatus("");
    try{const v=await desktopRequest<{models?:unknown;default_model?:unknown;failure_reason?:unknown}>(base+"/model-catalog","POST",{provider:row.provider,selection:row.chat_selection,confirmed:true});
      if(alive.current&&epoch===revision.current){
        const incoming=parseModelCatalog(v);
        setCatalog(incoming.models);setDefaultModel(incoming.defaultModel);
        if(v?.failure_reason==="cleanup_failed")setStatus(tr("The CLI process cleanup was not confirmed. Restart WinkTerm before using this CLI again.","尚未確認 CLI 程序已清理。再次使用前請重新啟動 WinkTerm。"));
        else if(!incoming.models.length)setStatus(tr("No confirmed model list was returned. Model availability is unknown.","未取得可確認的模型清單；模型可用性未知。"));
      }}
    catch(e){if(alive.current&&epoch===revision.current){
      setDefaultModel(null);setCatalog([]);
      if(e instanceof DesktopRequestError&&[401,403,409].includes(e.status))account.check();
      setStatus(tr("Could not read the model list. Your selection has not changed.","無法讀取模型清單。未變更已選模型。"));
    }}
    finally{if(alive.current&&epoch===revision.current)setLoading(false);}
  }
  const reasons:Record<string,string>={
    login_required:tr("Sign in to this CLI here, then send again.","請在此登入這個 CLI，再重新傳送。"),
    changed:tr("CLI or login changed. Verify it again in Local agents and start a new chat.","CLI 或登入狀態已改變。請至本機代理重新驗證，再開新對話。"),
    timeout:tr("The CLI timed out. Nothing was retried.","CLI 回應逾時，未自動重送。"),
    cancelled:tr("Stopped.","已停止。"),failed:tr("CLI did not return a text reply. Check account, model and CLI version.","CLI 未傳回文字回覆。請確認登入、模型及 CLI 版本。")
  };
  const jobFailure=(job:Job)=>job.state==="failed"?cliFailureText(job,zh):
    job.state==="cleanup_failed"?tr("The CLI process cleanup was not confirmed. Restart WinkTerm before using this CLI again. Nothing was retried.","尚未確認 CLI 程序已清理。再次使用前請重新啟動 WinkTerm。未自動重送。"):reasons[job.state]||cliFailureText(job,zh);
  async function send(shared?:{id:string;prompt:string}){
    const msgs=buildCliMessages(shared?[]:history,shared?shared.prompt:draft.trim());if(!row.usable||!connected||!msgs||loading||running.current)return;
    const t:Turn={cancelled:false,token:getAccessKey(),origin:location.origin};running.current=t;
    setSharedAnswer(null);
    setBusy(true);if(!shared){setPending(msgs[msgs.length-1].content);setDraft("");}setStatus(tr("Waiting for a CLI reply…","正在等候 CLI 回覆…"));
    const valid=()=>alive.current&&running.current===t&&sameIdentity(t);
    try{
      // Keep the start response even on unmount: if already accepted, its returned ID must be cancelled.
      let job=await desktopRequest<Job>(base+"/chat","POST",{provider:row.provider,selection:row.chat_selection,model,messages:msgs,confirmed:true});
      if(!taskID(job.id)||job.mode!=="text_chat")throw new Error("invalid job");
      t.id=job.id;
      const deadline=Date.now()+150000;
      while(true){
        if(!valid()){await cancelJob(t);break;}
        if(Date.now()>deadline)throw new Error("status timeout");
        if(t.cancelled){
          await cancelJob(t);
          const last:Job=await desktopRequest<Job>(base+"/"+t.id);
          if(!valid())break;
          if(last.id!==t.id||last.mode!=="text_chat")throw new Error("invalid status");
          if(last.state==="running"||last.state==="cancelling"){await wait(300);continue;}
          setStatus(last.state==="cancelled"?reasons.cancelled:last.state==="completed"?
            tr("Already completed before stop.","這次回覆在停止前已完成。"):jobFailure(last));
          break;
        }
        if(job.state==="completed"){
          if(typeof job.answer!=="string"||!job.answer.trim()||new TextEncoder().encode(job.answer).length>32768)throw new Error("invalid answer");
          if(shared)setSharedAnswer({id:shared.id,text:job.answer});
          else setHistory([...msgs,{role:"assistant",content:job.answer}]);
          setStatus("");break;
        }
        if(job.state!=="running"&&job.state!=="cancelling"){
          if(job.state==="changed"||job.state==="login_required"){setHistory([]);setSharedAnswer(null);setCatalog([]);setDefaultModel(null);account.check();}
          setStatus(jobFailure(job));if(!shared)setDraft(msgs[msgs.length-1].content);break;
        }
        await wait(300);if(!valid()||t.cancelled)continue;
        const next:Job=await desktopRequest<Job>(base+"/"+t.id);
        if(next.id!==t.id||next.mode!=="text_chat")throw new Error("invalid job");
        job=next;
      }
    }catch(e){
      try{await cancelJob(t);}catch{/* a lost network response never authorizes a retry */}
      if(valid()&&e instanceof DesktopRequestError&&[401,403,409].includes(e.status)){setHistory([]);setDraft("");setStatus(e.status===409?reasons.changed:reasons.login_required);refresh();account.check();}
      else if(valid()){setStatus(tr("Could not confirm the result. No automatic retry; check Local agents before sending again.","無法確認結果，未自動重送；請先查看本機代理狀態。"));if(!shared)setDraft(msgs[msgs.length-1].content);}
    }finally{
      if(alive.current&&running.current===t){setBusy(false);setPending("");if(!sameIdentity(t)){setHistory([]);setDraft("");setStatus(tr("Session changed. Reopen the panel.","登入工作階段已變更，請重新開啟面板。"));}}
      if(running.current===t)running.current=null;
    }
  }
  async function stop(){
    const t=running.current;if(!t)return;
    setSharedAnswer(null);setChatEpoch(x=>x+1);
    setStatus(tr("Stopping…","正在停止…"));
    try{await cancelJob(t);}catch{if(alive.current)setStatus(tr("Could not confirm cancellation.","尚未確認取消結果。"));}
  }
  return <section className="cli-chat" aria-label={names[row.provider]+" Chat"}>
    {!row.usable?<div className="cli-chat-empty"><strong>{names[row.provider]}</strong>
      <p>{row.chat_capability==="unsupported_platform"?tr("Text chat with this CLI is not supported on this platform.","此平台尚不支援這個 CLI 的純文字對話。"):
        row.provider==="codex"&&!row.available?tr("Open AI workspace → Local agents to verify the installed Codex CLI, then sign in to its private account. No API key is needed.","請至「AI 工作區 → 本機代理」驗證已安裝的 Codex CLI 並登入專用帳號，不需 API 金鑰。"):
        row.provider==="codex"&&row.chat_capability!=="text_only"?tr("This build supports tool-free chat with Codex CLI 0.180.0. The verified CLI version is not supported; other versions are not assumed compatible.","此版本的純文字對話支援 Codex CLI 0.180.0；目前已驗證的 CLI 版本不受支援，其他版本不預設相容。"):
        row.chat_capability==="official_cli_only"?tr("Use the official interactive CLI in Local agents. Subscription chat is not bridged to this panel.","可至本機代理使用官方 CLI 互動介面；本側欄不會代用訂閱帳號傳送訊息。"):
        row.chat_capability!=="text_only"?tr("This CLI cannot guarantee tool-free chat here. No commands or messages will be sent.","此 CLI 目前無法保證停用所有工具，因此不會發送訊息或執行指令。"):
        tr("Verify this CLI in AI workspace → Local agents first. No API key is needed.","請先到「AI 工作區 → 本機代理」驗證此 CLI，不必填 API 金鑰。")}</p>
      <button onClick={onSetup}>{tr("Open Local agents","開啟本機代理")}</button> <button onClick={refresh}>{tr("Refresh status","重新檢查")}</button></div>:<>
      <CodexAccountPanel account={account} zh={zh} disabled={busy||loading}/>
      <div className="cli-chat-controls"><label>{tr("Model","模型")} <select aria-label={tr("CLI model","CLI 模型")} value={model} onChange={e=>reset(e.target.value,true)} disabled={busy||loading}>
        {choices.map(x=><option key={x} value={x}>{x===CLI_DEFAULT?defaultLabel:x}</option>)}</select></label>
        <button disabled={busy||loading||!connected} onClick={models}>{tr("Get models","讀取模型")}</button>
        <button disabled={busy||loading||(!history.length&&!draft&&!status)} onClick={()=>reset(model)}>{tr("New chat","新對話")}</button></div>
      <p className="cli-chat-help">{tr("The CLI default may not be available to your account.","帳號不一定有權使用 CLI 預設模型。")} {tr("The model list is from the CLI; it does not guarantee access or quota.","模型清單由 CLI 提供，不保證帳號有使用權限或額度。")}</p>
      {model!==CLI_DEFAULT&&!catalog.includes(model)&&<p className="cli-chat-help">{tr("Your selected model is not in the current catalog. Choose another model manually if needed; WinkTerm will not switch automatically.","所選模型不在目前清單，必要時請手動選擇其他模型；WinkTerm 不會自動切換。")}</p>}
      {connected&&<SharedPtyPanel key={sharedScope} scope={sharedScope} targets={targets} zh={zh}
        source={names[row.provider]+" / "+(model===CLI_DEFAULT?tr("CLI default","CLI 預設"):model)}
        busy={busy||loading} answer={sharedAnswer}
        onRequest={(prompt,id)=>{
          if(busy||loading||running.current||!row.usable||!connected||!buildCliMessages([],prompt))return false;
          void send({id,prompt});return true;
        }}/>}
      <p className="cli-chat-help">{tr("Ordinary Chat does not share the terminal. Shared terminal sends only your question or the excerpt you review, to this selected CLI account. Changing the source or model starts fresh.","一般對話不會分享終端內容。「共用終端機」只會將問題或你檢查過的摘錄送到所選 CLI 帳號。切換模型或來源會開啟新對話。")}</p>
      <div className="ai-messages" role="log" aria-live="polite">{history.map((m,i)=><div key={i} className="cli-chat-bubble"><b>{m.role==="user"?tr("You","你"):names[row.provider]}</b><p>{m.content}</p></div>)}
        {pending&&<div className="cli-chat-bubble"><b>{tr("You","你")}</b><p>{pending}</p></div>}
        {status&&<p role="status">{status}</p>}<div ref={end}/></div>
      <form className="cli-chat-compose" onSubmit={e=>{e.preventDefault();void send();}}>
        <textarea placeholder={tr("Message your CLI…","輸入訊息給 CLI…")} aria-label={tr("CLI message","CLI 訊息")} value={draft} disabled={busy||loading||!connected} onChange={e=>setDraft(e.target.value)}
          onKeyDown={e=>{if(e.key==="Enter"&&!e.shiftKey&&!e.nativeEvent.isComposing&&e.nativeEvent.keyCode!==229){e.preventDefault();void send();}}}/>
        {draft&&!buildCliMessages([],draft.trim())&&draft.trim()&&<small>{tr("Maximum 8,192 UTF-8 bytes per message.","每則訊息最多 8,192 個 UTF-8 位元組。")}</small>}
        <div><button type="button" onClick={onSetup}>{tr("Account setup","帳號設定")}</button>
        {busy?<button type="button" onClick={()=>void stop()}>{tr("Stop","停止")}</button>:<button type="submit" disabled={loading||!connected||!buildCliMessages([],draft.trim())}>{tr("Send","傳送")}</button>}</div></form>
    </>}
  </section>;
}
