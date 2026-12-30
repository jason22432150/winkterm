const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");

const panel = fs.readFileSync(
  path.join(__dirname, "../src/components/AIPanel/index.tsx"),
  "utf8",
);
const panelCss = fs.readFileSync(
  path.join(__dirname, "../src/components/AIPanel/AIPanel.css"),
  "utf8",
);

function ruleBody(selector) {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = panelCss.match(new RegExp(`${escaped}\\s*\\{([^}]+)\\}`));
  assert.ok(match, `missing CSS rule for ${selector}`);
  return match[1];
}

test("stop button exposes an accessible name after dropping the visible label", () => {
  assert.match(panel, /className="ai-stop-btn"[\s\S]*aria-label=\{t\("ai\.stop"\)\}/);
  assert.match(panel, /className="ai-stop-label"/);
});

test("modern stop button is a circular icon control matching the send button size", () => {
  const stop = ruleBody('.ai-panel[data-chat-style="modern"] .ai-stop-btn');
  assert.match(stop, /width:\s*32px/);
  assert.match(stop, /height:\s*32px/);
  assert.match(stop, /border-radius:\s*50%/);
  assert.match(stop, /padding:\s*0/);
  const label = ruleBody('.ai-panel[data-chat-style="modern"] .ai-stop-label');
  assert.match(label, /display:\s*none/);
});

test("modern stop button uses a thin iridescent ring and soft outer glow", () => {
  const stop = ruleBody('.ai-panel[data-chat-style="modern"] .ai-stop-btn');
  assert.match(stop, /conic-gradient/);
  assert.match(stop, /padding-box/);
  assert.match(stop, /border-box/);
  assert.match(stop, /box-shadow:/);
});
