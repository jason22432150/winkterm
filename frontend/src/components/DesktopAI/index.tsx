"use client";
import {useEffect,useState,useRef} from "react";
import Models,{desktopRequest} from "./Models";
import LocalAgents from "./LocalAgents";
import CloudAgents from "./CloudAgents";
import type {Section} from "../RustAISettings/navigation";

export default function DesktopAI({zh,section,onNavigate,onChanged,onAvailability}:{zh:boolean;section:Section;onNavigate:(id:Section)=>void;onChanged?:()=>void;onAvailability:(available:boolean)=>void}){
  const [enabled,setEnabled]=useState(false);
  useEffect(()=>{
    const controller=new AbortController();
    desktopRequest("/api/desktop-ai/models","GET",undefined,controller.signal)
      .then(()=>{if(!controller.signal.aborted){setEnabled(true);onAvailability(true);}})
      .catch(()=>{if(!controller.signal.aborted)onAvailability(false);});
    return ()=>controller.abort();
  },[onAvailability]);
  const tabs=useRef<Array<HTMLButtonElement|null>>([]);
  const items=[["models",zh?"模型":"Models"],["local",zh?"本機代理":"Local agents"],["cloud",zh?"雲端代理":"Cloud agents"]] as const;
  if(!enabled||!["models","local","cloud"].includes(section))return null;
  return <section className="desktop-ai-workspace" data-desktop-ai-workspace>
    <p className="rust-section-summary">{section==="local"?(zh?"管理已安裝的官方 CLI、帳號、專案與模型。":"Manage installed CLIs, accounts, projects and models."):section==="models"?(zh?"選擇服務端點與模型，管理系統憑證。":"Configure endpoints, models and native credentials."):(zh?"管理雲端代理連線與任務。":"Manage cloud agent connections and tasks.")}</p>
    <div role="tablist" aria-label={zh?"AI 工作區分類":"AI workspace sections"}>
      {items.map(([id,label],index)=><button key={id} ref={el=>{tabs.current[index]=el;}} type="button" role="tab"
        id={"desktop-tab-"+id} aria-controls="desktop-settings-content" tabIndex={section===id?0:-1} aria-selected={section===id}
        onClick={()=>onNavigate(id)} onKeyDown={e=>{
          const to=e.key==="ArrowRight"?(index+1)%3:e.key==="ArrowLeft"?(index+2)%3:e.key==="Home"?0:e.key==="End"?2:null;
          if(to!==null){e.preventDefault();onNavigate(items[to][0]);tabs.current[to]?.focus();}
        }}>{label}</button>)}
    </div>
    <div role="tabpanel" id="desktop-settings-content" aria-labelledby={"desktop-tab-"+section}>
    {section==="models"?<Models zh={zh} onChanged={onChanged}/>:section==="local"?<LocalAgents zh={zh}/>:<CloudAgents zh={zh}/>}
    </div>
  </section>;
}
