// Ensure npm tarball hosts match the restricted official-registry CI egress.
// Built-in Node APIs only; the pinned Chromium runner does not include Python.
import { readFileSync } from 'node:fs';

const names = process.argv.slice(2);
for (const name of (names.length ? names : [
  'frontend/package-lock.json', 'scripts/package-lock.json', 'cli/package-lock.json',
])) {
  const lock = JSON.parse(readFileSync(name, 'utf8'));
  let count = 0;
  for (const [pkg, meta] of Object.entries(lock.packages)) {
    if (!meta.resolved) continue;
    // Match the literal authority too: URL normalizes explicit :443 and host
    // case, so relying on URL.origin alone would relax the original policy.
    let url;
    try { url = new URL(meta.resolved); } catch {}
    if (typeof meta.resolved !== 'string' ||
        !meta.resolved.startsWith('https://registry.npmjs.org/') ||
        url?.origin !== 'https://registry.npmjs.org' ||
        url.username || url.password ||
        typeof meta.integrity !== 'string' || !meta.integrity.trim()) {
      console.error(`${name}: unpinned or non-official registry tarball: ${pkg}`);
      process.exit(1);
    }
    count++;
  }
  console.log(`${name}: ${count} integrity-pinned official npm tarballs`);
}
