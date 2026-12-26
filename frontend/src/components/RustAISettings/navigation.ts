/** Search only display metadata, never account details, drafts or credentials. */
export const settingsSections = [
  {group:"app",id:"general",en:"General",zh:"一般",keywords:"language theme 語言 主題"},
  {group:"app",id:"appearance",en:"Terminal appearance",zh:"終端機外觀",keywords:"font cursor scrollback 字型 游標 捲動"},
  {group:"app",id:"sessions",en:"Sessions",zh:"工作階段",keywords:"inventory terminal sessions 終端機 連線"},
  {group:"ai",id:"models",en:"Models",zh:"模型",keywords:"profiles llama.cpp ollama endpoint 模型服務 端點"},
  {group:"ai",id:"local",en:"Local agents",zh:"本機代理",keywords:"cli codex cursor claude login 路徑 登入"},
  {group:"ai",id:"cloud",en:"Cloud agents",zh:"雲端代理",keywords:"remote cloud agents 雲端任務"},
  {group:"ai",id:"routes",en:"Model routing",zh:"模型路由",keywords:"chat ask craft reviewer permission 對話 審查 權限"},
  {group:"security",id:"keys",en:"API keys",zh:"安全與金鑰",keywords:"security vault credentials 安全 憑證"},
] as const;
export type Section = typeof settingsSections[number]["id"];
export function findSettings(query:string,desktop:boolean) {
  const words=query.toLocaleLowerCase().trim().split(/\s+/);
  return settingsSections.filter(s=>(desktop||s.id!=="local"&&s.id!=="cloud")&&
    words.every(w=>[s.en,s.zh,s.keywords].join(" ").toLocaleLowerCase().includes(w)));
}
type Intent={local:number;model:number};
export function setupSection(previous:Intent,next:Intent):Section|null {
  if(next.local && previous.local!==next.local)return "local";
  if(next.model && previous.model!==next.model)return "routes";
  return null;
}
