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
export function modelChoices(row,catalog,current) {
  const ids=[current,...(row?.vendor_aliases||[]),...(catalog||[]),...(row?.recent_models||[])];
  return [CLI_DEFAULT,...new Set(ids.filter(safeModel).slice(0,128))];
}
const safeModel=id=>typeof id==="string"&&id!==CLI_DEFAULT&&/^[A-Za-z0-9][A-Za-z0-9._:/-]{0,127}$/.test(id)&&!/[\s]/.test(id);
export function parseModelCatalog(body){
 const models=Array.isArray(body?.models)?[...new Set(body.models.slice(0,128).filter(safeModel))]:[];
 return {models,defaultModel:models.includes(body?.default_model)?body.default_model:null};
}
// These are fixed display categories, never arbitrary RPC errors or STDERR.
export function cliFailureText(job,zh){
 const tr=(en,tw)=>zh?tw:en;
 const stages={
  initialize:tr("Initializing the CLI","初始化 CLI"),
  account:tr("Checking the account","確認帳號"),
  thread_start:tr("Preparing an isolated conversation","準備隔離對話"),
  turn_start:tr("Starting the request","啟動要求"),
  turn_reply:tr("Receiving the reply","接收回覆"),
  process:tr("Running the CLI","執行 CLI"),
 };
 const reasons={
  rpc_error:tr("the CLI rejected a protocol request.","CLI 拒絕協定要求。"),
  model_rejected:tr("the selected model was rejected. Choose another model manually.","所選模型遭拒，請手動選擇其他模型。"),
  quota_or_rate_limit:tr("the account or model has a usage limit.","帳號或模型達到用量限制。"),
  connection_failed:tr("the provider connection failed.","供應商連線失敗。"),
  model_mismatch:tr("the CLI did not confirm the requested model.","CLI 未確認所選模型。"),
  isolation_mismatch:tr("the CLI did not confirm the required isolation.","CLI 未確認必要的隔離界線。"),
  unknown_notification:tr("the CLI sent an unsupported notification.","CLI 傳回不支援的通知。"),
  protocol_error:tr("the CLI returned an incompatible protocol response.","CLI 傳回不相容的協定內容。"),
  no_final_text:tr("no eligible final text was returned.","未傳回可接受的最終文字。"),
  provider_turn_failed:tr("the CLI reported a failed turn.","CLI 回報本次對話失敗。"),
  process_io:tr("the CLI process or its pipes failed.","CLI 程序或管線發生錯誤。"),
 };
 const stage=typeof job?.failure_stage==="string"&&Object.hasOwn(stages,job.failure_stage)?stages[job.failure_stage]:null;
 const reason=typeof job?.failure_reason==="string"&&Object.hasOwn(reasons,job.failure_reason)?reasons[job.failure_reason]:null;
 const detail=stage&&reason?stage+tr(": ","：")+reason:tr("CLI did not return a text reply. Check account, model and CLI version.","CLI 未傳回文字回覆。請確認登入、模型及 CLI 版本。");
 const preflight=["initialize","account","thread_start"].includes(job?.failure_stage);
 return detail+" "+(stage&&reason&&preflight?tr("No message was sent.","尚未傳送訊息。"):tr("Nothing was retried.","未自動重送。"));
}
