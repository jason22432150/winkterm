import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./check-lock-registry.mjs', import.meta.url));
const official = 'https://registry.npmjs.org/pkg/-/pkg-1.2.3.tgz';
const integrity = 'sha512-' + Buffer.alloc(64, 1).toString('base64');

function check(meta) {
  const dir = mkdtempSync(join(tmpdir(), 'winkterm-registry-'));
  try {
    const lock = join(dir, 'package-lock.json');
    writeFileSync(lock, JSON.stringify({ lockfileVersion: 3, packages: {
      '': { name: 'fixture' }, 'node_modules/pkg': meta,
    }}));
    return spawnSync(process.execPath, [script, lock], {
      encoding: 'utf8', env: { PATH: '' },
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test('Node-only registry guard accepts official integrity-pinned tarballs', () => {
  const outcome = check({ resolved: official, integrity });
  assert.equal(outcome.status, 0, outcome.stderr);
  assert.match(outcome.stdout, /1 integrity-pinned official npm tarballs/);
});
for (const [name, meta] of [
  ['alternate registry', { resolved: 'https://registry.npmmirror.com/pkg/-/pkg-1.2.3.tgz', integrity }],
  ['HTTP', { resolved: official.replace('https:', 'http:'), integrity }],
  ['userinfo', { resolved: official.replace('//', '//user@'), integrity }],
  ['explicit port', { resolved: official.replace('.org/', '.org:443/'), integrity }],
  ['lookalike host', { resolved: official.replace('.org/', '.org.example.com/'), integrity }],
  ['missing integrity', { resolved: official }],
]) {
  test('rejects ' + name, () => {
    const outcome = check(meta);
    assert.equal(outcome.status, 1);
    assert.match(outcome.stderr, /unpinned or non-official registry tarball: node_modules\/pkg/);
  });
}
