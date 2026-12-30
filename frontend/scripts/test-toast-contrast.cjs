const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');

const css = fs.readFileSync(path.join(__dirname, '../src/app/globals.css'), 'utf8');

function ruleBody(selector) {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const match = css.match(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`));
  assert.ok(match, `missing CSS rule ${selector}`);
  return match[1];
}

function backgroundDecl(body) {
  const match = body.match(/background(?:-color)?\s*:\s*([^;]+);/g);
  assert.ok(match, 'missing background declaration');
  return match.map((decl) => decl.split(':').slice(1).join(':').trim().replace(/;$/, '')).join(' | ');
}

function minAlpha(value) {
  const alphas = [];
  for (const m of value.matchAll(/rgba?\(\s*[\d.]+\s*,\s*[\d.]+\s*,\s*[\d.]+(?:\s*,\s*([\d.]+))?\s*\)/g)) {
    alphas.push(m[1] == null ? 1 : Number(m[1]));
  }
  for (const m of value.matchAll(/\/\s*([\d.]+)\s*\)/g)) {
    alphas.push(Number(m[1]));
  }
  if (alphas.length === 0) return 1;
  return Math.min(...alphas);
}

test('base toast uses an opaque theme surface', () => {
  const bg = backgroundDecl(ruleBody('.toast'));
  assert.match(bg, /var\(--bg-secondary\)/);
});

test('severity toast backgrounds stay opaque so message text remains readable', () => {
  for (const variant of ['success', 'error', 'warning', 'info']) {
    const bg = backgroundDecl(ruleBody(`.toast.toast-${variant}`));
    assert.match(
      bg,
      /var\(--bg-secondary\)/,
      `${variant} toast must keep the opaque --bg-secondary surface under any tint`
    );
    assert.ok(
      minAlpha(bg) >= 0.85 || /var\(--bg-secondary\)/.test(bg),
      `${variant} toast background is too transparent: ${bg}`
    );
    // A standalone low-alpha rgba() would replace the opaque base entirely.
    assert.doesNotMatch(
      bg,
      /^rgba\(\s*[\d.]+\s*,\s*[\d.]+\s*,\s*[\d.]+\s*,\s*0\.[0-7]\d*\s*\)$/,
      `${variant} toast replaced the opaque surface with a see-through tint`
    );
  }
});
