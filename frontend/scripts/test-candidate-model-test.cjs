const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const ts = require('typescript');
require.extensions['.ts'] = (m, file) => m._compile(ts.transpileModule(fs.readFileSync(file, 'utf8'), {compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2017}}).outputText,file);
const {
  isAbortError,
  restoreAbortedCandidateModels,
  shouldContinueCandidateBatch,
  canWriteCandidateTestResult,
  resolveCandidateTestOutcome,
  applyCandidateTestOutcome,
  runSequentialCandidateTests,
} = require('../src/lib/candidateModelTest.ts');

test('isAbortError accepts DOMException and Error named AbortError', () => {
  const abort = new Error('The operation was aborted');
  abort.name = 'AbortError';
  assert.equal(isAbortError(abort), true);
  assert.equal(isAbortError(new Error('model failed')), false);
  assert.equal(isAbortError('AbortError'), false);
});

test('restoreAbortedCandidateModels resets testing rows and keeps finished results', () => {
  const restored = restoreAbortedCandidateModels([
    { id: 'ok-model', status: 'ok', error: '' },
    { id: 'failed-model', status: 'failed', error: 'boom' },
    { id: 'testing-model', status: 'testing', error: 'stale' },
    { id: 'unknown-model', status: 'unknown' },
  ]);
  assert.deepEqual(restored, [
    { id: 'ok-model', status: 'ok', error: '' },
    { id: 'failed-model', status: 'failed', error: 'boom' },
    { id: 'testing-model', status: 'unknown', error: '' },
    { id: 'unknown-model', status: 'unknown' },
  ]);
});

test('shouldContinueCandidateBatch stops after abort and continues otherwise', () => {
  const controller = new AbortController();
  assert.equal(shouldContinueCandidateBatch(controller.signal), true);
  controller.abort();
  assert.equal(shouldContinueCandidateBatch(controller.signal), false);
  assert.equal(shouldContinueCandidateBatch(null), true);
});

test('SettingsPanel wires candidate-model stop to AbortController', () => {
  const source = fs.readFileSync(require('node:path').join(__dirname, '../src/components/SettingsPanel/index.tsx'), 'utf8');
  assert.match(source, /candidateAbortRef/);
  assert.match(source, /handleStopCandidateTests/);
  assert.match(source, /settings\.streamTestStop/);
  assert.match(source, /signal:\s*controller\.signal/);
  assert.match(source, /restoreAbortedCandidateModels/);
  assert.match(source, /shouldContinueCandidateBatch/);
  assert.match(source, /isAbortError/);
});

function readSettingsPanelSource() {
  return fs.readFileSync(require('node:path').join(__dirname, '../src/components/SettingsPanel/index.tsx'), 'utf8');
}

function extractBetween(source, startMarker, endMarker) {
  const start = source.indexOf(startMarker);
  assert.notEqual(start, -1, `missing ${startMarker}`);
  const end = source.indexOf(endMarker, start + startMarker.length);
  assert.notEqual(end, -1, `missing ${endMarker} after ${startMarker}`);
  return source.slice(start, end);
}

test('candidate testModelAvailability fetch passes the abort signal', () => {
  const source = readSettingsPanelSource();
  const availability = extractBetween(source, 'const testModelAvailability', 'const resolveTestModelId');
  assert.match(availability, /fetch\(`\$\{baseUrl\}\/api\/models\/stream-test`/);
  assert.match(availability, /signal,/);
  assert.match(source, /await testModelAvailability\([^)]+,\s*controller\.signal\)/);
});

test('candidate actions show the shared stop copy next to selected-model testing', () => {
  const source = readSettingsPanelSource();
  const actions = extractBetween(source, 'settings-candidate-actions', 'settings-candidate-list');
  assert.match(actions, /handleStopCandidateTests/);
  assert.match(actions, /settings\.streamTestStop/);
  assert.match(actions, /candidateModels\.some\(m => m\.status === "testing"\)/);
});

test('stale candidate completions cannot write after a newer run starts', () => {
  const source = readSettingsPanelSource();
  assert.match(source, /canWriteCandidateTestResult/);
  const handlers = extractBetween(source, 'const handleTestCandidate', 'const handleAddSelectedCandidates');
  assert.match(handlers, /canWriteCandidateTestResult\(candidateAbortRef\.current,\s*controller\)/);
  assert.doesNotMatch(handlers, /await handleTestCandidate\(/);
});

test('canWriteCandidateTestResult only allows the active controller to write', () => {
  const first = new AbortController();
  const second = new AbortController();
  assert.equal(canWriteCandidateTestResult(first, first), true);
  assert.equal(canWriteCandidateTestResult(null, first), false);
  assert.equal(canWriteCandidateTestResult(second, first), false);
});

test('resolveCandidateTestOutcome keeps abort separate from model failure', () => {
  const controller = new AbortController();
  assert.deepEqual(resolveCandidateTestOutcome(undefined, controller.signal, true), { status: 'ok' });
  assert.deepEqual(
    resolveCandidateTestOutcome(new Error('model failed'), controller.signal, false),
    { status: 'failed', error: 'model failed' },
  );
  controller.abort();
  const abort = new Error('The operation was aborted');
  abort.name = 'AbortError';
  assert.deepEqual(resolveCandidateTestOutcome(abort, controller.signal, false), { status: 'aborted' });
  assert.deepEqual(resolveCandidateTestOutcome(undefined, controller.signal, true), { status: 'aborted' });
});

test('applyCandidateTestOutcome restores testing rows on abort and keeps finished results', () => {
  const models = [
    { id: 'ok-model', status: 'ok', error: '' },
    { id: 'failed-model', status: 'failed', error: 'boom' },
    { id: 'testing-model', status: 'testing', error: '' },
  ];
  assert.deepEqual(applyCandidateTestOutcome(models, 'testing-model', { status: 'aborted' }), [
    { id: 'ok-model', status: 'ok', error: '' },
    { id: 'failed-model', status: 'failed', error: 'boom' },
    { id: 'testing-model', status: 'unknown', error: '' },
  ]);
  assert.deepEqual(applyCandidateTestOutcome(models, 'testing-model', { status: 'failed', error: 'nope' }), [
    { id: 'ok-model', status: 'ok', error: '' },
    { id: 'failed-model', status: 'failed', error: 'boom' },
    { id: 'testing-model', status: 'failed', error: 'nope' },
  ]);
});

test('stop aborts the in-flight candidate request and restores testing rows', async () => {
  const controller = new AbortController();
  let seenSignal;
  let models = [
    { id: 'keep-ok', status: 'ok', error: '' },
    { id: 'keep-failed', status: 'failed', error: 'boom' },
    { id: 'in-flight', status: 'unknown', error: '' },
  ];

  const run = runSequentialCandidateTests({
    modelIds: ['in-flight'],
    signal: controller.signal,
    testOne: (_id, signal) => new Promise((_resolve, reject) => {
      seenSignal = signal;
      signal.addEventListener('abort', () => {
        const abort = new Error('The operation was aborted');
        abort.name = 'AbortError';
        reject(abort);
      });
    }),
    onStart: (modelId) => {
      models = models.map((model) => (
        model.id === modelId ? { ...model, status: 'testing', error: '' } : model
      ));
    },
    onOutcome: (modelId, outcome) => {
      models = applyCandidateTestOutcome(models, modelId, outcome);
    },
  });

  await Promise.resolve();
  assert.equal(seenSignal, controller.signal);
  assert.equal(models.find((model) => model.id === 'in-flight').status, 'testing');
  controller.abort();
  await run;

  assert.equal(seenSignal.aborted, true);
  assert.deepEqual(models, [
    { id: 'keep-ok', status: 'ok', error: '' },
    { id: 'keep-failed', status: 'failed', error: 'boom' },
    { id: 'in-flight', status: 'unknown', error: '' },
  ]);
});

test('batch candidate tests stop after abort and do not continue later models', async () => {
  const controller = new AbortController();
  const tested = [];
  let models = [
    { id: 'first', status: 'unknown', error: '' },
    { id: 'second', status: 'unknown', error: '' },
  ];

  const run = runSequentialCandidateTests({
    modelIds: ['first', 'second'],
    signal: controller.signal,
    testOne: (id, signal) => new Promise((resolve, reject) => {
      tested.push(id);
      if (id === 'first') {
        signal.addEventListener('abort', () => {
          const abort = new Error('The operation was aborted');
          abort.name = 'AbortError';
          reject(abort);
        });
        return;
      }
      resolve();
    }),
    onStart: (modelId) => {
      models = models.map((model) => (
        model.id === modelId ? { ...model, status: 'testing', error: '' } : model
      ));
    },
    onOutcome: (modelId, outcome) => {
      models = applyCandidateTestOutcome(models, modelId, outcome);
    },
  });

  await Promise.resolve();
  controller.abort();
  await run;

  assert.deepEqual(tested, ['first']);
  assert.deepEqual(models, [
    { id: 'first', status: 'unknown', error: '' },
    { id: 'second', status: 'unknown', error: '' },
  ]);
});

test('non-abort candidate failure still becomes failed and later models continue', async () => {
  const tested = [];
  let models = [
    { id: 'bad', status: 'unknown', error: '' },
    { id: 'good', status: 'unknown', error: '' },
  ];

  await runSequentialCandidateTests({
    modelIds: ['bad', 'good'],
    signal: new AbortController().signal,
    testOne: async (id) => {
      tested.push(id);
      if (id === 'bad') throw new Error('model failed');
    },
    onStart: (modelId) => {
      models = models.map((model) => (
        model.id === modelId ? { ...model, status: 'testing', error: '' } : model
      ));
    },
    onOutcome: (modelId, outcome) => {
      models = applyCandidateTestOutcome(models, modelId, outcome);
    },
  });

  assert.deepEqual(tested, ['bad', 'good']);
  assert.deepEqual(models, [
    { id: 'bad', status: 'failed', error: 'model failed' },
    { id: 'good', status: 'ok', error: '' },
  ]);
});

test('stale abort completion does not restore a newer testing run', () => {
  const oldController = new AbortController();
  const newController = new AbortController();
  oldController.abort();
  const models = [
    { id: 'ok-model', status: 'ok', error: '' },
    { id: 'retest', status: 'testing', error: '' },
  ];

  const next = canWriteCandidateTestResult(newController, oldController)
    ? applyCandidateTestOutcome(models, 'retest', { status: 'aborted' })
    : models;

  assert.deepEqual(next, models);
});

test('starting a new candidate test restores leftover testing rows not claimed by the new run', () => {
  const source = readSettingsPanelSource();
  const begin = extractBetween(source, 'const beginCandidateTestController', 'const finishCandidateTestController');
  assert.match(begin, /candidateAbortRef\.current\?\.abort\(\)/);
  assert.match(begin, /restoreAbortedCandidateModels/);

  const leftover = restoreAbortedCandidateModels([
    { id: 'old-testing', status: 'testing', error: 'stale' },
    { id: 'new-run', status: 'unknown', error: '' },
    { id: 'keep-ok', status: 'ok', error: '' },
    { id: 'keep-failed', status: 'failed', error: 'boom' },
  ]);
  const claimed = leftover.map((model) => (
    model.id === 'new-run' ? { ...model, status: 'testing', error: '' } : model
  ));

  assert.deepEqual(claimed, [
    { id: 'old-testing', status: 'unknown', error: '' },
    { id: 'new-run', status: 'testing', error: '' },
    { id: 'keep-ok', status: 'ok', error: '' },
    { id: 'keep-failed', status: 'failed', error: 'boom' },
  ]);
});

test('clearing the candidate list aborts the in-flight candidate test', () => {
  const source = readSettingsPanelSource();
  const fetchModels = extractBetween(source, 'const handleFetchModels', 'const handleCodexLogin');
  assert.match(fetchModels, /setCandidateModels\(\[\]\)/);
  assert.match(fetchModels, /candidateAbortRef\.current\?\.abort\(\)/);
  assert.match(fetchModels, /candidateAbortRef\.current = null/);

  const setProvider = extractBetween(source, 'const setProviderFormat', 'const maskToken');
  assert.match(setProvider, /setCandidateModels\(\[\]\)/);
  assert.match(setProvider, /candidateAbortRef\.current\?\.abort\(\)/);
  assert.match(setProvider, /candidateAbortRef\.current = null/);
});

test('a finished candidate request cannot write after the list is cleared', () => {
  const oldController = new AbortController();
  const models = [
    { id: 'same-id', status: 'unknown', error: '' },
  ];

  const next = canWriteCandidateTestResult(null, oldController)
    ? applyCandidateTestOutcome(models, 'same-id', { status: 'ok' })
    : models;

  assert.deepEqual(next, models);
});
