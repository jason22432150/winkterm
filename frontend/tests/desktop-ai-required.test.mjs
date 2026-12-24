import test from "node:test";
import assert from "node:assert/strict";
import { modelRequirements, localRequirements, cloudRequirements } from "../src/components/DesktopAI/requirements.ts";

const draft={provider:"openai",model:"local-model",base_url:"http://127.0.0.1:8080/v1",has_key:false};
test("local compatible and Ollama profiles remain keyless; missing model and base are named",()=>{
  for(const provider of ["openai","ollama"])assert.deepEqual(modelRequirements({...draft,provider},undefined,"remove",""),[]);
  assert.deepEqual(modelRequirements({...draft,model:" ",base_url:""},undefined,"retain",""),["base","model"]);
});
test("Anthropic requires native key and replacement requires a nonblank new secret",()=>{
  const a={...draft,provider:"anthropic",base_url:"https://api.anthropic.com/v1"};
  for(const op of ["retain","remove"])assert.deepEqual(modelRequirements(a,undefined,op,""),["anthropicKey"]);
  assert.deepEqual(modelRequirements(a,undefined,"replace",""),["newKey"]);
  assert.deepEqual(modelRequirements(a,undefined,"replace","fixture-only"),[]);
  assert.deepEqual(modelRequirements(draft,undefined,"replace"," "),["newKey"]);
});
test("preserving saved key is valid unchanged, but rebinding requires explicit choice",()=>{
  const old={...draft,has_key:true};
  assert.deepEqual(modelRequirements(old,old,"retain",""),[]);
  assert.deepEqual(modelRequirements({...old,model:"other"},old,"retain",""),["rebind"]);
  assert.deepEqual(modelRequirements({...old,model:"other"},old,"remove",""),[]);
  const anthropic={...old,provider:"anthropic"};
  assert.deepEqual(modelRequirements(anthropic,anthropic,"retain",""),[]);
  assert.deepEqual(modelRequirements(anthropic,anthropic,"remove",""),["anthropicKey"]);
});
test("local task requires verified provider, selected project, exact model and prompt; path is not a launch requirement",()=>{
  assert.deepEqual(localRequirements({available:false,run_supported:true},"",""," "),["verified","project","model","prompt"]);
  assert.deepEqual(localRequirements({available:true,run_supported:false},"a","abc","Inspect files"),["unsupported"]);
  assert.deepEqual(localRequirements({available:true,run_supported:true},"a","abc","Inspect files"),[]);
});
test("cloud creation needs configured key, URL, branch, prompt but model may default",()=>{
  assert.deepEqual(cloudRequirements(false,"",""," "),["cloudKey","repo","branch","prompt"]);
  assert.deepEqual(cloudRequirements(true,"https://github.com/me/demo","main","Review"),[]);
});
