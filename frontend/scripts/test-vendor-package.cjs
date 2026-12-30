const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

const root = path.resolve(__dirname, '../..');
const vendor = path.join(root, 'frontend/vendor/border-beam');
const relativeToRoot = file => path.relative(root, file).split(path.sep).join('/');

test('vendored border-beam exports and their lazy-loaded chunks are present in the Git index', () => {
  const manifest = JSON.parse(fs.readFileSync(path.join(vendor, 'package.json'), 'utf8'));
  const entries = new Set([manifest.main, manifest.module, manifest.types]);
  function collectExports(value) {
    if (typeof value === 'string') entries.add(value);
    else for (const item of Object.values(value)) collectExports(item);
  }
  collectExports(manifest.exports);
  const files = new Set();
  for (const entry of entries) files.add(path.resolve(vendor, entry));
  for (const file of files) {
    assert.ok(fs.existsSync(file), `Missing vendored package file: ${relativeToRoot(file)}`);
    if (!/\.(?:cjs|js)$/.test(file)) continue;
    const source = fs.readFileSync(file, 'utf8');
    for (const match of source.matchAll(/\b(?:import|require)\s*\(\s*["'](\.\/[^"']+\.(?:js|cjs))["']/g)) {
      files.add(path.resolve(path.dirname(file), match[1]));
    }
  }
  if (!fs.existsSync(path.join(root, '.git'))) return; // A source archive still exercises file/entry validation above.
  const tracked = new Set(execFileSync('git', ['ls-files', '-z', '--cached', '--', 'frontend/vendor/border-beam'], {
    cwd: root, encoding: 'utf8',
  }).split('\0'));
  const missing = [...files].map(relativeToRoot).filter(file => !tracked.has(file)).sort();
  assert.deepEqual(missing, [], 'Vendored exports and chunks must be committed, not merely present on the developer machine');
});
