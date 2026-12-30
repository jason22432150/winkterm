const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(__dirname,'../..');
const pkg = require('../package.json');
const lockPath = path.join(__dirname,'../pnpm-lock.yaml');
test('Next.js and React are pinned to supported patched versions', () => {
  const lock = fs.readFileSync(lockPath,'utf8');
  assert.equal(pkg.dependencies.next,'16.5.3');
  assert.equal(pkg.dependencies.react,'19.3.1');
  assert.equal(pkg.dependencies['react-dom'],'19.3.1');
  assert.match(lock,/^      next:\n        specifier: 16\.5\.3\n        version: 16\.5\.3/m);
  assert.match(lock,/^      react:\n        specifier: 19\.3\.1\n        version: 19\.3\.1/m);
  assert.match(lock,/^      react-dom:\n        specifier: 19\.3\.1\n        version: 19\.3\.1/m);
});
test('local and Docker builds agree on patched Node and pnpm', () => {
  assert.equal(fs.readFileSync(path.join(root,'.nvmrc'),'utf8').trim(),'26.15.1');
  assert.match(fs.readFileSync(path.join(root,'Dockerfile'),'utf8'),/^FROM node:26\.15\.1-alpine AS frontend-builder/m);
  assert.equal(pkg.engines.node,'>=26.15.1 <27');
  assert.equal(pkg.packageManager,'pnpm@12.31.0');
  assert.equal(pkg.engines.npm,undefined);
});
test('desktop, Android and ordinary builds retain existing Webpack configuration', () => {
  assert.match(pkg.scripts.build,/next build --webpack/);
  assert.match(pkg.scripts.dev,/next dev --webpack/);
  assert.match(pkg.scripts['build:android'],/pnpm run build/);
  assert.match(pkg.scripts['android:apk'],/pnpm run build/);
  assert.match(fs.readFileSync(path.join(root,'frontend/scripts/build-desktop.mjs'),'utf8'),/"build", "--webpack"/);
});
test('all three projects use standalone lockfiles and exact pnpm version', () => {
  assert.equal(fs.existsSync(path.join(root,'pnpm-workspace.yaml')),false);
  for(const dir of ['frontend','cli','scripts']){
    const packageJson=JSON.parse(fs.readFileSync(path.join(root,dir,'package.json'),'utf8'));
    assert.equal(packageJson.packageManager,'pnpm@12.31.0');
    assert.equal(fs.existsSync(path.join(root,dir,'pnpm-lock.yaml')),true);
    assert.equal(fs.existsSync(path.join(root,dir,'package-lock.json')),false);
  }
});
