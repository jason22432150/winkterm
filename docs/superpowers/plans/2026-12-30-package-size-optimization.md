# P01-T01-R01 — Desktop package size optimization

User approved reducing the existing 28c2280 package on a separate branch without changing runtime capabilities. The measured Mac app is 274,558,613 logical bytes; the obsolete Cursor SDK is 171,994,374 bytes plus embedded Python modules. Cursor CLI ACP is already the supported integration.

## Scope
- Keep Cursor CLI login, catalog, ACP and MCP, Codex and other model providers, SSH/SFTP, PTY, webview, cryptography and token accounting. No credentials, real inference or release publishing.
- Prefer removal of the obsolete dependency and collection hooks over changing frontend architecture, stripping required binaries or downloading at runtime.
- Compare a clean package to the measured 28c2280 artifact; label estimates separately.

## Task 1: remove obsolete Cursor SDK
1. Write failing packaging policy test: requirements cannot include cursor-sdk; spec cannot import/collect/include it and explicitly excludes it.
2. Run test red. Remove requirement and collect_all, data/binaries and hidden imports; keep backend CLI/ACP imports. Explicitly exclude stale SDK from PyInstaller.
3. Run green, full backend regression and clean dependency resolution; check installation does not contain SDK.

## Task 2: remove unused integration dependencies only with evidence
1. Verify runtime imports and direct/transitive dependency metadata in clean environment, then add failing tests for unused community/classic/embedding hooks.
2. Remove direct langchain-community and unused hiddenimports/exclude only confirmed unneeded packages. Keep core, graph, OpenAI and Anthropic adapters.
3. Re-run full tests, fresh frontend build and typecheck. Inspect real temporary bundle and archive contents, measure actual size; if possible do isolated headless smoke with no real user config or model requests. No app replacement/publish.

## Task 3: report
Independent review before commit/push. Record exact measurements, preserved functions, warnings, and unverified Windows/Linux packages and actual provider login.
