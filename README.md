<div align="center">

[中文版本](README.zh-CN.md)

</div>

<div align="center">
  <img src="assets/logo.svg" alt="WinkTerm Logo" width="120"/>
  <h1>WinkTerm</h1>
  <p><strong>AI that shares your terminal session.</strong></p>
  <p>Not a chatbot that suggests commands. A collaborator that types alongside you in the same PTY.</p>
  <p><a href="https://github.com/jason22432150/winkterm">Development fork</a> · <a href="https://github.com/Cznorth/winkterm">Original upstream project by Cznorth</a></p>
</div>

<br>

<div align="center">

[![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-lightgrey.svg)](LICENSE)
[![TypeScript](https://img.shields.io/badge/language-TypeScript%20%2F%20Python-blue)](https://github.com/Cznorth/winkterm)
[![Docker](https://img.shields.io/badge/deploy-Docker-2496ED?logo=docker)](docker-compose.yml)
[![GitHub Stars](https://img.shields.io/github/stars/Cznorth/winkterm?style=social)](https://github.com/Cznorth/winkterm)
[![Star History](https://api.star-history.com/svg?repos=Cznorth/winkterm&type=Date)](https://star-history.com/#Cznorth/winkterm&Date)
[![Visitors](https://api.visitorbadge.io/api/visitors?path=https%3A%2F%2Fgithub.com%2FCznorth%2Fwinkterm&label=Visitors&countColor=%23263759)](https://github.com/Cznorth/winkterm)
[![Twitter](https://img.shields.io/twitter/url?url=https%3A%2F%2Fgithub.com%2FCznorth%2Fwinkterm)](https://twitter.com/intent/tweet?text=WinkTerm%20-%20AI%20that%20shares%20your%20terminal%20session&url=https://github.com/Cznorth/winkterm)
[![Promo Video](https://img.shields.io/badge/Promo-Video-ff0000?logo=youtube)](assets/promo.mp4)
[![Dev.to](https://img.shields.io/badge/Read%20on-Dev.to-0A0A0A?logo=dev.to)](https://dev.to/cznorth/winkterm-ai-that-shares-your-terminal-session-not-just-command-suggestions-8p9)
[![Open in GitHub Codespaces](https://github.com/codespaces/badge.svg)](https://codespaces.new/Cznorth/winkterm)

</div>

<p align="center">
  <a href="#-demo">Demo</a> •
  <a href="#-features">Features</a> •
  <a href="#-codex-oauth-login">Codex OAuth</a> •
  <a href="#-cursor-agent-login">Cursor Agent</a> •
  <a href="#-modern-interface">Modern Interface</a> •
  <a href="#-skills--mcp">Skills & MCP</a> •
  <a href="#-agent-api-highlights">Agent API</a> •
  <a href="#-quick-start">Quick Start</a> •
  <a href="#-why-winkterm">Why WinkTerm?</a> •
  <a href="#-architecture">Architecture</a> •
  <a href="#-configuration">Configuration</a> •
  <a href="#-development">Development</a> •
  <a href="#-roadmap">Roadmap</a>
</p>

---

## 🎬 Demo

![WinkTerm Demo](assets/demo.gif)

*GIF — real SSH session in the shared PTY. Ask in the sidebar; Craft can pre-fill the fix on the input line.*

[▶️ Watch Promo Video](assets/promo.mp4)

*Promo — single-column terminal with multiple SSH tabs; Craft orchestrates checks across hosts (`list_ssh_connections`, `terminal_exec`, `ssh_run`).*

```
$ ipconfig
Command 'ipconfig' not found, did you mean: ...
$ ip addr█   ← AI wrote this. Press Enter to run. Backspace to edit. Ctrl+C to cancel.
```

**This is not a ChatGPT wrapper pasted into a terminal.**
The AI writes directly into your terminal's input line. You stay in control — press Enter to execute, edit freely, or cancel. It's like SSH-ing into a server with a knowledgeable partner who can reach across the screen and type.

---

## ✨ Features

- **Shared PTY Session** — AI and user operate in the same terminal process. No copy-paste, no "run this command" without context.
- **Sidebar AI Panel** — Full conversational interface with multi-conversation history, AI-generated titles, Chat / Craft / Ask modes, model and reasoning controls, tool approvals and a real-text composer. AI interaction is initiated from this panel, not by intercepting shell lines beginning with `#`.
- **Persistent Chat History** — Conversations are saved to `~/.winkterm/chat_history.json` and restored on page load; survives WebSocket reconnects and backend restarts.
- **Streaming Resume** — Refresh or reconnect mid-response without losing in-flight tokens; active streams are tracked server-side and replayed to new WebSocket clients.
- **Streaming Queue & Suggestions** — Queue follow-up messages while the AI is responding (interrupt or drop queued items anytime), and get one-click follow-up suggestion chips after each answer.
- **External Agent API** — An authenticated HTTP interface lets external agents drive your terminal, SSH, and file transfers via an installable skill (see Agent API highlights below).
- **Agent Terminals in Your Tabs** — Agent-created sessions appear as normal terminal tabs (no separate monitor panel). `GET /api/sessions/stream` keeps the UI in sync; WebSocket disconnect no longer kills PTY sessions — refresh replays buffered output.
- **Remote Access Auth** — Web access is protected by an access key; the local desktop client needs no authentication.
- **SSH Remote Connections** — Connect to remote servers with built-in file transfer. Editing a connection without re-entering the password keeps the saved credential.
- **Settings Export & Secret-safe Saves** — Export `config.json` from Settings (`GET /api/settings/export`). Blank password or API key fields on save do not wipe stored secrets.
- **Reliable Terminals** — Debounced PTY sizing fixes truncated PowerShell prompts; agent multi-tab creation no longer leaves empty panes; WebSocket reconnect is silent (no disconnect banner that breaks PSReadLine).
- **Internationalization** — English, Simplified Chinese, Traditional Chinese (Taiwan), and French. New profiles follow the browser or desktop WebView’s preferred system language, falling back to English when no supported language is found. Choose a different language or return to System in **Settings → Appearance**.
- **Terminal Fonts** — Select installed fonts and a font size with live preview, automatic Nerd Font preference and a custom font family option.
- **Classic / Modern Interface** — Optional Libraries.dev visual effects, animated conversation history, responsive chat controls, and light/dark/system themes. Classic is the default; animations can be disabled independently.
- **Custom Skills & MCP** — Manage `SKILL.md` instructions and local/remote MCP tools, use `@` to select an enabled skill, and require approval for MCP calls.
- **Model Discovery & Testing** — Discover provider models, preserve existing selections, choose supported Codex reasoning levels, and stop candidate-model testing from the settings panel.
- **Multi-Model Support** — Bring your own LLM (OpenAI, Anthropic, Ollama, or an OpenAI-compatible endpoint such as llama.cpp), use **Codex OAuth**, or connect an installed **Cursor Agent CLI** through ACP. Provider availability, model access and usage are subject to your account.
- **Docker & Desktop** — Deploy instantly with `docker compose up` or package as a standalone desktop app (Windows/macOS).

---

## 🔐 Codex OAuth Login

WinkTerm can talk to OpenAI **Codex** through an official OAuth flow — no API key, no third-party relay, no `codex exec` subprocess.

**Why use it**

| Advantage | What it means for you |
|-----------|----------------------|
| **ChatGPT / Codex subscription** | Use Codex models available to your signed-in ChatGPT account; account-specific entitlement and usage limits apply. |
| **Zero API config** | In **Settings → AI Setup → API Format**, choose **Codex OAuth**, click login, pick a model. No `base_url` or `api_key` fields. |
| **Official OAuth, local tokens** | Browser authorization; tokens land in `~/.codex/auth.json` on the machine running WinkTerm. |
| **Native WebSocket transport** | Sidebar Chat / Craft / Ask stream over Codex Responses — full tool calls (`list_terminals`, `ssh_run`, …), multi-turn history, no fallback to shelling out to the CLI. |
| **Same human-in-the-loop UX** | Craft / chat / ask modes, streaming, queued follow-ups, and tool approval all work the same as with a BYO endpoint. |
| **Desktop-friendly** | OAuth URL can be copied when the embedded WebView cannot open a browser tab automatically. |

**Setup (30 seconds)**

1. Open **Settings → AI Setup** → set **API Format** to **Codex OAuth**.
2. Click **Login with ChatGPT** (or copy the auth URL into your browser).
3. Refresh the model catalog and explicitly select a model available to your account. WinkTerm discovers visible models through the local Codex app-server or cache when available.
4. Choose a supported reasoning effort if applicable, test the connection, and start chatting in the sidebar. Model discovery does not guarantee account authorization. Candidate tests send real requests; stopping the batch cancels the frontend request and prevents further candidates, but does not guarantee upstream cancellation.

You can switch back to OpenAI / Anthropic / a custom base URL anytime — Codex OAuth is an option, not a lock-in.

---

## 🧩 Cursor Agent Login

The Cursor provider reuses the local `agent` / `cursor-agent` CLI login on the machine running the WinkTerm backend. It streams conversations through `agent acp` (Agent Client Protocol) and exposes WinkTerm's tools through an MCP adapter, instead of launching an independent shell to operate the user's terminal.

1. Install Cursor Agent CLI on the backend machine and sign in with `agent login`, or use the login control in **Settings → AI Setup → API Format → Cursor**.
2. Check the installed CLI and login status, then refresh its model list and select a model.
3. Use the right sidebar's Chat / Craft / Ask modes. WinkTerm's PTY tools and approval flow remain the interaction boundary.

No separate Cursor API key is needed for this provider. Logging out from WinkTerm also logs out the local Cursor CLI. Cursor usage follows your Cursor account's limits. A CLI installed on a client computer is not automatically available to a remote or containerized backend. WinkTerm does not bundle the retired Cursor SDK or its private Node.js bridge; the separately installed CLI is the supported runtime.

---

## 🎨 Modern Interface

In **Settings → Appearance**, turn on **Modern interface** to switch from Classic without closing terminal sessions or conversations. Disable visual animations separately, or use the operating system's reduced-motion preference. With Classic selected, the original interface remains available.

| Effect | Where it is used |
|--------|------------------|
| [Metal FX](https://libraries.dev/metal.html) (`metal-fx` 2.0.11) | Decorative liquid-metal accents on controls |
| [Border Beam](https://libraries.dev/beam.html) (vendored 1.6.0) | Dither-style composer outline: Pulse Outside at idle, rotating beam while streaming |
| [Thinking Orbs](https://libraries.dev/orbs.html) (`thinking-orbs` 0.3.2) | Processing indicator |
| `voice-ring` 0.2.0 | Decorative AI presence ring with idle and processing states; no microphone access |
| [Distortion Waves](https://libraries.dev/waves) (`distortion-waves` 0.1.0) | Appearance settings preview only; does not capture terminal contents, chat messages or credentials |

The modern right-hand Chat panel includes a sliding history menu, animated composer, per-conversation drafts, send feedback, and processing states driven by actual chat streaming. It preserves IME input, keyboard shortcuts, queued messages, stop controls and tool approvals. Visual effects do not add audio or voice input.

---

## 🛠 Skills & MCP

Under **Settings → Agent Behavior**, manage Skills and MCP separately:

- **Skills:** create, edit, enable, disable or delete user-owned `SKILL.md` files with YAML `name` and `description` fields. Enabled skills are available to the agent; type `@` in the Chat / Craft / Ask composer to select one. Skill files are stored under `~/.winkterm/skills/`.
- **MCP:** add a local stdio server (command, arguments, environment) or a remote Streamable HTTP server (URL, optional headers or OAuth), via a form or pasted configuration. Review connection status and exposed tools, toggle the server, and enable **Ask me before each call** as needed. Settings are stored in `~/.winkterm/mcp.json`; OAuth data is managed separately.
- **Modes:** Chat for conversation, Craft for terminal-assisted work, Ask to require tool approval before execution. A suggested command written into the PTY input line is not automatically submitted. Only configure trusted MCP servers and review the tools they expose.

The historical `#` terminal chat trigger has been removed. A line starting with `#` is passed to the shell normally; use the sidebar to talk to AI.

---

## 🤖 Agent API Highlights

WinkTerm's HTTP Agent API is designed for AI agents (Claude Code, Cursor, etc.) to drive the terminal remotely — not just an afterthought.

### Endpoints

| Endpoint | Purpose |
|----------|---------|
| `POST /api/agent/terminals/{id}/exec` | **Atomic execution**: returns stdout + real `exit_code` + current `cwd`. Sentinel marker auto-strips command echo and prompt. Supports `cwd` / `env` subshell injection (doesn't pollute persistent terminal state). |
| `POST /api/agent/ssh/{conn_id}/run` | **One-shot SSH execution**: bundles create → exec → close into one call, saving 3 round-trips. |
| `POST/GET/PUT/DELETE /api/agent/ssh/connections[/{id}]` | **SSH connection management**: full CRUD on the stored connection profiles, plus `POST /api/agent/ssh/import/electerm`. Update leaves masked/omitted secrets unchanged. |
| `POST /api/agent/terminals/{id}/input` | **Named control keys**: `{"keys": ["ctrl+c"]}` instead of stuffing control chars into JSON. `data_b64` input bypasses multi-layer quote escape hell. |
| `GET /api/agent/terminals/{id}/snapshot?pattern=...` | **Server-side grep**: regex-match within the 256KB rolling buffer. Save bandwidth. |
| `GET /api/agent/terminals/{id}/stream` | **SSE live output**: killer feature for long-running commands / `tail -f`. Resume with `since` after disconnect. |
| `GET /api/agent/events/stream` | **Operation event feed**: every agent action is pushed to a ring buffer (no persistence), broadcast via SSE. |
| `GET /api/sessions` / `GET /api/sessions/stream` | **Session lifecycle**: list user-visible terminals; SSE pushes `session_created` / `session_closed` so the web UI tab bar stays in sync with agent activity. |
| `GET /api/chat/conversations` | **Chat persistence**: list saved sidebar conversations (also written to `~/.winkterm/chat_history.json`). |
| `GET /api/settings/export` | **Config backup**: download full `config.json` (localhost or valid `X-Access-Key`). |
| `GET /api/agent/handshake` | **Zero-config onboarding**: localhost or web-auth'd clients get the token automatically. The agent doesn't need to ask the user every session. |

### Key Design Choices

- **Exit codes are first-class**: no need to grep output to detect failure — `exit_code` is in the response.
- **30+ named keys**: `ctrl+c` / `up` / `tab` / `esc` / `f1` — no raw control chars in JSON.
- **base64 input**: complex awk / jq / heredoc commands go through `command_b64`, sidestepping triple-escaping.
- **Persistent cwd tracking**: the exec sentinel reports `$PWD` after every run; the monitoring panel displays the terminal's current directory.
- **TTL auto-cleanup**: terminals default to 30-minute idle TTL, so forgotten terminals don't leak.
- **wait reason field**: distinguishes `idle` / `timeout` / `no_output` so callers know what happened.

### Installable Skill

**Claude Code plugin (one-liner):**

```bash
/plugin marketplace add Cznorth/winkterm
/plugin install winkterm-remote@winkterm
```

**Any agent (raw skill from a running backend):**

```bash
curl -s http://<your-winkterm-host>:8000/api/agent/skill.md > SKILL.md
```

Drop SKILL.md into Claude Code / Cursor / any agent tool's skills directory and the AI immediately knows how to drive the API. The skill is versioned — agents check for updates each session.

### Unified Session Pool

Internal craft agents and the external HTTP API share the same terminal session pool and tool surface (`list` / `create` / `close` / `snapshot` / `input` / `exec` / `ssh_run`). Agent-created terminals are **user-visible** and open as regular tabs in the main UI. Subscribe to `/api/sessions/stream` for live tab sync, or `/api/agent/events/stream` for a color-coded operation audit log.

### Case Study

[📖 Case: AI agent locates and removes an XMR cryptojacker in 30 minutes via WinkTerm](docs/case-study-xmr-miner-cleanup.en.md)

A real incident write-up: user said only "the 107.173 server's load is high," and the AI agent completed discovery → investigation → kill chain reconstruction → hardening → abuse reporting end-to-end via the Agent API. The 9 new features in this release were reverse-engineered from the pain points hit during this exact case.

---

## 🔥 Why WinkTerm?

| Feature | WinkTerm | Warp | Tabby | Claude Code |
|---------|----------|------|-------|-------------|
| Shared PTY (AI types in your terminal) | ✅ | ❌ | ❌ | ❌ |
| Open source / Source-available | Source-available (MITNC-1.0) | ✅ | ✅ | ❌ |
| Self-hosted / BYO LLM | ✅ | ❌ | ❌ | ✅ |
| Codex OAuth (ChatGPT login) | ✅ | ❌ | ❌ | ❌ |
| Web UI | ✅ | ✅ | ✅ | ❌ (CLI only) |
| SSH + file transfer | ✅ | ❌ | ✅ | ❌ |
| Desktop app | ✅ | ✅ | ✅ | ❌ |

**WinkTerm's core philosophy**: The terminal is where operations happen. AI should live *inside* it, not beside it. When the AI writes a command into your input line and you press Enter, you're not blindly trusting — you're reviewing, understanding, and choosing. That's collaborative ops.

---

## 🚀 Quick Start

### Docker (build this fork)

Build from the current fork to include its latest features. The original upstream image, `ghcr.io/cznorth/winkterm`, may not contain these changes.

```bash
git clone https://github.com/jason22432150/winkterm.git
cd winkterm
cp .env.example .env
# Edit .env or configure your provider in Settings
docker compose up -d --build
```

The compose file mounts a `winkterm-data` volume at `/root/.winkterm`, so config, chat history, and SSH credentials survive container rebuilds. The image also bundles the installable agent skill (no 404 on `skill.md` fetch).

Then open **http://localhost:8000** (the container serves the static frontend and backend on port 8000).

> **Security:** keep the backend on a trusted network; bind published ports to loopback where appropriate and use authentication for remote access. Configuration exports and chat history may contain sensitive data; do not commit or share them.

### Desktop App

Check the [fork Releases](https://github.com/jason22432150/winkterm/releases) for available builds. The [upstream Releases](https://github.com/Cznorth/winkterm/releases) are maintained separately and may not include the changes described here. A GitHub CI pass does not mean a desktop installer has been published.

- **Windows**: `.exe` installer
- **macOS**: `.app` bundle (Intel & Apple Silicon). The desktop build starts the embedded backend before opening the WebView and avoids baking dev-only `localhost:8000` into static assets.

---

## ⚙️ Configuration

| Variable | Description | Default |
|----------|-------------|---------|
| `ANTHROPIC_API_KEY` | Anthropic API key (when using that provider) | — |
| `OPENAI_API_KEY` | OpenAI API key (alternative) | — |
| `LLM_MODEL` | Backend environment model fallback (prefer selecting a model in Settings) | `claude-sonnet-4-20250514` |
| `OPENAI_BASE_URL` | Custom API endpoint | — |
| `AGENT_RECURSION_LIMIT` | Agent recursion limit | `100` |
| `PROMETHEUS_URL` | Prometheus endpoint | `http://localhost:9090` |
| `LOKI_URL` | Loki endpoint | `http://localhost:3100` |
| `DEBUG` | Enable debug mode | `false` |

> **Model environment note:** the backend reads `LLM_MODEL`; the current Compose example passes `MODEL_NAME` instead. Select the model in Settings or explicitly pass `LLM_MODEL` to the backend container.

> **Bring your own LLM**: WinkTerm uses the OpenAI-compatible protocol. Set `OPENAI_BASE_URL` to any provider (Ollama, vLLM, Groq, OpenRouter, etc.) and WinkTerm will use it.

> **Codex OAuth (UI)**: No env vars required — enable **Codex OAuth** in Settings and complete browser login. Status: `GET /api/codex/status`; start login: `POST /api/codex/oauth/start`.

---

## 🏗 Architecture

```
User Keyboard Input
    │
    ▼
Frontend Terminal (xterm.js)
    │  WebSocket
    ▼
ws_handler.py
    │
    └── keyboard input ──► pty_manager.write() ──► shell process
```

**Key insight**: Craft can write a suggested command into the same PTY input line. You stay in control — press Enter to execute, edit freely, or cancel.

### Tech Stack

| Layer | Technology |
|-------|-----------|
| Backend | Python + FastAPI + LangGraph + LangChain |
| Frontend | Next.js 16.5.3 + React 19.3.1 + TypeScript + xterm.js |
| JS tooling | Node.js 26.15.1 / pnpm 12.31.0; separate lockfiles for frontend, CLI and scripts |
| AI provider transports | OpenAI-compatible / Anthropic, Codex Responses WebSocket, Cursor ACP |
| Agent extensions | User Skills, MCP stdio / Streamable HTTP |
| Database-less | `~/.winkterm/config.json` + `chat_history.json` on disk |
| Deployment | Docker Compose / PyInstaller desktop app |

---

## 🛠 Development

### Prerequisites

- Python 3.12+
- Node.js 26.15.1 LTS (see `.nvmrc`)
- pnpm 12.31.0
- Docker (optional)

### Backend (from the repository root)

```bash
python -m venv backend/.venv
source backend/.venv/bin/activate  # On Windows use backend\.venv\Scripts\activate
python -m pip install -r backend/requirements.txt
python -m uvicorn backend.main:app --reload --port 8000
```

### Frontend

```bash
cd frontend
cp .env.example .env.development.local # macOS / Linux; use Copy-Item on PowerShell
pnpm ci --ignore-scripts
pnpm run dev
```

Open http://localhost:3000

### Package management and CI

The repository uses three independent pnpm projects (`frontend/`, `cli/`, `scripts/`), each with its own `pnpm-lock.yaml`; there is no root monorepo workspace. Use the pinned Node and pnpm versions above (install pnpm with `npm install -g pnpm@12.31.0` if necessary). Commit changes to the relevant lockfile, but never commit `node_modules/` or `.pnpm-store/`. The published CLI's `npx winkterm` and `npm install -g winkterm` usage is unchanged.

```bash
# From the repository root
cd frontend
pnpm ci --ignore-scripts
pnpm test
pnpm run lint
pnpm run build:desktop
pnpm run typecheck
cd ..
# With the backend environment activated
python -m pip install pytest pytest-asyncio
python -m pytest backend/tests test -q
```

The [Security toolchain verification](.github/workflows/security-build.yml) workflow runs the frontend production dependency audit, frontend build/lint/tests/typecheck and backend regressions on Windows and Linux, plus the Docker frontend build. These tests do not make real model requests. The workflow can be triggered manually from GitHub Actions; a real provider conversation and native installer testing remain separate verification steps.

### Frontend verification

In **Cursor**, use the built-in browser MCP against `http://localhost:3000` (click `.xterm-screen`, read `.xterm-rows` via CDP). Elsewhere, use `puppeteer-core` with system Chrome — see [CLAUDE.md](CLAUDE.md) for the full smoke checklist and agent HTTP curl recipes.

### README media (maintainers)

Requires local frontend/backend, system Chrome, and `ffmpeg`. Uses your `~/.winkterm/config.json` (theme, language, SSH connections).

```bash
cd scripts && pnpm install
node record-readme-normal.mjs   # → assets/demo.gif
node record-promo-normal.mjs    # → assets/promo.mp4
node capture-og-image.mjs       # → assets/og-image-social.png (from demo final frame)
```

Slow down an existing GIF without re-recording: `REBUILD_GIF_ONLY=1 GIF_FRAME_SEC=1.4 node record-readme-normal.mjs`

### API Types (orval)

```bash
# With the backend running
cd frontend
pnpm run gen:api
```

---

## 🗺 Roadmap

- [ ] Vim/Neovim integration (AI writes inside buffers)
- [ ] Terminal recording & replay (as replays)
- [ ] Multi-Agent orchestration (parallel ops)
- [ ] Plugin system for custom tools
- [ ] Native tmux integration
- [ ] Kubernetes context awareness

---

## 🤝 Contributing

We welcome contributions! See [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines.

**Ideas for first PRs:**
- Improve error messages and edge-case handling
- Add more agent tools (kubectl, docker, git helpers)
- Write tests (backend is undertested)
- Improve the xterm.js theme/color scheme
- Add language support for agent prompts

---

## 🔗 Friendly Links

- [LinuxDo](https://linux.do) — a community of people who love technology

---

## 📄 License

[MIT + NO CLAUDE License (MITNC-1.0)](LICENSE) (`LicenseRef-MITNC-1.0`) © 2026 Cznorth

> Source-available license derived from MIT; not OSI Open Source. Grants MIT-style terms to everyone except Anthropic, PBC and its affiliates (see [LICENSE](LICENSE)). Third-party components and prior external contributions (including Apache-2.0 Gradle wrapper scripts and French locale PR #25 originally submitted under MIT; text preserved in [LICENSES/MIT-prior-contributions.txt](LICENSES/MIT-prior-contributions.txt)) retain their original licenses.

---

## 🌐 Translations

- [English](README.md) (current)
- [中文](README.zh-CN.md)

---

<div align="center">
  <p>Made with ❤️ by <a href="https://github.com/Cznorth">Cznorth</a> · Fork: <a href="https://github.com/jason22432150">jason22432150</a></p>
  <p>
    <a href="https://github.com/Cznorth/winkterm/issues">Report Bug</a> •
    <a href="https://github.com/Cznorth/winkterm/discussions">Discussion</a> •
    <a href="https://star-history.com/#Cznorth/winkterm&Date">Star History</a> •
    <a href="https://twitter.com/intent/tweet?text=WinkTerm%20-%20AI%20that%20shares%20your%20terminal%20session&url=https://github.com/Cznorth/winkterm">Share on Twitter</a>
  </p>
</div>
