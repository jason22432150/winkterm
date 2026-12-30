# Libraries.dev Appearance Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans or superpowers:subagent-driven-development. Steps use checkbox syntax.

**Goal:** Switch Classic/Modern live without changing session or chat state.
**Architecture:** Shared appearance provider with per-client persistence; scoped CSS and client-only isolated effect decorations; no PTY, API, or data-model modification.
**Tech Stack:** React 19, Next.js 16, TypeScript, official npm five MIT packages.
**Spec:** docs/superpowers/specs/2026-12-30-libraries-ui-effects-design.md

## Global Constraints
- Classic default, unchanged styles; independent light/dark/system.
- Effects off when hidden/reduced motion/disabled; no credential or terminal captures.
- Retain all existing handlers, layouts and translations; no live provider request or packaging.

## Review Focus
- Invalid/localStorage unavailable defaults safely; test mode normalization.
- Reduced motion and tab hidden disables decorations; test motion policy.
- Existing session nodes remain mounted; browser verify same terminal instance.
- Local preference survives reload and toggles in all languages; test translations and browser reload.
- Verify no duplicate buttons or captures; effects layer pointer-events none and wave uses capture=false.

### Task 1: Preference and accessible settings
- [x] Add failing node tests for normalization, persistence, motion policy and strings.
- [x] Verify RED; implement visualPreferences.ts, appearance context, settings controls, locale strings.
- [x] Verify GREEN and baseline suite.

### Task 2: Scoped appearance and five effects
- [x] Add failing source contract tests for isolated effect components and classic gating.
- [x] Pin package/lock; implement ModernEffects and scoped CSS; use decorative-only layers on existing AI controls; wave preview inert.
- [x] Verify GREEN, npm ci, npm audit production, typecheck, build, lint; browser check mock session/setting in dark/light/reduced motion, no paid AI.

## Verification ledger
- Baseline: 45/45 frontend tests. Added six tests observed failing first; final 51/51 pass.
- Exact dependency npm ci, static desktop build, typecheck passed. Lint 0 errors / 33 warnings; production npm audit 0 vulnerabilities.
- Local isolated Chrome mock API/WebSocket smoke: classic default; live switch and relevant DOM identity; animation switch; reduced motion; persistence; light theme; five component mounts and approval control; no JS exceptions. Real model calls/hardware PTY and OS WebViews are not tested.
- Independent review: fixed missing fallback and Metal overlay; browser review caught injected stylesheet text and corrected it. Distortion remains a safe color-wave preview with DOM capture disabled.
- CI and packaging are not part of local verification.
