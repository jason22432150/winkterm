# Desktop AI workspace Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** usable desktop models, local official agents and cloud agents in one work area.
**Architecture:** Rust sidecar owns credentials, processes and provider HTTP; React settings use existing same-origin authenticated transport. Three modules and three UI tabs are independent.
**Tech Stack:** Rust/Axum/Tauri, OS secure storage, React/Next, reqwest, existing ChatRuntime.
**Spec:** docs/superpowers/specs/2026-12-24-ai-workspace-design.md

## Global Constraints
- Exact private base, no live accounts, no provider secrets in logs/JS storage, no Git publishing, no user's Mac or deployment.
- Desktop auth requires private ephemeral numeric loopback and correct launch token; no inherited API keys; no redirect or mixed transport.
- Explicit consent for paid inference, CLI operations and cloud writes; read-only default.

## Review Focus
1. Unauthorized/remote/forged Host/Origin calls rejected even on localhost.
2. Changing endpoint or model cannot reuse prior credential silently; stored secret unavailable fails closed.
3. Fake/model response oversized or malicious redirection fails; no hidden tool calls or retries.
4. CLI process/task cancellation, capability mismatch and path identity; no arbitrary executable.
5. Cloud create ambiguity (no auto retry), explicit repo/ref/cost and no PR/merge side effects.

### Task 1. Desktop gate, native secrets and model registry
- [ ] Test endpoint validation, strict origin, atomic optimistic metadata save/reload, mock secrets, HTTP model discovery.
- [ ] Fail before implementation then implement `backend-rust/src/desktop_ai.rs`, `desktop_secrets.rs`, registry; extend ChatRuntime exact revision.
- [ ] Add model UI `frontend/src/components/DesktopAI/Models.tsx`, confirm paid probe; run cargo tests and frontend type/build; commit.

### Task 2. Official local agent
- [ ] Test generated arguments, project/binary binding, unsupported version, output and cancel fake executable.
- [ ] Implement independent `desktop_agents.rs` and `LocalAgents.tsx`; document native login and enforced restrictions; commit.

### Task 3. Cloud
- [ ] Test actual mock transport, explicit approvals, repo/ref, usage/status/stop and auth redaction.
- [ ] Implement independent `desktop_cloud.rs` and `CloudAgents.tsx`, document v1 official API support, commit.

### Task 4. Integration
- [ ] Add desktop-only routes/extensions and settings workspace navigation; use legacy ChatRuntime model selection and existing tools gates, no server/RBAC regressions.
- [ ] Test full backend, frontend/build/native CI configuration. Deliver exact incremental bundle, no publishing/packaging on personal computer.
