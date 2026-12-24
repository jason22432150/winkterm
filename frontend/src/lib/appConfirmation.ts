"use client";
import {useCallback,useLayoutEffect,useRef} from "react";
import {getAccessKey} from "./auth";
import {getApiBaseUrl} from "./config";
import {confirmationScopeMatches,confirmationWords,type ConfirmationScope} from "./confirmationPolicy";

type Options={title?:string;detail?:string;confirmLabel?:string;danger?:boolean};
type PromptOptions=Options&{initial:string};
let pending=false;
function scope():ConfirmationScope{
  return {origin:location.origin,href:location.href,backend:getApiBaseUrl(),access:getAccessKey()};
}
/** DOM dialog is rendered inside the WKWebView; it never invokes a native
 * JS dialog, evaluates markup, or attaches a privileged callback to text.
 * A single modal exists globally. Pending requests fail closed. */
function ask(locale:string,message:string,opts:Options|PromptOptions,signal:AbortSignal):Promise<string|null>{
  if(pending||signal.aborted||typeof document==="undefined")return Promise.resolve(null);
  let captured:ConfirmationScope;
  try{captured=scope();}catch{return Promise.resolve(null);}
  const words=confirmationWords(locale);
  return new Promise(resolve=>{
    const previous=document.activeElement instanceof HTMLElement?document.activeElement:null;
    const dialog=document.createElement("dialog");
    if(typeof dialog.showModal!=="function"){resolve(null);return;}
    dialog.className="wink-confirm-dialog";
    dialog.setAttribute("aria-labelledby","wink-confirm-title");
    dialog.setAttribute("aria-describedby","wink-confirm-message");
    dialog.setAttribute("aria-modal","true");
    const title=document.createElement("h2");title.id="wink-confirm-title";title.textContent=opts.title||words.title;
    const description=document.createElement("p");description.id="wink-confirm-message";description.textContent=message;
    dialog.append(title,description);
    if(opts.detail){const detail=document.createElement("pre");detail.className="wink-confirm-detail";detail.textContent=opts.detail;dialog.append(detail);}
    let input:HTMLInputElement|undefined;
    if("initial" in opts){
      input=document.createElement("input");input.type="text";input.value=opts.initial;input.maxLength=256;
      input.setAttribute("aria-label",opts.title||words.title);dialog.append(input);
    }
    const actions=document.createElement("div");actions.className="wink-confirm-actions";
    const cancel=document.createElement("button");cancel.type="button";cancel.textContent=words.cancel;cancel.className="wink-confirm-cancel";
    const accept=document.createElement("button");accept.type="button";accept.textContent=opts.confirmLabel||words.ok;accept.className="wink-confirm-accept";
    if(opts.danger)accept.classList.add("danger");
    actions.append(cancel,accept);dialog.append(actions);
    let done=false;
    const finish=(value:string|null)=>{
      if(done)return;done=true;pending=false;
      signal.removeEventListener("abort",abort);window.removeEventListener("pagehide",abort);
      window.removeEventListener("storage",storage);
      try{if(dialog.open)dialog.close();}catch{/* fail closed */}
      dialog.remove();
      if(previous?.isConnected)previous.focus({preventScroll:true});
      resolve(value);
    };
    const abort=()=>finish(null);
    const storage=(e:StorageEvent)=>{
      if(e.key===null||e.key==="winkterm-access-key"||e.key==="winkterm-backend-url")abort();
    };
    cancel.addEventListener("click",abort);
    accept.addEventListener("click",event=>{
      if(!event.isTrusted){return;}
      try {
        if(!confirmationScopeMatches(captured,scope(),!signal.aborted)){abort();return;}
        finish(input?input.value:"confirmed");
      }catch{abort();}
    });
    dialog.addEventListener("cancel",event=>{event.preventDefault();abort();});
    dialog.addEventListener("close",abort);
    dialog.addEventListener("keydown",event=>{
      if(event.key==="Escape"){event.preventDefault();abort();return;}
      if(event.key!=="Tab")return;
      const choices=input?[input,cancel,accept]:[cancel,accept];
      const here=choices.indexOf(document.activeElement as HTMLButtonElement);
      if(here<0||(event.shiftKey?here===0:here===choices.length-1)){
        event.preventDefault();(event.shiftKey?choices[choices.length-1]:choices[0]).focus();
      }
    });
    pending=true;signal.addEventListener("abort",abort,{once:true});
    window.addEventListener("pagehide",abort,{once:true});window.addEventListener("storage",storage);
    try{
      document.body.append(dialog);dialog.showModal();
      // Default Enter must never approve destructive or billable work.
      cancel.focus();
    }catch{abort();}
  });
}
/** The confirming owner is a specific committed render. An unmount or
 * changed props/state invalidates its pending action before another request
 * may run. Normal app inputs are additionally inert while the dialog is open. */
export function useAppDialog(locale:string){
  const owner=useRef<AbortController|null>(null);
  useLayoutEffect(()=>{
    const c=new AbortController();owner.current=c;
    return()=>{c.abort();if(owner.current===c)owner.current=null;};
  });
  const confirm=useCallback(async(message:string,options:Options={})=>{
    const c=owner.current;if(!c)return false;
    const answer=await ask(locale,message,options,c.signal);
    return answer!==null&&!c.signal.aborted&&owner.current===c;
  },[locale]);
  const prompt=useCallback(async(message:string,options:PromptOptions)=>{
    const c=owner.current;if(!c)return null;
    const answer=await ask(locale,message,options,c.signal);
    return !c.signal.aborted&&owner.current===c?answer:null;
  },[locale]);
  return {confirm,prompt};
}
