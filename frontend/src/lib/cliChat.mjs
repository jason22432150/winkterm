// The API and terminal transcripts never enter this module.
const bytes=s=>new TextEncoder().encode(s).length;
export const CLI_DEFAULT="__vendor_default__";
export function buildCliMessages(history,input) {
  if(typeof input!=="string"||!input.trim()||input.includes("\0")||bytes(input)>8192)return null;
  const kept=[{role:"user",content:input}];let size=bytes(input);
  for(let i=history.length-1;i>0&&kept.length+2<=8;i-=2){
    const a=history[i],u=history[i-1];
    if(a.role!=="assistant"||u.role!=="user"||!a.content||!u.content)break;
    const more=bytes(a.content)+bytes(u.content);if(size+more>8192)break;
    kept.unshift({role:"user",content:u.content},{role:"assistant",content:a.content});size+=more;
  }
  return kept;
}
export function cliRows(rows) {
  if(!Array.isArray(rows))return [];
  return ["codex","cursor","claude"].flatMap(id=>{
    const p=rows.find(r=>r&&r.provider===id);
    return p?[{...p,usable:p.available===true&&p.chat_capability==="text_only"&&typeof p.chat_selection==="string"&&/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(p.chat_selection)}]:[];
  });
}
export function modelChoices(row,catalog) {
  const ids=[...(row?.vendor_aliases||[]),...(catalog||[]),...(row?.recent_models||[])];
  return [CLI_DEFAULT,...new Set(ids.filter(x=>typeof x==="string"&&/^[A-Za-z0-9][A-Za-z0-9._:/-]{0,127}$/.test(x)).slice(0,128))];
}
