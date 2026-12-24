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
