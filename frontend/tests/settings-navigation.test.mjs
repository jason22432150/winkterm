import test from "node:test";
import assert from "node:assert/strict";
import { settingsSections, findSettings, setupSection } from "../src/components/RustAISettings/navigation.ts";

test("all available settings are reachable without indexing private field values", () => {
  assert.deepEqual(findSettings("", true).map(s=>s.id), ["general","appearance","sessions","models","local","cloud","routes","keys"]);
  assert.equal(findSettings("  CoDeX  ",true)[0].id,"local");
  assert.equal(findSettings("金鑰",true).some(s=>s.id==="keys"),true);
  assert.equal(findSettings("invalid-secret-fixture",true).length,0);
  assert.equal(findSettings("codex",false).length,0);
  assert.equal(findSettings("Models",false).some(s=>s.id==="models"),true);
  assert.deepEqual(settingsSections.map(s=>s.id), [...new Set(settingsSections.map(s=>s.id))]);
});
test("new setup intents select routes or local agents independently of inventory timing",()=>{
  assert.equal(setupSection({local:0,model:0},{local:1,model:0}),"local");
  assert.equal(setupSection({local:1,model:0},{local:1,model:1}),"routes");
  assert.equal(setupSection({local:1,model:1},{local:1,model:1}),null);
});
