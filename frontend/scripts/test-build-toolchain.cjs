const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(__dirname,'../..');
const pkg = require('../package.json');
const lock = require('../package-lock.json');
test('Next.js and React are pinned to supported patched versions', () => {
  assert.equal(pkg.dependencies.next,'16.5.3');
  assert.equal(lock.packages['node_modules/next'].version,'16.5.3');
  assert.equal(pkg.dependencies.react,'19.3.1');
  assert.equal(pkg.dependencies['react-dom'],'19.3.1');
  assert.equal(lock.packages['node_modules/react'].version,'19.3.1');
  assert.equal(lock.packages['node_modules/react-dom'].version,'19.3.1');
});
test('local and Docker builds agree on patched Node', () => {
  assert.equal(fs.readFileSync(path.join(root,'.nvmrc'),'utf8').trim(),'26.15.1');
  assert.match(fs.readFileSync(path.join(root,'Dockerfile'),'utf8'),/^FROM node:26\.15\.1-alpine AS frontend-builder/m);
  assert.equal(pkg.engines.node,'>=26.15.1 <27');
});
test('desktop, Android and ordinary builds retain existing Webpack configuration', () => {
  assert.match(pkg.scripts.build,/next build --webpack/);
  assert.match(pkg.scripts.dev,/next dev --webpack/);
  assert.match(pkg.scripts['build:android'],/npm run build/);
  assert.match(pkg.scripts['android:apk'],/npm run build/);
  assert.match(fs.readFileSync(path.join(root,'frontend/scripts/build-desktop.mjs'),'utf8'),/"build", "--webpack"/);
});
