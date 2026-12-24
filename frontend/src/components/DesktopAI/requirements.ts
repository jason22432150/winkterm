/** Only local form prerequisites. Server-side validation and authorization
 * still decide what can be saved or launched. Never normalize credentials. */
type ModelSettings = {provider:string; model:string; base_url:string; has_key:boolean};
export function modelRequirements(draft:ModelSettings,old:ModelSettings|undefined,action:string,key:string) {
  const missing:string[]=[];
  if (!draft.base_url.trim()) missing.push("base");
  if (!draft.model.trim()) missing.push("model");
  const rebind=old?.has_key && (draft.provider!==old.provider || draft.model!==old.model || draft.base_url!==old.base_url);
  if (rebind && action==="retain") missing.push("rebind");
  if (action==="replace" && !key.trim()) missing.push("newKey");
  else if (draft.provider==="anthropic" && action!=="replace" && !(action==="retain" && old?.has_key && !rebind)) {
    if (!rebind || action!=="retain") missing.push("anthropicKey");
  }
  return missing;
}
export function localRequirements(provider:{available:boolean;run_supported:boolean}|undefined,project:string,model:string,prompt:string) {
  const missing:string[]=[];
  if (!provider?.available) missing.push("verified");
  if (provider && !provider.run_supported) missing.push("unsupported");
  if (!project) missing.push("project");
  if (!model.trim()) missing.push("model");
  if (!prompt.trim()) missing.push("prompt");
  return missing;
}
export function cloudRequirements(configured:boolean,repo:string,branch:string,prompt:string) {
  const missing:string[]=[];
  if (!configured) missing.push("cloudKey");
  if (!repo.trim()) missing.push("repo");
  if (!branch.trim()) missing.push("branch");
  if (!prompt.trim()) missing.push("prompt");
  return missing;
}
