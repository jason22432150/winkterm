const { test } = require("node:test");
const assert = require("node:assert/strict");
const React = require("react");
const { renderToStaticMarkup } = require("react-dom/server");
test("React 19 renders chat markdown tables, code and safe links", async () => {
  const {default: Markdown} = await import("react-markdown");
  const {default: gfm} = await import("remark-gfm");
  const html = renderToStaticMarkup(React.createElement(Markdown, {remarkPlugins:[gfm]},
    "| key | value |\n| --- | --- |\n| model | GPT |\n\n`echo hi`\n\n[Docs](https://example.com)\n\n[bad](javascript:alert%281%29)\n\n<script>alert(1)</script>"));
  assert.match(html, /<table>/);
  assert.match(html, /<code>echo hi<\/code>/);
  assert.match(html, /href="https:\/\/example.com"/);
  assert.doesNotMatch(html, /href="javascript:/i);
  assert.doesNotMatch(html, /<script>/i);
});
