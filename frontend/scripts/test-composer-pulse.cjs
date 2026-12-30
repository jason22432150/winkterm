const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");

const effects = fs.readFileSync(
  path.join(__dirname, "../src/components/VisualEffects/ModernEffects.tsx"),
  "utf8",
);
const panel = fs.readFileSync(
  path.join(__dirname, "../src/components/AIPanel/index.tsx"),
  "utf8",
);
const panelCss = fs.readFileSync(
  path.join(__dirname, "../src/components/AIPanel/AIPanel.css"),
  "utf8",
);
const pkg = JSON.parse(
  fs.readFileSync(path.join(__dirname, "../package.json"), "utf8"),
);

test("idle composer BorderBeam stays on the Pulse family type Pulse Outside", () => {
  assert.match(
    effects,
    /export function ModernComposerBeam[\s\S]*size=\{active \? "md" : "pulse-outside"\}/,
  );
});

test("working composer BorderBeam switches to the Rotate family type Large", () => {
  assert.match(
    effects,
    /export function ModernComposerBeam[\s\S]*size=\{active \? "md" : "pulse-outside"\}/,
  );
  assert.match(effects, /"md"/);
});

test("composer BorderBeam stays visible while idle so Pulse Outside remains the default look", () => {
  assert.match(
    effects,
    /export function ModernComposerBeam[\s\S]*\n\s+active\n/,
  );
  assert.doesNotMatch(
    effects,
    /export function ModernComposerBeam[\s\S]*active=\{active\}/,
  );
});

test("composer BorderBeam uses the Dither look from the playground reference", () => {
  assert.match(
    effects,
    /export function ModernComposerBeam[\s\S]*look="dither"/,
  );
});

test("border-beam is new enough to support look=dither", () => {
  assert.equal(pkg.dependencies["border-beam"], "file:vendor/border-beam");
  const vendored = JSON.parse(
    fs.readFileSync(path.join(__dirname, "../vendor/border-beam/package.json"), "utf8"),
  );
  assert.equal(vendored.version, "1.6.0");
});

test("composer wrap still tracks streaming so family can switch while working", () => {
  assert.match(panel, /VisualComposerBeam/);
  assert.match(panel, /active=\{isStreaming && !showingHistory\}/);
});

test("streaming composer does not overlay VoiceBeam on top of the dither halo", () => {
  assert.doesNotMatch(panel, /kind="voice"/);
});

test("Pulse Outside halo is not clipped by the composer wrapper", () => {
  assert.match(
    panelCss,
    /\.ai-composer-beam\s*\{[^}]*overflow:\s*visible\s*!important/,
  );
});

test("Modern card clip leaves room for the Pulse Outside bloom", () => {
  assert.match(
    panelCss,
    /\.ai-panel\[data-chat-style="modern"\],\s*\.ai-panel\[data-chat-style="modern"\] \.ai-card-pages\s*\{[^}]*overflow-clip-margin:\s*44px/,
  );
});

test("composer wrap restores the original modern input inset on every side", () => {
  assert.match(
    panelCss,
    /\.ai-composer-beam\s*\{[^}]*margin:\s*8px 12px 12px/,
  );
  assert.doesNotMatch(
    panelCss,
    /\.ai-composer-beam\s*\{[^}]*margin:\s*8px 40px 40px/,
  );
  assert.match(
    panelCss,
    /\.ai-composer-beam\s+\.ai-input-area\s*\{[^}]*margin:\s*0/,
  );
});
