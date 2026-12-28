import test from "node:test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";

const read=(path)=>readFileSync(new URL("../src/"+path,import.meta.url),"utf8");
test("right Chat and Local agents expose same sign-in panel; Chat never sends before verified account",()=>{
  const chat=read("components/AIPanel/CliChatPanel.tsx");
  const local=read("components/DesktopAI/LocalAgents.tsx");
  assert.match(chat,/<CodexAccountPanel\b/);
  assert.match(local,/<CodexAccountPanel\b/);
  assert.match(chat,/if\(!row\.usable\|\|!connected\|\|!msgs/);
  assert.match(chat,/disabled=\{busy\|\|loading\|\|!connected\}/);
  assert.match(chat,/busy\|\|loading\|\|running\.current\|\|!row\.usable\|\|!connected/);
});
test("account response parser is deny-by-default and does not retain secrets",async()=>{
  const {parseAccountState}=await import("../src/lib/codexAccount.mjs");
  for(const state of ["connected","not_connected","waiting","failed","expired","cancelled","changed"])assert.equal(parseAccountState({state,token:"never returned"}),state);
  for(const value of [null,undefined,[],{},"connected",{state:"ready"},{state:true}])assert.equal(parseAccountState(value),"failed");
});
