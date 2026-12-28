import test from "node:test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
const path=new URL("../src/components/AIPanel/index.tsx",import.meta.url);
test("source picker is reachable in the existing right-hand Chat independently of API model status",()=>{
 const view=readFileSync(path,"utf8");
 assert.match(view,/data-cli-chat-source/);assert.match(view,/CliChatPanel/);
 assert.doesNotMatch(view,/isConnected\s*&&\s*<CliChatPanel/);
});
test("context drops complete pairs, honours UTF-8 byte limit, and refuses oversized input",async()=>{
 const {buildCliMessages}=await import("../src/lib/cliChat.mjs");
 const history=Array.from({length:5},(_,i)=>[{role:"user",content:"question "+i},{role:"assistant",content:"answer "+i}]).flat();
 assert.deepEqual(buildCliMessages(history,"last"),[...history.slice(-6),{role:"user",content:"last"}]);
 assert.equal(buildCliMessages(history,"電".repeat(2731)),null);
 assert.deepEqual(buildCliMessages([{role:"user",content:"電".repeat(2600)},{role:"assistant",content:"好".repeat(200)}],"新"),[{role:"user",content:"新"}]);
 assert.equal(buildCliMessages([]," \n "),null);
});
test("default deny unknown provider/capability, filter and deduplicate model identifiers",async()=>{
 const {cliRows,modelChoices}=await import("../src/lib/cliChat.mjs");
 assert.deepEqual(cliRows([{provider:"unknown",available:true},{provider:"claude",chat_capability:"future",available:true},{provider:"codex",chat_capability:"text_only",available:true,chat_selection:"12345678-1111-4111-8111-111111111111"}]).map(p=>[p.provider,p.usable]),[["codex",true],["claude",false]]);
 assert.deepEqual(modelChoices({recent_models:["bogus model","--bad","gpt-6.2","a/b"],vendor_aliases:["a/b"]},["-flag","gpt-6.2"]),["__vendor_default__","a/b","gpt-6.2"]);
});
test("catalog metadata validates default, retains previous explicit model without selecting a new one",async()=>{
 const {parseModelCatalog,modelChoices}=await import("../src/lib/cliChat.mjs");
 assert.deepEqual(parseModelCatalog({models:["cli-default","--flag","other","cli-default","bad\n"],default_model:"cli-default"}),{models:["cli-default","other"],defaultModel:"cli-default"});
 for(const wrong of ["not-listed","secret line\n","--model","__vendor_default__"])assert.equal(parseModelCatalog({models:["only"],default_model:wrong}).defaultModel,null);
 assert.deepEqual(modelChoices({},["new"],"previous"),["__vendor_default__","previous","new"]);
 assert.deepEqual(modelChoices({},["new"],"--bad"),["__vendor_default__","new"]);
});
test("unknown failure categories cannot expose backend diagnostic or prompt",async()=>{
 const {cliFailureText}=await import("../src/lib/cliChat.mjs");
 const unsafe="PRIVATE RAW TOKEN OR STDERR";
 const text=cliFailureText({failure_stage:"thread_start",failure_reason:"isolation_mismatch"},false);
 assert.equal(text,"Preparing an isolated conversation: the CLI did not confirm the required isolation. No message was sent.");
 assert.equal(cliFailureText({failure_stage:"turn_start",failure_reason:"model_rejected"},false),"Starting the request: the selected model was rejected. Choose another model manually. Nothing was retried.");
 assert.ok(!cliFailureText({failure_stage:unsafe,failure_reason:unsafe},false).includes(unsafe));
});
