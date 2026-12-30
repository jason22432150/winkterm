# Modern Chat Card Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans or superpowers:subagent-driven-development. Steps use checkbox syntax.

**Goal:** 在既有 AIPanel 實作已批准的 Modern 對話 UI，不改變 Classic 或實際 AI 對話協定。
**Architecture:** AIPanel 共用一個聊天 hook、表單與渲染樹，Modern 使用可回到對話的真實清單頁、局部 scoped CSS、純裝飾 VoiceBeam lazy error fallback。
**Tech Stack:** React 19, Next 16, pnpm 12.31.0, voice-glow@0.2.1.
**Spec:** docs/superpowers/specs/2026-12-30-modern-chat-card-design.md

## Global Constraints
No microphone, image upload, simulated transcript, external model calls, or change to terminal PTY. Classic remains default. No public push/merge/package without authorization.

## Review Focus
Chinese IME/Shift+Enter; menu navigation/focus while streaming; approval remains visible; reduced motion/toggle leaves controls usable; no fake messages or audio permission; no secret capture or outgoing telemetry; narrow sidebar.

### Task 1: Navigation, motion and card layout
- [ ] Write red frontend regression tests and actual mock WS UI smoke assertions covering real sessions, modes, send, draft, classic, accessibility and reduced motion.
- [ ] Add voice-glow@0.2.1 pinned, use pnpm with scripts disabled, inspect installed package metadata and source for network/mic behavior. Keep pnpm lock and peer resolutions.
- [ ] Modify AIPanel index.tsx and CSS plus scoped component helpers and relevant localization. Use one existing form, real history, source send status, preserve existing IME/tool actions.
- [ ] Implement exact animation timings/easings where applicable; no text capture or effect-intercepted events; lazy decoration fallback.
- [ ] Run red-green tests, full frontend suite, lint/typecheck, frozen lockfile install, desktop static build and browser mock visual smoke. Verify git diff and review independently; only report actual results.
