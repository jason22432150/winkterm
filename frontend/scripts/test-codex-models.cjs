const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const ts = require('typescript');
require.extensions['.ts'] = (m, file) => m._compile(ts.transpileModule(fs.readFileSync(file, 'utf8'), {compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2017}}).outputText,file);
const {isCodexModelId,mergeDiscoveredCodexModels,canDiscoverModels} = require('../src/lib/codexModels.ts');
test('new model ids survive UI filtering without accepting hidden internal ids',()=>{
  assert.equal(isCodexModelId('gpt-6.2-astra'),true);
  for(const id of ['codex-auto-review','gpt-reserve','glm-5.1','gpt-6\nfoo']) assert.equal(isCodexModelId(id),false);
});
test('refresh preserves current and saved models, adds fresh models without duplicates',()=>{
  const existing=[{id:'gpt-5.5',name:'Old',provider:'codex'}];
  const fresh=[{id:'gpt-6.2-astra',name:'GPT-6.2 Astra',provider:'codex'},{id:'gpt-6.2-astra',name:'Duplicate',provider:'codex'}];
  assert.deepEqual(mergeDiscoveredCodexModels(existing,fresh).map(m=>m.id),['gpt-5.5','gpt-6.2-astra']);
});
test('model metadata needs no WinkTerm login or local API key; remote still requires key',()=>{
  assert.equal(canDiscoverModels('codex','',''),true);
  assert.equal(canDiscoverModels('openai','http://127.0.0.1:8080/v1',''),true);
  assert.equal(canDiscoverModels('openai','http://localhost:8080/v1',''),true);
  assert.equal(canDiscoverModels('openai','http://localhost.evil.example/v1',''),false);
  assert.equal(canDiscoverModels('openai','https://remote.example/v1',''),false);
  assert.equal(canDiscoverModels('openai','https://remote.example/v1','key'),true);
});
