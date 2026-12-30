const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");

const effects = fs.readFileSync(
  path.join(__dirname, "../src/components/VisualEffects/ModernEffects.tsx"),
  "utf8",
);
const panelCss = fs.readFileSync(
  path.join(__dirname, "../src/components/AIPanel/AIPanel.css"),
  "utf8",
);
const pkg = JSON.parse(
  fs.readFileSync(path.join(__dirname, "../package.json"), "utf8"),
);

test("composer VoiceBeam uses the Dither look", () => {
  assert.match(effects, /look="dither"/);
});

test("Dither pixels stay put instead of jumping toward the pointer", () => {
  assert.match(effects, /pixelMagnet=\{0\}/);
});

test("streaming composer still gathers the glow after voice-glow dropped processing", () => {
  assert.match(effects, /motion=\{streamingVoiceMotion\}/);
  assert.doesNotMatch(effects, /\bprocessing\b/);
});

test("voice-glow is new enough to support look=dither", () => {
  assert.equal(pkg.dependencies["voice-glow"], "0.5.0");
});

test("voice overlay stays clipped to the input so the composer does not jump", () => {
  assert.match(panelCss, /\.ai-voice-beam\s*\{[^}]*overflow:\s*hidden/);
});

test("modern stop button keeps the send button height so the composer does not jump", () => {
  assert.match(
    panelCss,
    /\.ai-panel\[data-chat-style="modern"\] \.ai-stop-btn\s*\{[^}]*height:\s*32px/,
  );
});
