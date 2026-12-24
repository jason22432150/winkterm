// Only accepts the Rust server's redacted snapshot/heartbeat contract.
export type Session = { id: string; type: "local" | "ssh" };
const MAX_FRAME = 65536;
const MAX_ROWS = 128;
export function parseSessions(value: unknown): Session[] {
  if (!value || typeof value !== "object" || Object.keys(value).length !== 1 ||
      !("sessions" in value) || !Array.isArray(value.sessions) || value.sessions.length > MAX_ROWS)
    throw new Error("Invalid session inventory");
  const seen = new Set<string>();
  return value.sessions.map((item: unknown): Session => {
    if (!item || typeof item !== "object" || Object.keys(item).length !== 4)
      throw new Error("Invalid session");
    const row = item as Record<string, unknown>;
    if (typeof row.id !== "string" || !/^[A-Za-z0-9_-]{1,80}$/.test(row.id) ||
        row.session_id !== row.id || row.user_visible !== true ||
        (row.type !== "local" && row.type !== "ssh") || seen.has(row.id))
      throw new Error("Invalid session metadata");
    seen.add(row.id);
    return {id:row.id,type:row.type};
  }).sort((a,b)=>a.type.localeCompare(b.type)||a.id.localeCompare(b.id));
}
export class SessionEventParser {
  private buffer = "";
  private name: string | null = null;
  private data: string | null = null;
  private onSnapshot: (rows:Session[])=>void;
  private onHeartbeat: ()=>void;
  constructor(onSnapshot:(rows:Session[])=>void,onHeartbeat:()=>void){
    this.onSnapshot=onSnapshot;this.onHeartbeat=onHeartbeat;
  }
  push(chunk:string):void{
    if(this.buffer.length+chunk.length>MAX_FRAME)throw new Error("Oversized session stream frame");
    this.buffer+=chunk;
    for(let idx=this.buffer.indexOf("\n");idx>=0;idx=this.buffer.indexOf("\n")){
      const line=this.buffer.slice(0,idx).replace(/\r$/,"");
      this.buffer=this.buffer.slice(idx+1);
      if(!line){
        if(this.name===null&&this.data===null)continue;
        const name=this.name,data=this.data;
        this.name=null;this.data=null;
        if(name===null||data===null)throw new Error("Incomplete session stream event");
        const value:unknown=JSON.parse(data);
        if(name==="snapshot"){this.onSnapshot(parseSessions(value));continue;}
        if(name==="heartbeat"&&value!==null&&typeof value==="object"&&!Array.isArray(value)&&Object.keys(value).length===0){
          this.onHeartbeat();continue;
        }
        throw new Error("Invalid session event");
      }
      if(line.startsWith("event: ")&&this.name===null){
        this.name=line.slice(7);
        if(!["snapshot","heartbeat"].includes(this.name))throw new Error("Unknown session event");
      }else if(line.startsWith("data: ")&&this.data===null){
        this.data=line.slice(6);
      }else{throw new Error("Unexpected session stream field");}
    }
    if(this.buffer.length+(this.data?.length||0)>MAX_FRAME)throw new Error("Oversized session stream data");
  }
}
