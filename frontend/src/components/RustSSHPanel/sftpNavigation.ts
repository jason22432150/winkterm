// Remote POSIX paths, not native OS paths. Match the Rust SFTP boundary.
export type SftpEntry = {name:string;is_dir:boolean;size?:number|null;modified?:number|null};
export type SftpSort = "name" | "size" | "modified";
export function validDirectoryPath(path:string):boolean {
  if(path===".")return true;
  if(!path || new TextEncoder().encode(path).length>512 || /[\\:\x00-\x1f\x7f]/.test(path))return false;
  const parts=path.split("/");
  return parts.length<=32 && parts.every(part=>part && part!=="." && part!==".." &&
    !part.toLowerCase().startsWith(".winkterm-upload-"));
}
export function sftpChild(parent:string,name:string):string|null {
  if(!validDirectoryPath(parent)||!name||name==="."||name===".."||name.includes("/"))return null;
  const path=parent==="."?name:parent+"/"+name;
  return validDirectoryPath(path)?path:null;
}
export function breadcrumbs(path:string):Array<{name:string;path:string}> {
  if(!validDirectoryPath(path))return [];
  const root={name:"家目錄",path:"."};
  return path==="."?[root]:[root,...path.split("/").map((name,i,parts)=>({name,path:parts.slice(0,i+1).join("/")}))];
}
export function parentPath(path:string):string|null {
  const crumbs=breadcrumbs(path);
  return crumbs.length>1?crumbs[crumbs.length-2].path:null;
}
function numeric(value:number|null|undefined):number|null {
  return typeof value==="number" && Number.isSafeInteger(value) && value>=0?value:null;
}
export function visibleEntries(entries:readonly SftpEntry[],query:string,sort:SftpSort,descending:boolean):SftpEntry[] {
  const needle=query.toLowerCase();
  return entries.filter(e=>e.name.toLowerCase().includes(needle)).sort((a,b)=>{
    if(a.is_dir!==b.is_dir)return a.is_dir?-1:1;
    if(sort!=="name"){
      const x=numeric(a[sort]),y=numeric(b[sort]);
      if(x===null&&y!==null)return 1;
      if(x!==null&&y===null)return -1;
      if(x!==null&&y!==null&&x!==y)return (x<y?-1:1)*(descending?-1:1);
    }
    const order=a.name.localeCompare(b.name)|| (a.name<b.name?-1:a.name>b.name?1:0);
    return order*(descending?-1:1);
  });
}
export function formatSftpSize(size:number|null|undefined):string {
  const value=numeric(size);
  if(value===null)return "—";
  if(value<1024)return value+" B";
  const units=["KiB","MiB","GiB","TiB","PiB"];
  let n=value/1024,i=0;
  while(n>=1024&&i<units.length-1){n/=1024;i++;}
  return n.toFixed(1)+" "+units[i];
}
export function formatSftpModified(seconds:number|null|undefined):string {
  const value=numeric(seconds);
  if(value===null)return "—";
  const date=new Date(value*1000);
  return Number.isFinite(date.getTime())?date.toLocaleString():"—";
}

export const SINGLE_TRANSFER_BYTES = 1024 * 1024;
export const MAX_TRANSFER_BYTES = 32 * SINGLE_TRANSFER_BYTES;
export function uploadMode(size:number, path:string, resumable=false):"single"|"chunked"|null {
  if(!Number.isSafeInteger(size)||size<=0||size>MAX_TRANSFER_BYTES||path==="."||!validDirectoryPath(path))return null;
  return resumable||size>SINGLE_TRANSFER_BYTES?"chunked":"single";
}
export function downloadMode(size:number|null|undefined):"single"|"chunked"|null {
  if(size==null)return "single"; // Unknown metadata: bounded request only; no fallback.
  if(!Number.isSafeInteger(size)||size<0||size>MAX_TRANSFER_BYTES)return null;
  return size>SINGLE_TRANSFER_BYTES?"chunked":"single";
}
