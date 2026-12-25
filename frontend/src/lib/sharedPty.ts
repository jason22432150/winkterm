export type Action="cwd"|"system"|"utc";
const actions=new Set(["cwd","system","utc"]);
export function plan(raw:string):Action[]|null {
 if(raw.length>180)return null;try{const p=JSON.parse(raw);return p&&Object.keys(p).join()==="actions"&&Array.isArray(p.actions)&&p.actions.length>0&&p.actions.length<=3&&p.actions.every((x:unknown)=>typeof x==="string"&&actions.has(x))&&new Set(p.actions).size===p.actions.length?p.actions:null;}catch{return null;}
}
export function clip(s:string){
 if(s.length>32768)return "";
 s=s.replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\|$)/g,"").replace(/\x1b\[[0-?]*[ -/]*[@-~]/g,"").replace(/[\x00-\x09\x0b-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/g,"")
 .replace(/-----BEGIN [^-\n]{0,48}PRIVATE KEY-----[\s\S]*?(?:-----END [^-\n]{0,48}PRIVATE KEY-----|$)/gi,"[REDACTED]").replace(/[^\n]*(?:authorization\s*:|cookie\s*:|api[-_]?key\s*[:=]|password\s*[:=]|token\s*[:=]|secret\s*[:=])[^\n]*/gi,"[REDACTED]").replace(/\b(?:sk-[\w-]{12,}|gh[pousr]_[\w]{16,}|[a-f0-9]{64})\b/gi,"[REDACTED]");
 let out="",n=0;const enc=new TextEncoder();for(const c of s){n+=enc.encode(c).length;if(n>2048)break;out+=c;}return out.trim();
}
type Port={available:()=>boolean;capture:()=>()=>boolean;selection:()=>string};
type Event={key:string;kind:"change"|"user"|"frame";data?:string};
const ports=new Map<string,Port>(),listeners=new Set<(e:Event)=>void>();
export function watch(f:(e:Event)=>void){listeners.add(f);return ()=>{listeners.delete(f);};}
function fire(e:Event){for(const f of listeners)f(e);}
export function register(key:string,port:Port){ports.set(key,port);fire({key,kind:"change"});const send=(kind:Event["kind"],data?:string)=>{if(ports.get(key)===port)fire({key,kind,data});};
 return {user:()=>send("user"),change:()=>send("change"),frame:(s:string)=>send("frame",s),close:()=>{if(ports.get(key)===port){ports.delete(key);fire({key,kind:"change"});}}};
}
export function bind(key:string){const p=ports.get(key);if(!p?.available())return null;const valid=p.capture(),live=()=>ports.get(key)===p&&p.available()&&valid();return live()?{live,selection:()=>live()?clip(p.selection()):""}:null;}
export function frame(s:string,nonce:string){if(!/^[a-f0-9]{32}$/.test(nonce)||s.length>5600)return null;const [prefix,k,n,...r]=s.split(";");if(prefix!=="winkterm-shared"||n!==nonce)return null;
 if(!r.length&&(k==="ready"||k==="done"))return {kind:k,text:""};if(k!=="result"||r.length!==1||!r[0]||!/^[A-Za-z0-9+/]+={0,2}$/.test(r[0]))return null;
 try{const b=Uint8Array.from(atob(r[0]),c=>c.charCodeAt(0));if(b.length>4096)return null;return {kind:k,text:clip(new TextDecoder("utf-8",{fatal:true}).decode(b))};}catch{return null;}
}
