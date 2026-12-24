"use client";
import {useEffect,useState} from "react";
import Models,{desktopRequest} from "./Models";
export default function DesktopAI({zh,onChanged}:{zh:boolean;onChanged?:()=>void}){
 const [enabled,setEnabled]=useState(false);
 useEffect(()=>{const c=new AbortController();desktopRequest("/api/desktop-ai/models","GET",undefined,c.signal).then(()=>setEnabled(true)).catch(()=>{});return()=>c.abort();},[]);
 if(!enabled)return null;
 return <section data-desktop-ai-workspace><h2>{zh?"AI 工作區":"AI workspace"}</h2><Models zh={zh} onChanged={onChanged}/></section>;
}
