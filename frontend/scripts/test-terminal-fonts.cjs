const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const ts = require('typescript');
require.extensions['.ts'] = (m, file) => m._compile(ts.transpileModule(fs.readFileSync(file, 'utf8'), { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2017 } }).outputText, file);
const fonts = require('../src/lib/terminalFonts.ts');
test('automatic font prioritizes real Nerd fonts, then text and glyph fallbacks', () => {
  const stack = fonts.terminalFontStack('');
  assert.match(stack, /^"MesloLGS NF"/);
  assert.match(stack, /"FiraCode Nerd Font Mono"/);
  assert.match(stack, /"Symbols Nerd Font Mono"/);
  assert.match(stack, /"PingFang TC"/);
  assert.match(stack, /monospace$/);
});
test('selected family stays first, safely quoted, with Nerd fallback preserved', () => {
  assert.match(fonts.terminalFontStack('MartianMono Nerd Font Mono'), /^"MartianMono Nerd Font Mono", /);
  assert.match(fonts.terminalFontStack('Menlo'), /^"Menlo", /);
  assert.equal(fonts.normalizeFontFamily('Bad\nFont'), '');
  assert.match(fonts.terminalFontStack('A"B'), /^"A\\"B", /);
});
test('font sizes clamp safely and automatic sizing preserves compact defaults', () => {
  assert.deepEqual(fonts.normalizeFontPreferences({family:'FiraCode Nerd Font Mono',size:18}), {family:'FiraCode Nerd Font Mono',size:18});
  assert.equal(fonts.normalizeFontPreferences({size:100}).size, 28);
  assert.equal(fonts.normalizeFontPreferences({size:5}).size, 10);
  assert.equal(fonts.normalizeFontPreferences({size:'bad'}).size, 0);
  assert.equal(fonts.terminalFontSize(0,true),11);
  assert.equal(fonts.terminalFontSize(0,false),14);
  assert.equal(fonts.terminalFontSize(19,true),19);
});
test('font list keeps installed families, preserves selection, and removes duplicates', () => {
  const choices=fonts.fontChoices(['FiraCode Nerd Font Mono','Menlo','Menlo'],'Custom Font');
  assert.ok(choices.includes('FiraCode Nerd Font Mono'));assert.ok(choices.includes('Custom Font'));
  assert.equal(choices.filter(v=>v==='Menlo').length,1);
});
