import test from "node:test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
const read=file=>readFileSync(new URL("../src/components/DesktopAI/"+file,import.meta.url),"utf8");
test("path choices use dedicated native selection without skipping verification/approval",()=>{
  const local=read("LocalAgents.tsx");
  assert.match(local,/\/pick-path/);
  assert.match(local,/kind:"executable"/);
  assert.match(local,/kind:"project"/);
  assert.match(local,/\/discover/);
  assert.match(local,/\/project/);
  assert.match(local,/confirmed:true/);
});
test("new model forms discover before saving and keep manual fallback",()=>{
  const models=read("Models.tsx");
  assert.match(models,/\/models\/discover-draft/);
  assert.match(models,/Get models from endpoint/);
  assert.match(models,/Select model/);
  assert.match(models,/Custom model ID/);
});
test("local vendor model selection has an explicit default, fresh catalog, and manual fallback",()=>{
  const local=read("LocalAgents.tsx");
  assert.match(local,/__vendor_default__/);
  assert.match(local,/\/model-catalog/);
  assert.match(local,/Custom model ID/);
});
