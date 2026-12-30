const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");

const css = fs.readFileSync(
  path.join(__dirname, "../src/components/AIPanel/AIPanel.css"),
  "utf8",
);

function ruleBody(selector) {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = css.match(new RegExp(`${escaped}\\s*\\{([^}]+)\\}`));
  assert.ok(match, `missing CSS rule for ${selector}`);
  return match[1];
}

test("AI toolbar stays on one line so the stop button cannot wrap", () => {
  const toolbar = ruleBody(".ai-toolbar");
  assert.match(toolbar, /flex-wrap:\s*nowrap/);
  assert.doesNotMatch(toolbar, /flex-wrap:\s*wrap/);
});

test("model selector can shrink so a wider stop button still fits", () => {
  const selector = ruleBody(".ai-mode-selector");
  assert.match(selector, /min-width:\s*0/);
  const model = ruleBody(".ai-model-selector");
  assert.match(model, /flex:\s*1\s+\d+\s+/);
  assert.match(model, /min-width:\s*36px/);
});

test("mode and effort selectors can shrink on a narrow toolbar", () => {
  const mode = ruleBody(".ai-toolbar > .ai-mode-selector:first-child");
  assert.doesNotMatch(mode, /flex-shrink:\s*0/);
  assert.match(mode, /min-width:\s*0/);
  const effort = ruleBody(".ai-effort-selector");
  assert.match(effort, /flex:\s*0\s+1\s+/);
});
