const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");

const panelCss = fs.readFileSync(
  path.join(__dirname, "../src/components/AIPanel/AIPanel.css"),
  "utf8",
);

test("modern stop button keeps the send button height so the composer does not jump", () => {
  assert.match(
    panelCss,
    /\.ai-panel\[data-chat-style="modern"\] \.ai-stop-btn\s*\{[^}]*height:\s*32px/,
  );
});
