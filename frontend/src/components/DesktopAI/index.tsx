"use client";
import {useEffect,useState,useRef} from "react";
import Models,{desktopRequest} from "./Models";
import LocalAgents from "./LocalAgents";
import CloudAgents from "./CloudAgents";
export default function DesktopAI({zh,onChanged,onAvailability,localSetup=0}:{zh:boolean;localSetup?:number;onChanged?:()=>void;onAvailability?:(available:boolean)=>void}){
 const [enabled,setEnabled]=useState(false);
 const [tab,setTab]=useState<"models"|"local"|"cloud">("models");
 useEffect(()=>{const c=new AbortController();desktopRequest("/api/desktop-ai/models","GET",undefined,c.signal).then(()=>{if(!c.signal.aborted){setEnabled(true);onAvailability?.(true);}}).catch(()=>{});return()=>c.abort();},[]);
 const target=useRef<HTMLElement>(null);
 useEffect(()=>{if(localSetup>0&&enabled){setTab("local");target.current?.scrollIntoView({block:"start"});}},[enabled,localSetup]);
 if(!enabled)return null;
 return <section ref={target} className="desktop-ai-workspace" data-desktop-ai-workspace><h2>{zh?"AI 工作區":"AI workspace"}</h2><div role="tablist" className="settings-inline-actions" aria-label={zh?"AI 工作區分類":"AI workspace tabs"}>
 {[["models",zh?"模型":"Models"],["local",zh?"本機代理":"Local agents"],["cloud",zh?"雲端代理":"Cloud agents"]].map(([id,label])=><button key={id} role="tab" aria-selected={id===tab} className="settings-btn" onClick={()=>setTab(id as typeof tab)}>{label}</button>)}
 </div><div role="tabpanel">{tab==="models"?<Models zh={zh} onChanged={onChanged}/>:tab==="local"?<LocalAgents zh={zh}/>:<CloudAgents zh={zh}/>}</div></section>;
}
