const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const ts = require('typescript');
require.extensions['.ts'] = (m, file) => m._compile(ts.transpileModule(fs.readFileSync(file, 'utf8'), {compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2017}}).outputText,file);
const {
  isCodexModelId,
  mergeDiscoveredCodexModels,
  canDiscoverModels,
  uiReasoningEfforts,
  resolveReasoningEffort,
} = require('../src/lib/codexModels.ts');
test('new model ids survive UI filtering without accepting hidden internal ids',()=>{
  assert.equal(isCodexModelId('gpt-6.2-astra'),true);
  for(const id of ['codex-auto-review','gpt-reserve','glm-5.1','gpt-6\nfoo']) assert.equal(isCodexModelId(id),false);
});
test('refresh preserves current and saved models, adds fresh models without duplicates',()=>{
  const existing=[{id:'gpt-5.5',name:'Old',provider:'codex'}];
  const fresh=[{id:'gpt-6.2-astra',name:'GPT-6.2 Astra',provider:'codex'},{id:'gpt-6.2-astra',name:'Duplicate',provider:'codex'}];
  assert.deepEqual(mergeDiscoveredCodexModels(existing,fresh).map(m=>m.id),['gpt-5.5','gpt-6.2-astra']);
});
test('refresh overlays discovered reasoning metadata onto saved models',()=>{
  const existing=[{id:'gpt-6.3-astra',name:'Old Astra',provider:'codex'}];
  const fresh=[{
    id:'gpt-6.3-astra',
    name:'GPT-6.3 Astra',
    provider:'codex',
    default_reasoning_level:'low',
    supported_reasoning_levels:['low','medium','high','xhigh'],
    supports_reasoning_effort_updates:true,
  }];
  const merged=mergeDiscoveredCodexModels(existing,fresh);
  assert.equal(merged[0].name,'Old Astra');
  assert.deepEqual(merged[0].supported_reasoning_levels,['low','medium','high','xhigh']);
  assert.equal(merged[0].default_reasoning_level,'low');
});
test('UI efforts list every catalog level for the current model',()=>{
  assert.deepEqual(uiReasoningEfforts(['low','medium','high','xhigh','max','ultra','persistent']),['low','medium','high','xhigh','max','ultra','persistent']);
  assert.deepEqual(uiReasoningEfforts(['low','medium','high','xhigh','max']),['low','medium','high','xhigh','max']);
  assert.deepEqual(uiReasoningEfforts(['medium','xhigh']),['medium','xhigh']);
  const luna={id:'gpt-5.6-luna',default_reasoning_level:'medium',supported_reasoning_levels:['low','medium','high','xhigh','max']};
  const astra={id:'gpt-6.3-astra',default_reasoning_level:'low',supported_reasoning_levels:['low','medium','high','xhigh','max','ultra','persistent']};
  assert.equal(resolveReasoningEffort('xhigh', luna, ''), 'xhigh');
  assert.equal(resolveReasoningEffort('ultra', luna, ''), 'medium');
  assert.equal(resolveReasoningEffort('ultra', astra, ''), 'ultra');
  assert.equal(resolveReasoningEffort('', luna, 'low'), 'low');
});
test('model metadata needs no WinkTerm login or local API key; remote still requires key',()=>{
  assert.equal(canDiscoverModels('codex','',''),true);
  assert.equal(canDiscoverModels('openai','http://127.0.0.1:8080/v1',''),true);
  assert.equal(canDiscoverModels('openai','http://localhost:8080/v1',''),true);
  assert.equal(canDiscoverModels('openai','http://localhost.evil.example/v1',''),false);
  assert.equal(canDiscoverModels('openai','https://remote.example/v1',''),false);
  assert.equal(canDiscoverModels('openai','https://remote.example/v1','key'),true);
});
test('cursor catalog can be fetched without a base URL',()=>{
  assert.equal(canDiscoverModels('cursor','',''),true);
});
