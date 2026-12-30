const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");

const source = fs.readFileSync(
  path.join(__dirname, "../src/components/AIPanel/index.tsx"),
  "utf8",
);

test("follow-up suggestion chips re-pin the message list after they shrink the viewport", () => {
  // Suggestions mount after streaming ends, so a messages-only scroll effect
  // leaves the last reply clipped under the chips.
  const effectPattern = /use(?:Layout)?Effect\(\(\) => \{([\s\S]*?)\}, \[([^\]]*)\]\)/g;
  const pinsOnSuggestions = [...source.matchAll(effectPattern)].some(
    ([, body, deps]) => /scroll(?:To|IntoView)/.test(body) && /\bsuggestions\b/.test(deps),
  );
  const observesMessagesViewport =
    /messagesListRef[\s\S]{0,500}new ResizeObserver/.test(source) ||
    /new ResizeObserver[\s\S]{0,500}messagesListRef/.test(source);

  assert.ok(
    pinsOnSuggestions || observesMessagesViewport,
    "AIPanel must scroll the messages viewport after suggestion chips change its height",
  );
});
