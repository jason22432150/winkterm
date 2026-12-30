const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');
const { test } = require('node:test');
const React = require('react');
const { renderToStaticMarkup } = require('react-dom/server');
for (const ext of ['.tsx', '.ts']) require.extensions[ext] = (m, file) => m._compile(ts.transpileModule(fs.readFileSync(file, 'utf8'), { compilerOptions: { module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX, esModuleInterop: true } }).outputText, file);
require.extensions['.css'] = () => {};
const i18n = require('../src/lib/i18n.tsx');
const Selector = require('../src/components/LanguageSelector/index.tsx').default;
test('Taiwan locale remains selectable', () => {
  assert.equal(i18n.isLocale('zh-TW'), true);
  assert.equal(i18n.isLocale('zh'), true);
  assert.equal(i18n.isLocale('en'), true);
  assert.equal(i18n.isLocale('fr'), true);
  assert.equal(i18n.isLocale('invalid'), false);
  assert.match(renderToStaticMarkup(React.createElement(Selector, { onSelect() {} })), /繁體中文/);
});
test('Every registered UI string has a Traditional Chinese translation', () => {
  const keys = [...fs.readFileSync(path.join(__dirname, '../src/lib/i18n.tsx'), 'utf8').matchAll(/^  "([^"]+)": \{/gm)].map(m => m[1]);
  assert.ok(keys.length > 300);
  for (const key of keys) { assert.ok(i18n.translate(key, 'zh-TW'), key); assert.notEqual(i18n.translate(key, 'zh-TW'), key); }
  assert.equal(i18n.translate('layout.terminal', 'zh-TW'), '終端機');
  assert.equal(i18n.translate('settings.title', 'zh-TW'), '設定');
  assert.equal(i18n.translate('settings.title', 'zh'), '设置');
  assert.equal(i18n.translate('settings.title', 'en'), 'Settings');
  assert.equal(i18n.translate('settings.title', 'fr'), 'Paramètres');
});
test('HTML language and regional format use zh-TW', () => {
  assert.equal(i18n.localeTag('zh-TW'), 'zh-TW');
  assert.equal(i18n.localeTag('zh'), 'zh-CN');
  assert.equal(i18n.localeTag('fr'), 'fr');
});

// A fresh profile should use its preferred supported system language, not English by default.
test('system locale selects the first supported browser language and Chinese script', () => {
  assert.equal(typeof i18n.resolveLocale, 'function');
  for (const [languages, expected] of [
    [['zh-TW'], 'zh-TW'], [['zh-Hant-HK'], 'zh-TW'], [['zh-MO'], 'zh-TW'],
    [['zh-Hans-TW'], 'zh'], [['zh-CN'], 'zh'], [['zh-SG'], 'zh'],
    [['fr-CA'], 'fr'], [['en-GB', 'zh-TW'], 'en'], [['ja-JP', 'fr-FR'], 'fr'],
    [['de-DE'], 'en'], [[], 'en'],
  ]) assert.equal(i18n.resolveLocale('system', languages), expected, languages.join(','));
});
test('explicit language overrides system and invalid preferences follow system', () => {
  assert.equal(typeof i18n.resolveLocale, 'function');
  assert.equal(i18n.resolveLocale('en', ['zh-TW']), 'en');
  assert.equal(i18n.resolveLocale('zh-TW', ['en-US']), 'zh-TW');
  assert.equal(i18n.resolveLocale(null, ['fr-FR']), 'fr');
  assert.equal(i18n.resolveLocale('invalid', ['zh-Hant']), 'zh-TW');
});

// Server-owned diagnostics used to bypass the translation catalog.
test('Traditional Chinese diagnostics translate known errors without altering identifiers or paths', () => {
  for (const [input, expected] of [
    ['文件传输失败', '檔案傳輸失敗'],
    ['目标文件已存在: /home/用户/文件.txt', '目標檔案已存在: /home/用户/文件.txt'],
    ['会话 abc 已有生成进行中,请等待完成', '工作階段 abc 正在產生回覆，請等待完成'],
    ['SSH 认证失败：用户名或密码错误', 'SSH 驗證失敗：使用者名稱或密碼錯誤'],
    ['缺少 model', '缺少 model'],
    ['创建终端失败: SSH 认证失败：用户名或密码错误', '建立終端機失敗: SSH 驗證失敗：使用者名稱或密碼錯誤'],
    ['目标文件已存在: SSH 认证失败：用户名或密码错误', '目標檔案已存在: SSH 认证失败：用户名或密码错误'],
    ['未找到对应的 Codex 登录会话（可能已过期）。请先点击「生成授权链接」，在浏览器完成授权后立刻粘贴回调 URL，不要再次点击生成以免 state 失效。', '找不到對應的 Codex 登入工作階段（可能已過期）。請先點選「產生授權連結」，在瀏覽器完成授權後立即貼上回呼 URL，不要再次產生，以免 state 失效。'],
  ]) assert.equal(i18n.localizeDiagnostic(input, 'zh-TW'), expected);
  assert.equal(i18n.localizeDiagnostic('文件传输失败', 'zh'), '文件传输失败');
  assert.equal(i18n.localizeDiagnostic('外部服务返回的原始内容', 'zh-TW'), '外部服务返回的原始内容');
});
