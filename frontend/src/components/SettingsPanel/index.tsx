"use client";

import { useState, useEffect, useRef, useCallback } from "react";
import axios from "@/lib/axios";
import { useI18n, localizeDiagnostic, isLocalePreference } from "@/lib/i18n";
import { useToast } from "@/lib/toast";
import { useTheme } from "@/lib/theme";
import { useVisualMode } from "@/lib/visualMode";
import { VisualWavePreview } from "@/components/VisualEffects";
import { getApiBaseUrl } from "@/lib/config";
import { getAccessKey } from "@/lib/auth";
import "./SettingsPanel.css";
import TerminalFontSettings from "./TerminalFontSettings";
import {
  isCodexModelId,
  mergeDiscoveredCodexModels,
  canDiscoverModels,
  uiReasoningEfforts,
  resolveReasoningEffort,
  REASONING_EFFORT_LABEL_KEYS,
  type CatalogModel,
} from "@/lib/codexModels";
import {
  isAbortError,
  restoreAbortedCandidateModels,
  shouldContinueCandidateBatch,
  canWriteCandidateTestResult,
  resolveCandidateTestOutcome,
  applyCandidateTestOutcome,
  runSequentialCandidateTests,
  type CandidateTestOutcome,
} from "@/lib/candidateModelTest";

interface ModelInfo extends CatalogModel {}

type CandidateStatus = "unknown" | "testing" | "ok" | "failed";

interface CandidateModel extends ModelInfo {
  selected: boolean;
  status: CandidateStatus;
  error?: string;
}

interface Settings {
  api_format: "openai" | "anthropic" | "codex" | "cursor";
  base_url: string;
  api_key: string;
  cursor_api_key: string;
  models: ModelInfo[];
  selected_model: string;
  agent_api_token: string;
  web_access_key: string;
  theme: string;
  codex_client_version: string;
  reasoning_effort: string;
  effective_reasoning_effort: string;
}

interface CodexClientVersionInfo {
  effective: string;
  source: string;
  default: string;
  config: string;
  codex_cli: string;
}

interface UpdateInfo {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string;
  release_notes: string;
  asset_name: string;
  asset_size: number;
  platform_supported: boolean;
  error?: string;
}

interface UpdateJob {
  job_id: string;
  status: string;
  done: boolean;
  downloaded: number;
  total: number;
  speed: number;
  progress: number;
  error?: string;
}

interface CursorStatus {
  installed: boolean;
  cli_path: string;
  cli_version: string;
  logged_in: boolean;
  message: string;
  login?: { active: boolean; auth_url: string; state: string; message: string };
}

interface CodexStatus {
  installed: boolean;
  logged_in: boolean;
  cli_logged_in?: boolean;
  message: string;
  credential_valid?: boolean | null;
  validation_error?: string;
  last_validated?: string;
  client_version?: CodexClientVersionInfo;
  oauth?: {
    active: boolean;
    state: string;
    message: string;
    auth_url?: string;
  };
}

const summarizeReleaseNotes = (notes: string) => (
  notes
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#"))
    .slice(0, 6)
);

const isDesktopRuntime = () => (
  typeof window !== "undefined" && !!window.pywebview?.api
);

const formatBytes = (bytes: number) => {
  if (!bytes) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 10 || unit === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`;
};

const SettingsIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    <circle cx="12" cy="12" r="3" />
    <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z" />
  </svg>
);

const ApiIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    <path d="M4 4h16c1.1 0 2 .9 2 2v12c0 1.1-.9 2-2 2H4c-1.1 0-2-.9-2-2V6c0-1.1.9-2 2-2z" />
    <polyline points="22,6 12,13 2,6" />
  </svg>
);

const ModelIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    <rect x="4" y="4" width="16" height="16" rx="2" ry="2" />
    <rect x="9" y="9" width="6" height="6" />
    <line x1="9" y1="1" x2="9" y2="4" />
    <line x1="15" y1="1" x2="15" y2="4" />
    <line x1="9" y1="20" x2="9" y2="23" />
    <line x1="15" y1="20" x2="15" y2="23" />
    <line x1="20" y1="9" x2="23" y2="9" />
    <line x1="20" y1="14" x2="23" y2="14" />
    <line x1="1" y1="9" x2="4" y2="9" />
    <line x1="1" y1="14" x2="4" y2="14" />
  </svg>
);

const RefreshIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    <polyline points="23 4 23 10 17 10" />
    <path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10" />
  </svg>
);

const TrashIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    <polyline points="3 6 5 6 21 6" />
    <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" />
  </svg>
);

const PlusIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    <line x1="12" y1="5" x2="12" y2="19" />
    <line x1="5" y1="12" x2="19" y2="12" />
  </svg>
);

const ErrorIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    <circle cx="12" cy="12" r="10" />
    <line x1="12" y1="8" x2="12" y2="12" />
    <line x1="12" y1="16" x2="12.01" y2="16" />
  </svg>
);

const CheckIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    <polyline points="20 6 9 17 4 12" />
  </svg>
);

const GITHUB_REPO_URL = "https://github.com/Cznorth/winkterm";

function sanitizeSettingsFromApi(data: Record<string, unknown>): Settings {
  const apiFormat = (data.api_format as Settings["api_format"]) || "openai";
  let models = (data.models as ModelInfo[]) || [];
  let selectedModel = (data.selected_model as string) || "";
  if (apiFormat === "codex") {
    models = models.filter((m) => isCodexModelId(m.id));
    if (!isCodexModelId(selectedModel)) {
      selectedModel = "";
    }
  }
  return {
    api_format: apiFormat,
    base_url: (data.base_url as string) || "",
    api_key: (data.api_key as string) || "",
    cursor_api_key: (data.cursor_api_key as string) || "",
    models,
    selected_model: selectedModel,
    agent_api_token: (data.agent_api_token as string) || "",
    web_access_key: (data.web_access_key as string) || "",
    theme: (data.theme as string) || "system",
    codex_client_version: (data.codex_client_version as string) || "",
    reasoning_effort: (data.reasoning_effort as string) || "",
    effective_reasoning_effort: (data.effective_reasoning_effort as string) || "",
  };
}

type SettingsSectionId =
  | "ai-setup"
  | "models"
  | "agent-behavior"
  | "security"
  | "appearance"
  | "about";

type DocEditorId = "agents" | "memory" | null;

type SkillSummary = {
  name: string;
  description: string;
  enabled: boolean;
  valid: boolean;
  error: string;
};

/** A null name means a new skill. A string sentinel such as "new" could collide with a real skill name. */
type SkillEditorTarget = { name: string | null };

/** Mirrors SKILL_NAME_RE in backend/agent/skills.py; the API rejects every other name. */
const SKILL_NAME_RE = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

/** Mirrors _FRONTMATTER_RE in backend/agent/skills.py. */
const SKILL_FRONTMATTER_RE = /^---\s*\n([\s\S]*?)\n---\s*(?:\n|$)/;

/**
 * Reads the top-level frontmatter `name`, or "" if there is none.
 * Handles plain and quoted scalars only; the backend parses the YAML and rejects any mismatch.
 */
const getSkillFrontmatterName = (content: string): string => {
  const frontmatter = SKILL_FRONTMATTER_RE.exec(content)?.[1] ?? "";
  const match = /^name:[ \t]+(?:"([^"]*)"|'([^']*)'|(.*?))[ \t]*(?:[ \t]#.*)?$/m.exec(frontmatter);
  return (match?.[1] ?? match?.[2] ?? match?.[3] ?? "").trim();
};

const DEFAULT_SKILL = `---
name: new-skill
description: Describe when the agent should use this skill.
---

Write the procedure here.
`;

type McpTransport = "stdio" | "http";

type McpStatus = "connected" | "needs_login" | "error" | "disabled" | "connecting";

type McpServerSummary = {
  name: string;
  transport: McpTransport;
  enabled: boolean;
  require_approval: boolean;
  status: McpStatus;
  error: string;
  tool_count: number;
  oauth_logged_in: boolean;
};

/** Editable fields of one server, as sent to and returned by the API. */
type McpServerConfig = {
  name: string;
  transport: McpTransport;
  enabled: boolean;
  require_approval: boolean;
  command: string;
  args: string[];
  env: Record<string, string>;
  url: string;
  headers: Record<string, string>;
};

/** One env variable or header. `masked` is the masked value of an entry the backend already stores. */
type McpEntry = { key: string; value: string; masked?: string };

type McpForm = Omit<McpServerConfig, "env" | "headers"> & { env: McpEntry[]; headers: McpEntry[] };

/** A null name means a new server. */
type McpEditorTarget = { name: string | null };

const EMPTY_MCP_FORM: McpForm = {
  name: "",
  transport: "stdio",
  enabled: true,
  require_approval: false,
  command: "",
  args: [],
  env: [],
  url: "",
  headers: [],
};

/**
 * Saving waits for the connection attempt (20 s) plus closing the old connection and OAuth checks,
 * and starting a login may take 60 s, so the default 30 s axios timeout is too short.
 */
const MCP_REQUEST_OPTIONS = { timeout: 120_000 };

/**
 * POST /api/cursor/login may wait STATUS_TIMEOUT (15s) plus LOGIN_URL_WAIT (20s).
 * The default 30s axios timeout is too short; keep the same 120s budget as MCP.
 */
const CURSOR_LOGIN_REQUEST_OPTIONS = { timeout: 120_000 };

const MCP_POLL_INTERVAL_MS = 2000;

const MCP_STATUS_LABEL_KEYS = {
  connected: "settings.mcpStatusConnected",
  needs_login: "settings.mcpStatusNeedsLogin",
  error: "settings.mcpStatusError",
  disabled: "settings.mcpStatusDisabled",
  connecting: "settings.mcpStatusConnecting",
} as const;

/** Builds the form state; `stored` marks entries whose values are masked and kept by the backend. */
const toMcpForm = (config: McpServerConfig, stored: boolean): McpForm => {
  const toEntries = (values: Record<string, string>): McpEntry[] =>
    Object.entries(values).map(([key, value]) => (stored ? { key, value, masked: value } : { key, value }));
  return {
    name: config.name,
    transport: config.transport,
    enabled: config.enabled,
    require_approval: config.require_approval,
    command: config.command,
    args: config.args,
    env: toEntries(config.env),
    url: config.url,
    headers: toEntries(config.headers),
  };
};

/** Drops untouched blank rows; returns null if a name is missing or used twice. */
const fromMcpEntries = (entries: McpEntry[]): Record<string, string> | null => {
  const used = entries.filter((entry) => entry.key || entry.value);
  const keys = new Set(used.map((entry) => entry.key));
  if (keys.has("") || keys.size !== used.length) return null;
  return Object.fromEntries(used.map((entry) => [entry.key, entry.value]));
};

/** Ignores blank lines at the end of the textarea; other blank arguments are kept. */
const trimMcpArgs = (args: string[]): string[] => {
  let end = args.length;
  while (end > 0 && !args[end - 1].trim()) end -= 1;
  return args.slice(0, end);
};

/** Returns the backend's error text, or "" if there is none that can be shown. */
const getApiErrorDetail = (e: unknown): string => {
  // FastAPI validation errors carry an array in `detail`, which cannot be shown as text.
  const detail = (e as { response?: { data?: { detail?: unknown } } })?.response?.data?.detail;
  return typeof detail === "string" ? detail : "";
};

type AiSetupStatus = "not-configured" | "needs-auth" | "testing" | "ready" | "error";

const SECTION_IDS: SettingsSectionId[] = [
  "ai-setup",
  "models",
  "agent-behavior",
  "security",
  "appearance",
  "about",
];

export default function SettingsPanel() {
  const { t, locale, preference, setLocale } = useI18n();
  const toast = useToast();
  const { themeMode, setThemeMode } = useTheme();
  const visual = useVisualMode();
  const [settings, setSettings] = useState<Settings>({
    api_format: "openai",
    base_url: "",
    api_key: "",
    cursor_api_key: "",
    models: [],
    selected_model: "",
    agent_api_token: "",
    web_access_key: "",
    theme: "system",
    codex_client_version: "",
    reasoning_effort: "",
    effective_reasoning_effort: "",
  });
  const [newModelId, setNewModelId] = useState("");
  const [newModelName, setNewModelName] = useState("");
  const [loading, setLoading] = useState(false);
  const [fetching, setFetching] = useState(false);
  const [candidateModels, setCandidateModels] = useState<CandidateModel[]>([]);
  const [fetchError, setFetchError] = useState("");
  const [catalogSource, setCatalogSource] = useState<{ source: string; fetchedAt?: string } | null>(null);
  const fetchRequestRef = useRef(0);
  const [streamTesting, setStreamTesting] = useState(false);
  const [streamOutput, setStreamOutput] = useState("");
  const [streamError, setStreamError] = useState("");
  const [streamSuccess, setStreamSuccess] = useState(false);
  const streamAbortRef = useRef<AbortController | null>(null);
  const candidateAbortRef = useRef<AbortController | null>(null);
  const streamTestFingerprintRef = useRef<string>("");
  const [tokenEditing, setTokenEditing] = useState(false);
  const [agentsMd, setAgentsMd] = useState("");
  const [memoryMd, setMemoryMd] = useState("");
  const [savingAgentsMd, setSavingAgentsMd] = useState(false);
  const [savingMemoryMd, setSavingMemoryMd] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updateJob, setUpdateJob] = useState<UpdateJob | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [isDesktop, setIsDesktop] = useState(false);
  const [codexStatus, setCodexStatus] = useState<CodexStatus | null>(null);
  const [cursorStatus, setCursorStatus] = useState<CursorStatus | null>(null);
  const [cursorChecking, setCursorChecking] = useState(false);
  const [cursorLoggingIn, setCursorLoggingIn] = useState(false);
  const [cursorLoggingOut, setCursorLoggingOut] = useState(false);
  const [cursorAuthUrl, setCursorAuthUrl] = useState("");
  const [cursorLoginError, setCursorLoginError] = useState("");
  const [codexChecking, setCodexChecking] = useState(false);
  const [codexLoggingIn, setCodexLoggingIn] = useState(false);
  const [codexLoggingOut, setCodexLoggingOut] = useState(false);
  const [codexAuthUrl, setCodexAuthUrl] = useState("");
  const [codexCallbackUrl, setCodexCallbackUrl] = useState("");
  const [codexCallbackError, setCodexCallbackError] = useState("");
  const [codexCallbackSubmitting, setCodexCallbackSubmitting] = useState(false);
  const [codexOAuthError, setCodexOAuthError] = useState("");
  const [activeSection, setActiveSection] = useState<SettingsSectionId>("ai-setup");
  const [editingDoc, setEditingDoc] = useState<DocEditorId>(null);
  const [modelsAdvancedOpen, setModelsAdvancedOpen] = useState(false);
  const [skills, setSkills] = useState<SkillSummary[]>([]);
  const [editingSkill, setEditingSkill] = useState<SkillEditorTarget | null>(null);
  const [skillsStatus, setSkillsStatus] = useState<"loading" | "ready" | "error">("loading");
  const [retryingSkills, setRetryingSkills] = useState(false);
  const [skillContent, setSkillContent] = useState(DEFAULT_SKILL);
  const [savingSkill, setSavingSkill] = useState(false);
  const [mcpServers, setMcpServers] = useState<McpServerSummary[]>([]);
  const [mcpStatus, setMcpStatus] = useState<"loading" | "ready" | "error">("loading");
  const [mcpLoadError, setMcpLoadError] = useState("");
  const [mcpBusy, setMcpBusy] = useState<string[]>([]);
  const [editingMcp, setEditingMcp] = useState<McpEditorTarget | null>(null);
  const [mcpForm, setMcpForm] = useState<McpForm>(EMPTY_MCP_FORM);
  const [mcpFormError, setMcpFormError] = useState("");
  const [mcpPasteText, setMcpPasteText] = useState("");
  const [mcpInputMode, setMcpInputMode] = useState<"form" | "paste">("form");
  const [mcpPending, setMcpPending] = useState<"parsing" | "saving" | null>(null);
  const [mcpLoginName, setMcpLoginName] = useState<string | null>(null);
  const [mcpAuthUrl, setMcpAuthUrl] = useState("");
  const [mcpCallbackUrl, setMcpCallbackUrl] = useState("");
  const [mcpCallbackError, setMcpCallbackError] = useState("");
  const [mcpCallbackSubmitting, setMcpCallbackSubmitting] = useState(false);
  // Numbers the list requests so that a slow, older response cannot replace newer data.
  const mcpRequestsRef = useRef({ sent: 0, applied: 0 });
  /** Changes whenever an editor opens, so a slow skill or MCP load cannot open a second one. */
  const editorLoadRef = useRef(0);

  const copyToClipboard = (text: string) => {
    if (navigator.clipboard?.writeText) {
      return navigator.clipboard.writeText(text);
    }
    const el = document.createElement("textarea");
    el.value = text;
    el.style.position = "fixed";
    el.style.opacity = "0";
    document.body.appendChild(el);
    el.select();
    document.execCommand("copy");
    document.body.removeChild(el);
    return Promise.resolve();
  };

  const handleCopyToken = async () => {
    if (!settings.agent_api_token) return;
    let tokenToCopy = settings.agent_api_token;
    try {
      const baseUrl = getApiBaseUrl() || (typeof window !== "undefined" ? window.location.origin : "");
      const headers: Record<string, string> = {};
      const accessKey = getAccessKey();
      if (accessKey) headers["X-Access-Key"] = accessKey;
      const r = await fetch(`${baseUrl}/api/settings/token/reveal`, { headers });
      if (r.ok) {
        const d = await r.json();
        tokenToCopy = d.token;
      }
    } catch { /* fallback to masked value */ }
    await copyToClipboard(tokenToCopy);
    toast.success(t("toast.copied"));
  };

  const installGuideUrl = `${getApiBaseUrl() || (typeof window !== "undefined" ? window.location.origin : "")}/api/agent/install.md`;
  const installPrompt = `${t("settings.agentAccessPrompt")}${installGuideUrl}`;

  const handleGenerateToken = () => {
    if (settings.agent_api_token && !window.confirm(t("settings.regenerateTokenConfirm"))) {
      return;
    }
    const bytes = crypto.getRandomValues(new Uint8Array(24));
    const token = Array.from(bytes).map((b) => b.toString(16).padStart(2, "0")).join("");
    setSettings((prev) => ({ ...prev, agent_api_token: token }));
  };

  const handleGenerateWebKey = () => {
    const bytes = crypto.getRandomValues(new Uint8Array(12));
    const key = Array.from(bytes).map((b) => b.toString(16).padStart(2, "0")).join("");
    setSettings((prev) => ({ ...prev, web_access_key: key }));
  };

  const handleCopyInstallPrompt = async () => {
    try {
      await navigator.clipboard.writeText(installPrompt);
      toast.success(t("toast.copied"));
    } catch {
      /* Ignore when clipboard is unavailable */
    }
  };

  useEffect(() => {
    axios.get("/api/settings").then((res) => {
      const data = res.data;
      setSettings(sanitizeSettingsFromApi(data));
      if (data.theme) {
        setThemeMode(data.theme as "system" | "dark" | "light");
      }
    });
  }, []);

  /** Apply a Cursor status payload and restore an in-flight login URL after refresh. */
  const applyCursorStatus = (next: CursorStatus) => {
    setCursorStatus(next);
    if (next.logged_in) {
      setCursorAuthUrl("");
      setCursorLoginError("");
      setCursorLoggingIn(false);
      return;
    }
    if (next.login?.active) {
      // An in-flight login supersedes a previous client-side failure.
      setCursorLoginError("");
      const snapshotUrl = (next.login.auth_url || "").trim();
      if (snapshotUrl) {
        setCursorAuthUrl(snapshotUrl);
      }
      return;
    }
    if (next.login && !next.login.active) {
      setCursorAuthUrl("");
      if (next.login.state === "error" && next.login.message) {
        setCursorLoginError(next.login.message);
      }
    }
  };

  /**
   * Refresh Cursor CLI status.
   * A transient GET failure keeps the previous snapshot so readiness and the
   * Cursor card do not treat the CLI as missing or logged out.
   */
  const refreshCursorStatus = async () => {
    setCursorChecking(true);
    try {
      const res = await axios.get("/api/cursor/status");
      applyCursorStatus(res.data as CursorStatus);
    } catch {
      // Keep the previous cursorStatus snapshot on GET failure.
    } finally {
      setCursorChecking(false);
    }
  };

  const refreshCodexStatus = async (validateToken = false) => {
    if (validateToken) {
      setCodexChecking(true);
      setCodexOAuthError("");
    }
    try {
      const res = validateToken
        ? await axios.post("/api/codex/status/check")
        : await axios.get("/api/codex/status");
      const next = res.data as CodexStatus;
      setCodexStatus(next);
      if (validateToken && next.validation_error && next.credential_valid !== false) {
        setCodexOAuthError(next.validation_error);
      }
    } catch (e: unknown) {
      if (validateToken) {
        const detail = (e as { response?: { data?: { detail?: string } } })?.response?.data?.detail;
        setCodexOAuthError(typeof detail === "string" ? detail : (e as Error).message);
      }
    } finally {
      if (validateToken) setCodexChecking(false);
    }
  };

  const openAuthUrlInBrowser = (url: string) => {
    const trimmed = url.trim();
    // An MCP server influences its login URL, so never open other schemes such as javascript:.
    if (!/^https?:\/\//i.test(trimmed)) return;
    const pyApi = window.pywebview?.api as { open_external_url?: (u: string) => boolean } | undefined;
    if (pyApi?.open_external_url) {
      pyApi.open_external_url(trimmed);
      return;
    }
    window.open(trimmed, "_blank", "noopener,noreferrer");
  };

  const handleCopyAuthUrl = async (url: string) => {
    if (!url.trim()) return;
    await copyToClipboard(url.trim());
    toast.success(t("toast.copied"));
  };

  useEffect(() => {
    refreshCodexStatus().catch(() => {});
    refreshCursorStatus().catch(() => {});
  }, []);

  const reloadSkills = () =>
    axios
      .get("/api/settings/skills")
      .then((res) => {
        setSkills(res.data.skills || []);
        setSkillsStatus("ready");
      })
      .catch((e) => {
        console.error("Load skills failed:", e);
        setSkillsStatus("error");
      });

  const handleRetrySkills = async () => {
    setRetryingSkills(true);
    await reloadSkills();
    setRetryingSkills(false);
  };

  useEffect(() => {
    reloadSkills();
    axios.get("/api/settings/agents-md").then((res) => setAgentsMd(res.data.content || "")).catch(() => {});
    axios.get("/api/settings/memory-md").then((res) => setMemoryMd(res.data.content || "")).catch(() => {});
  }, []);

  /** Refreshes the MCP list; never rejects. */
  const reloadMcp = useCallback(async () => {
    const requests = mcpRequestsRef.current;
    const requestId = ++requests.sent;
    const isOutdated = () => requestId <= requests.applied;
    try {
      const res = await axios.get("/api/settings/mcp");
      if (isOutdated()) return;
      requests.applied = requestId;
      const servers: McpServerSummary[] = res.data.servers || [];
      setMcpServers(servers);
      setMcpStatus("ready");
      // The browser may have finished the login without a pasted URL, so close its panel here.
      setMcpLoginName((name) => {
        const status = servers.find((server) => server.name === name)?.status;
        return status === "needs_login" || status === "connecting" ? name : null;
      });
    } catch (e) {
      if (isOutdated()) return;
      requests.applied = requestId;
      console.error("Load MCP servers failed:", (e as Error).message);
      setMcpLoadError(getApiErrorDetail(e));
      setMcpStatus("error");
    }
  }, []);

  const mcpSectionActive = activeSection === "agent-behavior";

  // Reload on every visit, because an agent's tool call can change a server's status.
  useEffect(() => {
    if (mcpSectionActive) void reloadMcp();
  }, [mcpSectionActive, reloadMcp]);

  const shouldPollMcp = mcpSectionActive
    && (mcpLoginName !== null || mcpBusy.length > 0 || mcpServers.some((server) => server.status === "connecting"));

  useEffect(() => {
    if (!shouldPollMcp) return;
    const refresh = () => void reloadMcp();
    const timer = window.setInterval(refresh, MCP_POLL_INTERVAL_MS);
    // Browsers slow down timers in background tabs, so also refresh when the user returns.
    window.addEventListener("focus", refresh);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", refresh);
    };
  }, [shouldPollMcp, reloadMcp]);

  useEffect(() => {
    return () => {
      streamAbortRef.current?.abort();
      candidateAbortRef.current?.abort();
    };
  }, []);

  useEffect(() => {
    setIsDesktop(isDesktopRuntime());
    const timer = window.setTimeout(() => setIsDesktop(isDesktopRuntime()), 300);
    return () => window.clearTimeout(timer);
  }, []);

  const isCodexMode = settings.api_format === "codex";
  const isCursorMode = settings.api_format === "cursor";
  const testModel = (() => {
    if (isCodexMode) {
      if (isCodexModelId(settings.selected_model)) return settings.selected_model;
      const fromList = (settings.models || []).map((m) => m.id).find(isCodexModelId);
      return fromList || "";
    }
    if (isCursorMode) return settings.selected_model || "";
    return settings.selected_model || settings.models?.[0]?.id || "";
  })();

  useEffect(() => {
    if (!isCodexMode || codexStatus?.logged_in) return;
    const shouldPoll = codexLoggingIn
      || !!codexAuthUrl.trim()
      || codexStatus?.oauth?.state === "pending"
      || codexStatus?.oauth?.active;
    if (!shouldPoll) return;
    const timer = window.setInterval(async () => {
      try {
        const res = await axios.get("/api/codex/status");
        const next = res.data as CodexStatus;
        setCodexStatus(next);
        if (next.logged_in) {
          setCodexLoggingIn(false);
          setCodexAuthUrl("");
          setCodexCallbackUrl("");
          setCodexCallbackError("");
        } else if (next.oauth?.state === "error") {
          setCodexLoggingIn(false);
        }
      } catch {
        /* ignore */
      }
    }, 1500);
    return () => window.clearInterval(timer);
  }, [
    isCodexMode,
    codexLoggingIn,
    codexAuthUrl,
    codexStatus?.logged_in,
    codexStatus?.oauth?.state,
    codexStatus?.oauth?.active,
  ]);

  useEffect(() => {
    if (!isCursorMode || cursorStatus?.logged_in) return;
    const shouldPoll = cursorLoggingIn
      || !!cursorAuthUrl.trim()
      || cursorStatus?.login?.active;
    if (!shouldPoll) return;
    const timer = window.setInterval(async () => {
      try {
        const res = await axios.get("/api/cursor/status");
        applyCursorStatus(res.data as CursorStatus);
      } catch {
        /* ignore */
      }
    }, 1500);
    return () => window.clearInterval(timer);
  }, [
    isCursorMode,
    cursorLoggingIn,
    cursorAuthUrl,
    cursorStatus?.logged_in,
    cursorStatus?.login?.active,
  ]);

  const buildStreamTestFingerprint = useCallback((modelId = settings.selected_model) => (
    [
      settings.api_format,
      settings.base_url.trim(),
      settings.api_key,
      modelId,
      codexStatus?.logged_in ? "1" : "0",
      cursorStatus?.logged_in ? "1" : "0",
    ].join("")
  ), [settings.api_format, settings.base_url, settings.api_key, settings.selected_model, codexStatus?.logged_in, cursorStatus?.logged_in]);

  useEffect(() => {
    const fp = buildStreamTestFingerprint();
    if (streamTestFingerprintRef.current && streamTestFingerprintRef.current !== fp) {
      streamAbortRef.current?.abort();
      setStreamTesting(false);
      setStreamOutput("");
      setStreamError("");
      setStreamSuccess(false);
      streamTestFingerprintRef.current = "";
    }
  }, [buildStreamTestFingerprint]);

  const streamResultMatchesConfig = streamTestFingerprintRef.current === buildStreamTestFingerprint();
  const providerLabel = settings.api_format === "codex" ? "codex" : settings.api_format;
  const candidateStatusLabel = (status: CandidateStatus) => {
    if (status === "testing") return t("settings.modelStatusTesting");
    if (status === "ok") return t("settings.modelStatusOk");
    if (status === "failed") return t("settings.modelStatusFailed");
    return t("settings.modelStatusUnknown");
  };

  const testModelAvailability = async (modelId: string, signal?: AbortSignal) => {
    const baseUrl = getApiBaseUrl() || (typeof window !== "undefined" ? window.location.origin : "");
    const headers: Record<string, string> = { "Content-Type": "application/json" };
    const accessKey = getAccessKey();
    if (accessKey) headers["X-Access-Key"] = accessKey;

    const resp = await fetch(`${baseUrl}/api/models/stream-test`, {
      method: "POST",
      headers,
      body: JSON.stringify({
        base_url: settings.base_url,
        api_key: settings.api_key,
        api_format: settings.api_format,
        model: modelId,
      }),
      signal,
    });

    if (!resp.ok) {
      const err = await resp.json().catch(() => ({}));
      throw new Error(err.detail || `HTTP ${resp.status}`);
    }

    const reader = resp.body?.getReader();
    if (!reader) throw new Error("No response body");

    const decoder = new TextDecoder();
    let buffer = "";
    let error = "";
    let done = false;

    while (true) {
      const { done: streamDone, value } = await reader.read();
      if (signal?.aborted) {
        const abortError = new Error("The operation was aborted");
        abortError.name = "AbortError";
        throw abortError;
      }
      if (streamDone) break;
      buffer += decoder.decode(value, { stream: true });
      const lines = buffer.split("\n");
      buffer = lines.pop() || "";

      for (const line of lines) {
        if (!line.startsWith("data: ")) continue;
        try {
          const data = JSON.parse(line.slice(6)) as { type: string; message?: string };
          if (data.type === "error") error = data.message || t("settings.streamTestFailed");
          if (data.type === "done") done = true;
        } catch {
          /* ignore malformed SSE lines */
        }
      }
    }

    if (error) throw new Error(error);
    if (!done) throw new Error(t("settings.streamTestFailed"));
  };

  const resolveTestModelId = (fetched: ModelInfo[] = []) => {
    if (isCodexMode) {
      const fetchedIds = fetched.map((m) => m.id).filter(isCodexModelId);
      if (fetchedIds.includes(settings.selected_model)) return settings.selected_model;
      if (fetchedIds[0]) return fetchedIds[0];
      if (isCodexModelId(settings.selected_model)) return settings.selected_model;
      const fromList = (settings.models || []).map((m) => m.id).find(isCodexModelId);
      return fromList || "";
    }
    if (isCursorMode) {
      if (settings.selected_model && fetched.some((m) => m.id === settings.selected_model)) {
        return settings.selected_model;
      }
      return settings.selected_model || "";
    }
    return settings.selected_model || fetched[0]?.id || settings.models?.[0]?.id || "";
  };

  const canTestConnection = isCodexMode
    || (isCursorMode ? Boolean(cursorStatus?.logged_in) : Boolean(settings.base_url && settings.api_key));

  const handleStreamTest = async (modelOverride?: string) => {
    if (!canTestConnection) return;
    const modelId = modelOverride || testModel;
    if (!modelId) {
      setStreamError(t("settings.streamTestNeedModel"));
      setStreamSuccess(false);
      setStreamOutput("");
      return;
    }

    streamAbortRef.current?.abort();
    const controller = new AbortController();
    streamAbortRef.current = controller;
    // Use the model actually under test so a catalog refresh that updates
    // selected_model does not look like a config change and abort the stream.
    streamTestFingerprintRef.current = buildStreamTestFingerprint(modelId);

    setStreamTesting(true);
    setStreamOutput("");
    setStreamError("");
    setStreamSuccess(false);

    try {
      const baseUrl = getApiBaseUrl() || (typeof window !== "undefined" ? window.location.origin : "");
      const headers: Record<string, string> = { "Content-Type": "application/json" };
      const accessKey = getAccessKey();
      if (accessKey) headers["X-Access-Key"] = accessKey;

      const resp = await fetch(`${baseUrl}/api/models/stream-test`, {
        method: "POST",
        headers,
        body: JSON.stringify({
          base_url: settings.base_url,
          api_key: settings.api_key,
          api_format: settings.api_format,
          model: modelId,
        }),
        signal: controller.signal,
      });

      if (!resp.ok) {
        const err = await resp.json().catch(() => ({}));
        throw new Error(err.detail || `HTTP ${resp.status}`);
      }

      const reader = resp.body?.getReader();
      if (!reader) throw new Error("No response body");

      const decoder = new TextDecoder();
      let buffer = "";

      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });

        const lines = buffer.split("\n");
        buffer = lines.pop() || "";

        for (const line of lines) {
          if (!line.startsWith("data: ")) continue;
          try {
            const data = JSON.parse(line.slice(6)) as {
              type: string;
              content?: string;
              message?: string;
            };
            if (data.type === "token" && data.content) {
              setStreamOutput((prev) => prev + data.content);
            } else if (data.type === "error") {
              setStreamError(data.message || t("settings.streamTestFailed"));
            } else if (data.type === "done") {
              setStreamSuccess(true);
            }
          } catch {
            /* ignore malformed SSE lines */
          }
        }
      }
    } catch (e: unknown) {
      if ((e as Error).name !== "AbortError") {
        setStreamError((e as Error).message || t("settings.streamTestFailed"));
      }
    } finally {
      setStreamTesting(false);
      if (streamAbortRef.current === controller) {
        streamAbortRef.current = null;
      }
    }
  };

  const handleStopStreamTest = () => {
    streamAbortRef.current?.abort();
    streamAbortRef.current = null;
    setStreamTesting(false);
  };

  const handleFetchModels = async (): Promise<{ ok: boolean; models: ModelInfo[] }> => {
    if (!canDiscoverModels(settings.api_format, settings.base_url, settings.api_key)) {
      return { ok: false, models: [] };
    }
    if (isCursorMode && !cursorStatus?.logged_in) {
      setFetchError(t("settings.cursorNotLoggedIn"));
      return { ok: false, models: [] };
    }
    const requestId = ++fetchRequestRef.current;
    setFetching(true);
    setFetchError("");
    setCatalogSource(null);
    // Clearing the list hides Stop, so abort the in-flight candidate request and drop the ref.
    candidateAbortRef.current?.abort();
    candidateAbortRef.current = null;
    setCandidateModels([]);
    try {
      const res = await axios.post("/api/models/fetch", {
        base_url: settings.base_url,
        api_key: settings.api_key,
        api_format: settings.api_format,
      });
      if (requestId !== fetchRequestRef.current) return { ok: false, models: [] };
      if (res.data.error) {
        setFetchError(res.data.error);
        return { ok: false, models: [] };
      }
      const fetched: ModelInfo[] = res.data.models || [];
      if (fetched.length === 0) {
        setFetchError(t(
          isCodexMode
            ? "settings.codexCatalogUnavailable"
            : isCursorMode
              ? "settings.cursorCatalogUnavailable"
              : "settings.noModelsReturned",
        ));
        return { ok: false, models: [] };
      }
      if (isCursorMode) {
        setCatalogSource({ source: res.data.source, fetchedAt: res.data.fetched_at });
        setSettings((prev) => {
          if (prev.api_format !== "cursor") return prev;
          const catalogIds = new Set(fetched.map((m) => m.id));
          const selected_model = catalogIds.has(prev.selected_model) ? prev.selected_model : "";
          return { ...prev, models: fetched, selected_model };
        });
      }
      if (isCodexMode) {
        setCatalogSource({ source: res.data.source, fetchedAt: res.data.fetched_at });
        setSettings((prev) => {
          if (prev.api_format !== "codex") return prev;
          const models = mergeDiscoveredCodexModels(prev.models || [], fetched);
          const selected_model = fetched.some((m) => m.id === prev.selected_model) ? prev.selected_model : fetched[0].id;
          const selected = models.find((m) => m.id === selected_model);
          const options = uiReasoningEfforts(selected?.supported_reasoning_levels);
          const reasoning_effort = prev.reasoning_effort && !options.includes(prev.reasoning_effort)
            ? resolveReasoningEffort("", selected, prev.effective_reasoning_effort)
            : prev.reasoning_effort;
          return { ...prev, models, selected_model, reasoning_effort };
        });
      }
      const existingIds = new Set((settings.models || []).map(m => m.id));
      setCandidateModels(fetched.map((m) => ({
        ...m,
        provider: m.provider || providerLabel,
        selected: !existingIds.has(m.id),
        status: "unknown",
      })));
      return { ok: true, models: fetched };
    } catch (e: unknown) {
      const err = e as { response?: { data?: { detail?: string } } };
      if (requestId === fetchRequestRef.current) setFetchError(err.response?.data?.detail || t("settings.fetchFailed"));
      return { ok: false, models: [] };
    } finally {
      if (requestId === fetchRequestRef.current) setFetching(false);
    }
  };

  const handleCodexLogin = async () => {
    setCodexLoggingIn(true);
    setCodexCallbackUrl("");
    setCodexCallbackError("");
    setCodexOAuthError("");
    try {
      const res = await axios.post("/api/codex/oauth/start", { open_browser: false });
      let authUrl = (res.data?.auth_url as string) || "";
      if (!authUrl) {
        const st = await axios.get("/api/codex/status");
        authUrl = (st.data?.oauth?.auth_url as string) || "";
      }
      if (!authUrl) {
        setCodexOAuthError(t("settings.codexGenerateLinkFailed"));
        setCodexAuthUrl("");
        return;
      }
      setCodexAuthUrl(authUrl);
      const st = await axios.get("/api/codex/status");
      setCodexStatus(st.data as CodexStatus);
    } catch (e: unknown) {
      const detail = (e as { response?: { data?: { detail?: string } } })?.response?.data?.detail;
      setCodexOAuthError(typeof detail === "string" ? detail : t("settings.codexGenerateLinkFailed"));
      setCodexAuthUrl("");
    } finally {
      setCodexLoggingIn(false);
    }
  };

  const handleCodexCallbackSubmit = async () => {
    const callbackUrl = codexCallbackUrl.trim();
    if (!callbackUrl) return;
    setCodexCallbackSubmitting(true);
    setCodexCallbackError("");
    try {
      const res = await axios.post("/api/codex/oauth/callback", { callback_url: callbackUrl });
      if (res.data?.already_logged_in) {
        setCodexCallbackError("");
      }
      setCodexCallbackUrl("");
      setCodexAuthUrl("");
      setCodexLoggingIn(false);
      await refreshCodexStatus();
    } catch (e: unknown) {
      const detail = (e as { response?: { data?: { detail?: string } } })?.response?.data?.detail;
      setCodexCallbackError(typeof detail === "string" ? detail : (e as Error).message || t("settings.codexCallbackFailed"));
    } finally {
      setCodexCallbackSubmitting(false);
    }
  };

  const handleCodexLogout = async () => {
    if (!window.confirm(t("settings.codexLogoutConfirm"))) return;
    setCodexLoggingOut(true);
    setCodexOAuthError("");
    try {
      await axios.post("/api/codex/logout");
      setCodexAuthUrl("");
      setCodexCallbackUrl("");
      setCodexCallbackError("");
      await refreshCodexStatus();
    } catch (e: unknown) {
      const detail = (e as { response?: { data?: { detail?: string } } })?.response?.data?.detail;
      setCodexOAuthError(typeof detail === "string" ? detail : t("settings.codexLogoutFailed"));
    } finally {
      setCodexLoggingOut(false);
    }
  };

  const codexStatusText = () => {
    if (codexChecking) return t("settings.codexCheckingStatus");
    if (!codexStatus) return t("settings.fetching");
    if (codexStatus.credential_valid === true) return t("settings.codexTokenValid");
    if (codexStatus.logged_in) return t("settings.codexLoggedIn");
    if (codexStaleRemotePending) return t("settings.codexStaleOAuth");
    if (displayedCodexAuthUrl) return t("settings.codexLinkReady");
    if (codexLoggingIn) return t("settings.codexLoggingIn");
    if (codexStatus.oauth?.state === "error") {
      return codexStatus.oauth?.message || t("settings.codexCallbackFailed");
    }
    if (codexStatus.oauth?.state === "pending") {
      return t("settings.codexWaitingAuthorization");
    }
    if (codexStatus.cli_logged_in) {
      return t("settings.codexCliLoggedInWinkTermNotAuthorized");
    }
    return t("settings.codexNotLoggedIn");
  };

  const displayedCodexAuthUrl = codexAuthUrl.trim();
  const codexStaleRemotePending = Boolean(
    !displayedCodexAuthUrl
    && !codexLoggingIn
    && codexStatus?.oauth?.state === "pending"
    && codexStatus?.oauth?.active,
  );
  const showCodexAuthUrlPanel = isCodexMode && (!codexStatus?.logged_in || !!displayedCodexAuthUrl);
  const showCodexCallbackForm = isCodexMode && !codexStatus?.logged_in;

  const handleAddModel = () => {
    if (!newModelId.trim()) return;
    if (isCodexMode && !isCodexModelId(newModelId)) {
      setFetchError(t("settings.codexModelInvalid"));
      return;
    }
    setSettings(prev => ({
      ...prev,
      models: [...(prev.models || []), {
        id: newModelId.trim(),
        name: newModelName.trim() || newModelId.trim(),
        provider: providerLabel,
      }],
    }));
    setNewModelId("");
    setNewModelName("");
  };

  const handleRemoveModel = (id: string) => {
    setSettings(prev => ({
      ...prev,
      models: (prev.models || []).filter(m => m.id !== id),
      selected_model: prev.selected_model === id ? "" : prev.selected_model,
    }));
  };

  const handleClearModels = () => {
    setSettings(prev => ({ ...prev, models: [], selected_model: "" }));
  };

  const mergeModels = (models: ModelInfo[]) => {
    setSettings(prev => {
      const existing = new Set((prev.models || []).map(m => m.id));
      const additions = models.filter(m => !existing.has(m.id));
      return { ...prev, models: [...(prev.models || []), ...additions] };
    });
  };

  const handleToggleCandidate = (id: string) => {
    setCandidateModels(prev => prev.map(m => (
      m.id === id ? { ...m, selected: !m.selected } : m
    )));
  };

  const handleSelectAllCandidates = () => {
    const allSelected = candidateModels.every(m => m.selected);
    setCandidateModels(prev => prev.map(m => ({ ...m, selected: !allSelected })));
  };

  const beginCandidateTestController = () => {
    // A new run aborts the previous controller. Restore leftover testing rows first
    // so ids the new run does not claim do not stay stuck on testing.
    candidateAbortRef.current?.abort();
    setCandidateModels((prev) => restoreAbortedCandidateModels(prev));
    const controller = new AbortController();
    candidateAbortRef.current = controller;
    return controller;
  };

  const finishCandidateTestController = (controller: AbortController) => {
    if (candidateAbortRef.current === controller) {
      candidateAbortRef.current = null;
    }
  };

  const handleStopCandidateTests = () => {
    candidateAbortRef.current?.abort();
    candidateAbortRef.current = null;
    setCandidateModels((prev) => restoreAbortedCandidateModels(prev));
  };

  const writeCandidateTestOutcome = (
    controller: AbortController,
    modelId: string,
    outcome: CandidateTestOutcome,
  ) => {
    if (!canWriteCandidateTestResult(candidateAbortRef.current, controller)) {
      return;
    }
    setCandidateModels((prev) => applyCandidateTestOutcome(prev, modelId, outcome));
  };

  const handleTestCandidate = async (id: string) => {
    const controller = beginCandidateTestController();
    setCandidateModels(prev => prev.map(m => (
      m.id === id ? { ...m, status: "testing", error: "" } : m
    )));
    try {
      await testModelAvailability(id, controller.signal);
      if (!shouldContinueCandidateBatch(controller.signal)) {
        writeCandidateTestOutcome(controller, id, { status: "aborted" });
        return;
      }
      writeCandidateTestOutcome(controller, id, resolveCandidateTestOutcome(undefined, controller.signal, true));
    } catch (e: unknown) {
      if (isAbortError(e) || !shouldContinueCandidateBatch(controller.signal)) {
        writeCandidateTestOutcome(controller, id, { status: "aborted" });
        return;
      }
      writeCandidateTestOutcome(
        controller,
        id,
        resolveCandidateTestOutcome(e, controller.signal, false),
      );
    } finally {
      finishCandidateTestController(controller);
    }
  };

  const handleTestCandidates = async () => {
    const controller = beginCandidateTestController();
    try {
      await runSequentialCandidateTests({
        modelIds: candidateModels.filter(m => m.selected).map(m => m.id),
        signal: controller.signal,
        testOne: (modelId, signal) => testModelAvailability(modelId, signal),
        onStart: (modelId) => {
          if (!canWriteCandidateTestResult(candidateAbortRef.current, controller)) {
            return;
          }
          if (!shouldContinueCandidateBatch(controller.signal)) {
            return;
          }
          setCandidateModels(prev => prev.map(m => (
            m.id === modelId ? { ...m, status: "testing", error: "" } : m
          )));
        },
        onOutcome: (modelId, outcome) => {
          writeCandidateTestOutcome(controller, modelId, outcome);
        },
      });
    } finally {
      finishCandidateTestController(controller);
    }
  };

  const handleAddSelectedCandidates = () => {
    mergeModels(candidateModels.filter(m => m.selected).map((m) => ({
      id: m.id,
      name: m.name,
      provider: m.provider,
    })));
  };

  const handleAddAvailableCandidates = () => {
    mergeModels(candidateModels.filter(m => m.status === "ok").map((m) => ({
      id: m.id,
      name: m.name,
      provider: m.provider,
      default_reasoning_level: m.default_reasoning_level,
      supported_reasoning_levels: m.supported_reasoning_levels,
      supports_reasoning_effort_updates: m.supports_reasoning_effort_updates,
    })));
  };

  const handleSave = async () => {
    setLoading(true);
    try {
      const { cursor_api_key: _cursorApiKey, ...settingsPayload } = settings;
      void _cursorApiKey;
      await axios.post("/api/settings", settingsPayload);
      const res = await axios.get("/api/settings");
      setSettings(sanitizeSettingsFromApi(res.data));
      if (settings.api_format === "cursor") {
        await refreshCursorStatus();
      }
      toast.success(t("toast.settingsSaved"));
    } catch (e) {
      console.error("Save settings failed:", e);
      toast.error(t("toast.settingsSaveFailed"));
    } finally {
      setLoading(false);
    }
  };

  /** Load Cursor status without treating a transient GET failure as logged-out. */
  const loadCursorStatusSnapshot = async (): Promise<CursorStatus | null> => {
    try {
      const res = await axios.get("/api/cursor/status");
      const next = res.data as CursorStatus;
      applyCursorStatus(next);
      return next;
    } catch {
      return null;
    }
  };

  /**
   * Keep waiting only while the user is logged in or a login job is still active.
   * A leftover snapshot URL on an inactive job is not treated as in-flight.
   * Returns true when the UI should keep polling instead of showing a hard failure.
   */
  const resumeCursorLoginIfActive = (next: CursorStatus | null): boolean => {
    if (!next) return false;
    if (next.logged_in) {
      setCursorAuthUrl("");
      setCursorLoginError("");
      return true;
    }
    if (next.login?.active) {
      const snapshotUrl = (next.login.auth_url || "").trim();
      if (snapshotUrl) setCursorAuthUrl(snapshotUrl);
      setCursorLoginError("");
      return true;
    }
    return false;
  };

  const handleCursorLogin = async () => {
    setCursorLoggingIn(true);
    setCursorLoginError("");
    try {
      const res = await axios.post("/api/cursor/login", undefined, CURSOR_LOGIN_REQUEST_OPTIONS);
      if (res.data?.already_logged_in) {
        setCursorAuthUrl("");
        await refreshCursorStatus();
        return;
      }
      const authUrl = (res.data?.auth_url as string) || (res.data?.login?.auth_url as string) || "";
      if (authUrl) {
        setCursorAuthUrl(authUrl);
        await refreshCursorStatus();
        return;
      }
      // Backend may return an in-flight job before the CLI prints a URL.
      const next = await loadCursorStatusSnapshot();
      if (resumeCursorLoginIfActive(next)) return;
      setCursorLoginError(t("settings.cursorLoginFailed"));
    } catch (e: unknown) {
      const detail = (e as { response?: { data?: { detail?: string } } })?.response?.data?.detail;
      // A client timeout does not cancel the backend login job.
      const next = await loadCursorStatusSnapshot();
      if (resumeCursorLoginIfActive(next)) return;
      setCursorLoginError(typeof detail === "string" ? detail : t("settings.cursorLoginFailed"));
      setCursorAuthUrl("");
    } finally {
      setCursorLoggingIn(false);
    }
  };

  const handleCursorLogout = async () => {
    if (!window.confirm(t("settings.cursorLogoutConfirm"))) return;
    setCursorLoggingOut(true);
    try {
      const res = await axios.post("/api/cursor/logout");
      applyCursorStatus(res.data as CursorStatus);
      setCursorAuthUrl("");
    } catch {
      toast.error(t("settings.cursorLogoutFailed"));
    } finally {
      setCursorLoggingOut(false);
    }
  };

  const handleSaveAgentsMd = async () => {
    setSavingAgentsMd(true);
    try {
      await axios.put("/api/settings/agents-md", { content: agentsMd });
      toast.success(t("toast.agentsMdSaved"));
    } catch (e) {
      console.error("Save agents.md failed:", e);
      toast.error(t("toast.settingsSaveFailed"));
    } finally {
      setSavingAgentsMd(false);
    }
  };

  const handleSaveMemoryMd = async () => {
    setSavingMemoryMd(true);
    try {
      await axios.put("/api/settings/memory-md", { content: memoryMd });
      toast.success(t("toast.memoryMdSaved"));
    } catch (e) {
      console.error("Save memory.md failed:", e);
      toast.error(t("toast.settingsSaveFailed"));
    } finally {
      setSavingMemoryMd(false);
    }
  };

  const toastSkillError = (e: unknown) => {
    console.error("Skill request failed:", e);
    toast.error(localizeDiagnostic(getApiErrorDetail(e) || t("toast.settingsSaveFailed"), locale));
  };

  const handleEditDoc = (doc: DocEditorId) => {
    editorLoadRef.current++;
    setEditingDoc(doc);
  };

  const handleAddSkill = () => {
    editorLoadRef.current++;
    setSkillContent(DEFAULT_SKILL);
    setEditingSkill({ name: null });
  };

  const handleEditSkill = async (name: string) => {
    // Ignore a slow response once the user has opened another editor.
    const requestId = ++editorLoadRef.current;
    try {
      const res = await axios.get(`/api/settings/skills/${name}`);
      if (requestId !== editorLoadRef.current) return;
      setSkillContent(res.data.content || "");
      setEditingSkill({ name });
    } catch (e) {
      if (requestId === editorLoadRef.current) toastSkillError(e);
    }
  };

  const handleSaveSkill = async () => {
    if (!editingSkill) return;
    setSavingSkill(true);
    try {
      if (editingSkill.name === null) {
        // A missing name is still sent so the backend can report the error.
        await axios.post("/api/settings/skills", {
          name: getSkillFrontmatterName(skillContent),
          content: skillContent,
        });
      } else {
        await axios.put(`/api/settings/skills/${editingSkill.name}`, { content: skillContent });
      }
      toast.success(t("toast.skillSaved"));
      setEditingSkill(null);
      await reloadSkills();
    } catch (e) {
      toastSkillError(e);
    } finally {
      setSavingSkill(false);
    }
  };

  const handleToggleSkill = async (name: string, enabled: boolean) => {
    try {
      await axios.put(`/api/settings/skills/${name}/enabled`, { enabled });
    } catch (e) {
      toastSkillError(e);
    }
    // Reload after a failure too, since the skill may have changed on disk.
    await reloadSkills();
  };

  const handleDeleteSkill = async (name: string) => {
    if (!window.confirm(t("settings.skillDeleteConfirm"))) return;
    try {
      await axios.delete(`/api/settings/skills/${name}`);
      toast.success(t("toast.skillDeleted"));
    } catch (e) {
      toastSkillError(e);
    }
    await reloadSkills();
  };

  /** Logs an MCP request error without its request body, which can hold secrets, and returns the text to show. */
  const describeMcpError = (e: unknown) => {
    console.error("MCP request failed:", (e as Error).message);
    return getApiErrorDetail(e) || t("settings.mcpRequestFailed");
  };

  const handleRetryMcp = () => {
    setMcpStatus("loading");
    void reloadMcp();
  };

  const openMcpEditor = (name: string | null, form: McpForm) => {
    setMcpForm(form);
    setMcpFormError("");
    setMcpPasteText("");
    setMcpInputMode("form");
    setEditingMcp({ name });
  };

  const closeMcpEditor = () => {
    // Do not keep pasted or typed secrets in memory.
    setMcpForm(EMPTY_MCP_FORM);
    setMcpPasteText("");
    setMcpInputMode("form");
    setEditingMcp(null);
  };

  const switchMcpInputMode = (mode: "form" | "paste") => {
    setMcpInputMode(mode);
    setMcpFormError("");
  };

  const handleAddMcp = () => {
    editorLoadRef.current++;
    openMcpEditor(null, EMPTY_MCP_FORM);
  };

  const handleEditMcp = async (name: string) => {
    const requestId = ++editorLoadRef.current;
    try {
      const res = await axios.get(`/api/settings/mcp/${name}`);
      if (requestId === editorLoadRef.current) openMcpEditor(name, toMcpForm(res.data, true));
    } catch (e) {
      if (requestId === editorLoadRef.current) toast.error(localizeDiagnostic(describeMcpError(e), locale));
    }
  };

  /** Runs one save from the editor; a failure keeps the editor and its contents. */
  const saveFromMcpEditor = async (save: () => Promise<unknown>) => {
    setMcpPending("saving");
    setMcpFormError("");
    try {
      await save();
      toast.success(t("toast.mcpSaved"));
      closeMcpEditor();
      await reloadMcp();
    } catch (e) {
      const message = describeMcpError(e);
      setMcpFormError(message);
      toast.error(localizeDiagnostic(message, locale));
    } finally {
      setMcpPending(null);
    }
  };

  const handleSaveMcp = async () => {
    if (!editingMcp) return;
    const isLocal = mcpForm.transport === "stdio";
    const env = fromMcpEntries(isLocal ? mcpForm.env : []);
    const headers = fromMcpEntries(isLocal ? [] : mcpForm.headers);
    if (!env || !headers) {
      setMcpFormError(t("settings.mcpInvalidEntries"));
      return;
    }
    const { name } = editingMcp;
    // The backend rejects fields of the other transport, so clear them after a switch.
    const payload: McpServerConfig = {
      // PUT cannot rename; keep the stored name even if paste filled a different one.
      name: name === null ? mcpForm.name.trim() : name,
      transport: mcpForm.transport,
      enabled: mcpForm.enabled,
      require_approval: mcpForm.require_approval,
      command: isLocal ? mcpForm.command.trim() : "",
      args: isLocal ? trimMcpArgs(mcpForm.args) : [],
      env,
      url: isLocal ? "" : mcpForm.url.trim(),
      headers,
    };
    await saveFromMcpEditor(async () => {
      if (name === null) {
        await axios.post("/api/settings/mcp", payload, MCP_REQUEST_OPTIONS);
      } else {
        await axios.put(`/api/settings/mcp/${name}`, payload, MCP_REQUEST_OPTIONS);
        // A pending login is bound to the previous URL.
        setMcpLoginName((current) => (current === name ? null : current));
      }
    });
  };

  const handleParseMcp = async () => {
    setMcpPending("parsing");
    setMcpFormError("");
    let servers: McpServerConfig[];
    try {
      const res = await axios.post("/api/settings/mcp/parse", { text: mcpPasteText });
      servers = res.data.servers;
    } catch (e) {
      setMcpFormError(describeMcpError(e));
      return;
    } finally {
      setMcpPending(null);
    }
    if (servers.length === 1) {
      const form = toMcpForm(servers[0], false);
      // PUT cannot rename, so a pasted server keeps the name already being edited.
      if (editingMcp?.name) form.name = editingMcp.name;
      setMcpForm(form);
      setMcpPasteText("");
      setMcpInputMode("form");
      return;
    }
    const question = t("settings.mcpImportConfirm")
      .replace("{count}", String(servers.length))
      .replace("{names}", servers.map((server) => server.name).join(", "));
    if (!window.confirm(question)) return;
    const mcpServers = Object.fromEntries(servers.map(({ name, ...config }) => [name, config]));
    await saveFromMcpEditor(() => axios.post("/api/settings/mcp", { mcpServers }, MCP_REQUEST_OPTIONS));
  };

  /** Runs one action on a listed server, blocks its row meanwhile, and reloads the list afterwards. */
  const runMcpAction = async (name: string, action: () => Promise<unknown>) => {
    setMcpBusy((names) => [...names, name]);
    try {
      await action();
    } catch (e) {
      toast.error(localizeDiagnostic(describeMcpError(e), locale));
    }
    await reloadMcp();
    setMcpBusy((names) => names.filter((item) => item !== name));
  };

  const handleToggleMcp = (name: string, change: { enabled: boolean } | { require_approval: boolean }) => {
    // Show the change at once, and ignore list responses requested before it.
    mcpRequestsRef.current.applied = mcpRequestsRef.current.sent;
    setMcpServers((servers) => servers.map((server) => (server.name === name ? { ...server, ...change } : server)));
    const path = "enabled" in change ? "enabled" : "require-approval";
    return runMcpAction(name, () => axios.put(`/api/settings/mcp/${name}/${path}`, change, MCP_REQUEST_OPTIONS));
  };

  const handleDeleteMcp = async (name: string) => {
    if (!window.confirm(t("settings.mcpDeleteConfirm"))) return;
    await runMcpAction(name, async () => {
      await axios.delete(`/api/settings/mcp/${name}`, MCP_REQUEST_OPTIONS);
      toast.success(t("toast.mcpDeleted"));
    });
  };

  const handleMcpLogin = (name: string) =>
    runMcpAction(name, async () => {
      const res = await axios.post(`/api/settings/mcp/${name}/oauth/start`, undefined, MCP_REQUEST_OPTIONS);
      setMcpAuthUrl(res.data.auth_url);
      setMcpCallbackUrl("");
      setMcpCallbackError("");
      setMcpLoginName(name);
    });

  const handleMcpCallbackSubmit = async (name: string) => {
    setMcpCallbackSubmitting(true);
    setMcpCallbackError("");
    try {
      await axios.post(
        `/api/settings/mcp/${name}/oauth/callback`,
        { callback_url: mcpCallbackUrl.trim() },
        MCP_REQUEST_OPTIONS,
      );
      setMcpCallbackUrl("");
      setMcpLoginName((current) => (current === name ? null : current));
    } catch (e) {
      setMcpCallbackError(describeMcpError(e));
    } finally {
      setMcpCallbackSubmitting(false);
    }
    await reloadMcp();
  };

  const handleMcpLogout = async (name: string) => {
    if (!window.confirm(t("settings.mcpLogoutConfirm"))) return;
    await runMcpAction(name, () =>
      axios.post(`/api/settings/mcp/${name}/oauth/logout`, undefined, MCP_REQUEST_OPTIONS));
  };

  const handleCheckUpdate = async () => {
    setCheckingUpdate(true);
    try {
      const res = await axios.get("/api/app/update/check");
      setUpdateInfo(res.data);
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleInstallUpdate = async () => {
    if (!updateInfo) return;
    if (!updateInfo.platform_supported) {
      window.open(updateInfo.release_url, "_blank", "noopener,noreferrer");
      return;
    }
    setInstallingUpdate(true);
    setUpdateJob(null);
    try {
      const res = await axios.post("/api/app/update/install");
      const jobId = res.data?.job_id;
      if (!jobId) {
        setInstallingUpdate(false);
        return;
      }
      const timer = window.setInterval(async () => {
        const jobRes = await axios.get(`/api/app/update/install/${jobId}`);
        const job = jobRes.data as UpdateJob;
        setUpdateJob(job);
        if (job.done) {
          window.clearInterval(timer);
          setInstallingUpdate(false);
        }
      }, 500);
    } catch {
      setInstallingUpdate(false);
    }
  };

  const handleSkipUpdate = () => {
    if (updateInfo?.latest_version) {
      localStorage.setItem("winkterm-skip-update-version", updateInfo.latest_version);
    }
    setUpdateInfo(null);
  };

  const hasModels = (settings.models?.length ?? 0) > 0;

  const aiSetupStatus: AiSetupStatus = (() => {
    if (streamTesting) return "testing";
    if (streamResultMatchesConfig && streamError) return "error";
    if (isCodexMode) {
      if (!codexStatus?.logged_in) return "needs-auth";
      if (!testModel) return "needs-auth";
      if (streamResultMatchesConfig && streamSuccess) return "ready";
      return "needs-auth";
    }
    if (isCursorMode) {
      if (!cursorStatus?.logged_in) return "needs-auth";
      if (!testModel) return "needs-auth";
      if (streamResultMatchesConfig && streamSuccess) return "ready";
      return "needs-auth";
    }
    if (!settings.base_url?.trim() && !settings.api_key?.trim()) return "not-configured";
    if (!settings.base_url?.trim() || !settings.api_key?.trim()) return "needs-auth";
    if (streamResultMatchesConfig && streamSuccess) return "ready";
    return "needs-auth";
  })();

  const aiStatusMessage = () => {
    if (aiSetupStatus === "testing") return t("settings.aiStatusTesting");
    if (aiSetupStatus === "ready") return t("settings.aiStatusReady");
    if (aiSetupStatus === "error") return streamError || t("settings.aiStatusError");
    if (aiSetupStatus === "not-configured") return t("settings.aiStatusNotConfigured");
    if (isCodexMode && codexStatus?.logged_in && !testModel) {
      return t("settings.aiSetupNeedModelHint");
    }
    if (isCursorMode && cursorStatus?.logged_in && !testModel) {
      return t("settings.aiSetupNeedModelHint");
    }
    if (isCursorMode && !cursorStatus?.logged_in) {
      return t("settings.cursorNotLoggedIn");
    }
    return isCodexMode
      ? (codexStatus?.oauth?.message || codexStatus?.message || t("settings.aiStatusNeedsAuth"))
      : t("settings.aiStatusNeedsAuth");
  };

  const canFetchModelsInSetup = canDiscoverModels(settings.api_format, settings.base_url, settings.api_key)
    && !(isCursorMode && !cursorStatus?.logged_in);

  const handleFetchModelsFromSetup = async () => {
    await handleFetchModels();
    setActiveSection("models");
  };

  // Refresh the catalog before the stream test so a stale selected model is not used.
  const handleTestConnection = async () => {
    const result = await handleFetchModels();
    if (!result.ok) return;
    await handleStreamTest(resolveTestModelId(result.models));
  };

  const sectionTitle = (id: SettingsSectionId) => {
    const map: Record<SettingsSectionId, string> = {
      "ai-setup": t("settings.navAiSetup"),
      models: t("settings.navModels"),
      "agent-behavior": t("settings.navAgentBehavior"),
      security: t("settings.navSecurity"),
      appearance: t("settings.navAppearance"),
      about: t("settings.navAbout"),
    };
    return map[id];
  };

  const setProviderFormat = (format: Settings["api_format"]) => {
    fetchRequestRef.current++;
    setFetching(false);
    // Clearing the list hides Stop, so abort the in-flight candidate request and drop the ref.
    candidateAbortRef.current?.abort();
    candidateAbortRef.current = null;
    setCandidateModels([]);
    setCatalogSource(null);
    setFetchError("");
    setSettings((prev) => {
      if (format === "codex") {
        const selected = isCodexModelId(prev.selected_model) ? prev.selected_model : "";
        const models = (prev.models || []).filter((m) => isCodexModelId(m.id));
        return {
          ...prev,
          api_format: format,
          models,
          selected_model: selected,
        };
      }
      if (format === "cursor") {
        const models = (prev.models || []).filter((m) => (m.provider || "") === "cursor");
        const selected = models.some((m) => m.id === prev.selected_model) ? prev.selected_model : "";
        return {
          ...prev,
          api_format: format,
          models,
          selected_model: selected,
        };
      }
      return { ...prev, api_format: format };
    });
  };

  const maskToken = (token: string) => {
    if (!token) return "";
    if (token.length <= 8) return "••••••••";
    return `${token.slice(0, 4)}••••••••${token.slice(-4)}`;
  };

  const renderSaveBar = () => (
    <button
      className="settings-btn settings-btn-primary settings-btn-full"
      onClick={handleSave}
      disabled={loading}
    >
      {loading ? (
        <>
          <span className="settings-spinner" />
          {t("settings.saving")}
        </>
      ) : (
        t("settings.save")
      )}
    </button>
  );

  const renderAiSetupSection = () => (
    <div className="settings-section-body">
      <div className={`settings-status-banner ${
        aiSetupStatus === "ready" ? "ready" : aiSetupStatus === "error" ? "error" : "warn"
      }`}>
        <span className="settings-status-dot-lg" />
        <div>
          <div style={{ fontWeight: 600, marginBottom: "4px" }}>{t("settings.aiStatusTitle")}</div>
          <div style={{ color: "var(--fg-secondary)", fontSize: "12px" }}>{localizeDiagnostic(aiStatusMessage(), locale)}</div>
        </div>
      </div>

      <div className="settings-field">
        <label className="settings-label">{t("settings.apiFormat")}</label>
        <div className="settings-provider-cards">
          {([
            { id: "codex" as const, title: t("settings.providerCodex"), badge: "recommended" as const },
            { id: "cursor" as const, title: t("settings.providerCursor"), badge: "advanced" as const },
            { id: "openai" as const, title: t("settings.providerOpenAI"), badge: "advanced" as const },
            { id: "anthropic" as const, title: t("settings.providerAnthropic"), badge: "advanced" as const },
          ]).map((p) => (
            <label
              key={p.id}
              className={`settings-provider-card ${settings.api_format === p.id ? "selected" : ""}`}
            >
              <input
                type="radio"
                name="api_format"
                checked={settings.api_format === p.id}
                onChange={() => setProviderFormat(p.id)}
              />
              <div className="settings-provider-card-main">
                <span className="settings-provider-card-title">
                  {p.title}
                  <span className={`settings-provider-card-badge ${p.badge === "advanced" ? "muted" : ""}`}>
                    {p.badge === "recommended" ? t("settings.providerRecommended") : t("settings.providerAdvanced")}
                  </span>
                </span>
              </div>
            </label>
          ))}
        </div>
      </div>

      {isCodexMode ? (
        <div className="settings-field">
          <label className="settings-label">{t("settings.codexLogin")}</label>
          <div className={codexStatus?.credential_valid === false ? "settings-error" : codexStatus?.logged_in ? "settings-success" : "settings-help"}>
            {localizeDiagnostic(codexStatusText(), locale)}
          </div>
          {codexOAuthError && (
            <div className="settings-error" style={{ marginTop: "8px" }}>{localizeDiagnostic(codexOAuthError, locale)}</div>
          )}
          <div className="settings-inline-actions" style={{ marginTop: "8px" }}>
            <button
              className="settings-btn settings-btn-secondary settings-btn-full"
              onClick={() => refreshCodexStatus(true)}
              disabled={codexChecking}
            >
              {codexChecking ? <span className="settings-spinner" /> : <RefreshIcon />}
              {codexChecking ? t("settings.codexCheckingStatus") : t("settings.codexCheckStatus")}
            </button>
            <button
              className="settings-btn settings-btn-primary settings-btn-full"
              onClick={handleCodexLogin}
              disabled={codexLoggingIn || !!codexStatus?.logged_in}
            >
              {codexLoggingIn ? (
                <>
                  <span className="settings-spinner" />
                  {t("settings.codexLoggingIn")}
                </>
              ) : (
                t("settings.codexLoginButton")
              )}
            </button>
            {codexStatus?.logged_in && (
              <button
                className="settings-btn settings-btn-secondary settings-btn-full"
                onClick={handleCodexLogout}
                disabled={codexLoggingOut}
              >
                {codexLoggingOut ? (
                  <>
                    <span className="settings-spinner" />
                    {t("settings.codexLoggingOut")}
                  </>
                ) : (
                  t("settings.codexLogoutButton")
                )}
              </button>
            )}
          </div>
          {showCodexAuthUrlPanel && (
            <div className="settings-codex-auth-panel">
              <label className="settings-label">{t("settings.codexAuthUrlLabel")}</label>
              <div className="settings-help">
                {displayedCodexAuthUrl
                  ? t("settings.codexLinkReady")
                  : t("settings.codexAuthUrlHelpPending")}
              </div>
              <input
                type="text"
                className="settings-input settings-codex-auth-url"
                value={displayedCodexAuthUrl}
                readOnly
                placeholder={t("settings.codexAuthUrlHelpPending")}
                onFocus={(e) => e.target.select()}
                style={{ marginTop: "6px", fontSize: "12px" }}
              />
              <div className="settings-codex-auth-actions">
                <button
                  type="button"
                  className="settings-btn settings-btn-secondary"
                  onClick={() => handleCopyAuthUrl(displayedCodexAuthUrl)}
                  disabled={!displayedCodexAuthUrl.trim()}
                >
                  {t("settings.codexCopyAuthUrl")}
                </button>
                <button
                  type="button"
                  className="settings-btn settings-btn-secondary"
                  onClick={() => openAuthUrlInBrowser(displayedCodexAuthUrl)}
                  disabled={!displayedCodexAuthUrl.trim()}
                >
                  {t("settings.codexOpenInBrowser")}
                </button>
              </div>
            </div>
          )}
          {showCodexCallbackForm && (
            <div className="settings-field" style={{ marginTop: "12px" }}>
              <label className="settings-label">{t("settings.codexCallbackLabel")}</label>
              <textarea
                className="settings-input settings-textarea"
                value={codexCallbackUrl}
                onChange={(e) => setCodexCallbackUrl(e.target.value)}
                placeholder={t("settings.codexCallbackPlaceholder")}
                rows={3}
              />
              <div className="settings-help">{t("settings.codexCallbackHelp")}</div>
              {codexCallbackError && (
                <div className="settings-error" style={{ marginTop: "8px" }}>{localizeDiagnostic(codexCallbackError, locale)}</div>
              )}
              <button
                className="settings-btn settings-btn-primary settings-btn-full"
                style={{ marginTop: "8px" }}
                onClick={handleCodexCallbackSubmit}
                disabled={codexCallbackSubmitting || !codexCallbackUrl.trim()}
              >
                {codexCallbackSubmitting ? (
                  <>
                    <span className="settings-spinner" />
                    {t("settings.codexCallbackSubmitting")}
                  </>
                ) : (
                  t("settings.codexCallbackSubmit")
                )}
              </button>
            </div>
          )}
          <div className="settings-field" style={{ marginTop: "12px" }}>
            <label className="settings-label">{t("settings.codexClientVersion")}</label>
            <input
              type="text"
              className="settings-input"
              value={settings.codex_client_version}
              onChange={(e) => setSettings({ ...settings, codex_client_version: e.target.value })}
              placeholder={codexStatus?.client_version?.codex_cli || codexStatus?.client_version?.default || "0.142.5"}
            />
            <div className="settings-help">{t("settings.codexClientVersionHelp")}</div>
            {codexStatus?.client_version?.effective && (
              <div className="settings-help" style={{ marginTop: "4px" }}>
                {t("settings.codexClientVersionEffective")
                  .replace("{version}", codexStatus.client_version.effective)
                  .replace("{source}", codexStatus.client_version.source)}
              </div>
            )}
          </div>
          <div className="settings-help" style={{ marginTop: "8px" }}>{t("settings.codexHelp")}</div>
        </div>
      ) : isCursorMode ? (
        <div className="settings-field">
          <label className="settings-label">{t("settings.cursorLogin")}</label>
          {/* Unknown status is fetching, not a missing CLI. Error styling only after installed: false. */}
          <div className={cursorStatus && !cursorStatus.installed ? "settings-error" : "settings-help"}>
            {cursorChecking
              ? t("settings.cursorCheckingStatus")
              : !cursorStatus
                ? t("settings.fetching")
                : cursorStatus.installed
                  ? t("settings.cursorCliInstalled").replace("{version}", cursorStatus.cli_version || "")
                  : t("settings.cursorCliMissing")}
          </div>
          <div className={cursorStatus?.logged_in ? "settings-success" : "settings-help"} style={{ marginTop: "4px" }}>
            {cursorLoggingIn || cursorStatus?.login?.active || cursorAuthUrl
              ? t("settings.cursorLoggingIn")
              : !cursorStatus
                ? (cursorChecking ? t("settings.cursorCheckingStatus") : t("settings.fetching"))
                : cursorStatus.logged_in
                  ? t("settings.cursorLoggedIn")
                  : t("settings.cursorNotLoggedIn")}
          </div>
          {cursorLoginError && (
            <div className="settings-error" style={{ marginTop: "8px" }}>{localizeDiagnostic(cursorLoginError, locale)}</div>
          )}
          <div className="settings-inline-actions" style={{ marginTop: "8px" }}>
            <button
              className="settings-btn settings-btn-secondary settings-btn-full"
              onClick={() => refreshCursorStatus()}
              disabled={cursorChecking}
            >
              {cursorChecking ? <span className="settings-spinner" /> : <RefreshIcon />}
              {cursorChecking ? t("settings.cursorCheckingStatus") : t("settings.cursorCheckStatus")}
            </button>
            {!cursorStatus?.logged_in && (
              <button
                className="settings-btn settings-btn-primary settings-btn-full"
                onClick={handleCursorLogin}
                disabled={cursorLoggingIn || !!cursorStatus?.login?.active || !cursorStatus?.installed}
              >
                {cursorLoggingIn || cursorStatus?.login?.active ? (
                  <>
                    <span className="settings-spinner" />
                    {t("settings.cursorLoggingIn")}
                  </>
                ) : (
                  t("settings.cursorLoginButton")
                )}
              </button>
            )}
            {cursorStatus?.logged_in && (
              <button
                className="settings-btn settings-btn-secondary settings-btn-full"
                onClick={handleCursorLogout}
                disabled={cursorLoggingOut}
              >
                {cursorLoggingOut ? (
                  <>
                    <span className="settings-spinner" />
                    {t("settings.cursorLoggingOut")}
                  </>
                ) : (
                  t("settings.cursorLogoutButton")
                )}
              </button>
            )}
          </div>
          {!!cursorAuthUrl.trim() && (
            <div className="settings-codex-auth-panel">
              <label className="settings-label">{t("settings.codexAuthUrlLabel")}</label>
              <div className="settings-help">{t("settings.cursorAuthUrlHelp")}</div>
              <input
                type="text"
                className="settings-input settings-codex-auth-url"
                value={cursorAuthUrl.trim()}
                readOnly
                placeholder={t("settings.cursorAuthUrlHelp")}
                onFocus={(e) => e.target.select()}
                style={{ marginTop: "6px", fontSize: "12px" }}
              />
              <div className="settings-codex-auth-actions">
                <button
                  type="button"
                  className="settings-btn settings-btn-secondary"
                  onClick={() => handleCopyAuthUrl(cursorAuthUrl)}
                  disabled={!cursorAuthUrl.trim()}
                >
                  {t("settings.codexCopyAuthUrl")}
                </button>
                <button
                  type="button"
                  className="settings-btn settings-btn-secondary"
                  onClick={() => openAuthUrlInBrowser(cursorAuthUrl)}
                  disabled={!cursorAuthUrl.trim()}
                >
                  {t("settings.codexOpenInBrowser")}
                </button>
              </div>
            </div>
          )}
          <div className="settings-help" style={{ marginTop: "8px" }}>{t("settings.cursorHelp")}</div>
          {cursorStatus?.logged_in && (
            <div className="settings-help" style={{ marginTop: "4px" }}>{t("settings.cursorLogoutConfirm")}</div>
          )}
        </div>
      ) : (
        <>
          <div className="settings-field">
            <label className="settings-label">{t("settings.baseUrl")}</label>
            <input
              type="text"
              className="settings-input"
              value={settings.base_url}
              onChange={(e) => setSettings({ ...settings, base_url: e.target.value })}
              placeholder={settings.api_format === "openai" ? "https://api.openai.com/v1" : "https://api.anthropic.com"}
            />
            <div className="settings-help">
              {settings.api_format === "openai" ? t("settings.openaiHelp") : t("settings.anthropicHelp")}
            </div>
          </div>
          <div className="settings-field">
            <label className="settings-label">{t("settings.apiKey")}</label>
            <input
              type="password"
              className="settings-input"
              value={settings.api_key}
              onChange={(e) => setSettings({ ...settings, api_key: e.target.value })}
              placeholder="sk-..."
            />
          </div>
        </>
      )}

      <div className="settings-inline-actions">
        {!testModel ? (
          <>
            <button
              className="settings-btn settings-btn-primary settings-btn-full"
              onClick={handleFetchModelsFromSetup}
              disabled={fetching || !canFetchModelsInSetup}
            >
              {fetching ? (
                <>
                  <span className="settings-spinner" />
                  {t("settings.fetching")}
                </>
              ) : (
                <>
                  <RefreshIcon />
                  {t("settings.fetchModelsGoModels")}
                </>
              )}
            </button>
            <button
              type="button"
              className="settings-btn settings-btn-secondary settings-btn-full"
              onClick={() => setActiveSection("models")}
            >
              {t("settings.goToModelsSection")}
            </button>
          </>
        ) : (
          <button
            className="settings-btn settings-btn-secondary settings-btn-full"
            onClick={handleTestConnection}
            disabled={fetching || streamTesting || !canTestConnection}
          >
            {fetching || streamTesting ? (
              <>
                <span className="settings-spinner" />
                {fetching ? t("settings.fetching") : t("settings.aiStatusTesting")}
              </>
            ) : (
              t("settings.testConnection")
            )}
          </button>
        )}
      </div>

      {!testModel && (
        <div className="settings-help" style={{ marginTop: "8px" }}>
          {canFetchModelsInSetup ? t("settings.aiSetupNeedModelHint") : t("settings.aiSetupCompleteAuthFirst")}
        </div>
      )}

      {fetchError && testModel && (
        <div className="settings-error" style={{ marginTop: "12px" }}>
          <span className="settings-error-icon"><ErrorIcon /></span>
          {localizeDiagnostic(fetchError, locale)}
        </div>
      )}

      {streamTesting && (
        <button
          className="settings-btn settings-btn-secondary settings-btn-full"
          onClick={handleStopStreamTest}
          style={{ marginTop: "8px" }}
        >
          {t("settings.streamTestStop")}
        </button>
      )}

      {(streamResultMatchesConfig && (streamOutput || streamError || streamSuccess)) && (
        <div className="settings-stream-result" style={{ marginTop: "12px" }}>
          {streamError ? (
            <div className="settings-error">
              <span className="settings-error-icon"><ErrorIcon /></span>
              {localizeDiagnostic(streamError, locale)}
            </div>
          ) : (
            <>
              {streamSuccess && (
                <div className="settings-success">
                  <CheckIcon />
                  {t("settings.streamTestSuccess")}
                </div>
              )}
              {streamOutput && <pre className="settings-stream-output">{streamOutput}</pre>}
            </>
          )}
        </div>
      )}

      <div style={{ marginTop: "20px" }}>{renderSaveBar()}</div>
    </div>
  );

  const renderModelsSection = () => (
    <div className="settings-section-body">
      <p className="settings-section-desc" style={{ padding: 0, marginBottom: "16px" }}>
        {t("settings.modelsIntro")}
      </p>

      <div className="settings-inline-actions">
        <button
          className="settings-btn settings-btn-secondary settings-btn-full"
          onClick={handleFetchModels}
          disabled={fetching || !canFetchModelsInSetup}
        >
          {fetching ? (
            <>
              <span className="settings-spinner" />
              {t("settings.fetching")}
            </>
          ) : (
            <>
              <RefreshIcon />
              {t("settings.autoFetch")}
            </>
          )}
        </button>
        <button
          className="settings-btn settings-btn-secondary settings-btn-full"
          onClick={() => handleStreamTest()}
          disabled={streamTesting || !canTestConnection || !testModel}
        >
          {streamTesting ? (
            <>
              <span className="settings-spinner" />
              {t("settings.streamTesting")}
            </>
          ) : (
            t("settings.streamTest")
          )}
        </button>
      </div>

      {isCodexMode && catalogSource && (
        <div className="settings-help" style={{ marginTop: "12px" }}>
          {t(catalogSource.source === "cache" ? "settings.codexCatalogCache" : "settings.codexCatalogCli")}
          {catalogSource.fetchedAt ? ` (${catalogSource.fetchedAt})` : ""}{" "}
          {t("settings.codexCatalogEntitlement")}{" "}
          {t("settings.codexCatalogImported")}
        </div>
      )}
      {isCursorMode && catalogSource && (
        <div className="settings-help" style={{ marginTop: "12px" }}>
          {t("settings.cursorCatalogCli")}
        </div>
      )}
      {fetchError && (
        <div className="settings-error" style={{ marginTop: "12px" }}>
          <span className="settings-error-icon"><ErrorIcon /></span>
          {localizeDiagnostic(fetchError, locale)}
        </div>
      )}

      {candidateModels.length > 0 && (
        <div className="settings-field" style={{ marginTop: "16px" }}>
          <label className="settings-label">
            {t("settings.candidateModels")}
            <span className="settings-label-hint">({candidateModels.length})</span>
          </label>
          <div className="settings-candidate-actions">
            <button className="settings-btn settings-btn-secondary" onClick={handleSelectAllCandidates}>
              {candidateModels.every(m => m.selected) ? t("settings.unselectAllModels") : t("settings.selectAllModels")}
            </button>
            <button
              className="settings-btn settings-btn-secondary"
              onClick={handleTestCandidates}
              disabled={candidateModels.some(m => m.status === "testing") || !candidateModels.some(m => m.selected)}
            >
              {t("settings.testSelectedModels")}
            </button>
            {candidateModels.some(m => m.status === "testing") && (
              <button
                className="settings-btn settings-btn-secondary"
                onClick={handleStopCandidateTests}
              >
                {t("settings.streamTestStop")}
              </button>
            )}
            {!isCodexMode && !isCursorMode && <button
              className="settings-btn settings-btn-secondary"
              onClick={handleAddAvailableCandidates}
              disabled={!candidateModels.some(m => m.status === "ok")}
            >
              {t("settings.addAvailableModels")}
            </button>}
            {!isCodexMode && !isCursorMode && <button
              className="settings-btn settings-btn-primary"
              onClick={handleAddSelectedCandidates}
              disabled={!candidateModels.some(m => m.selected)}
            >
              {t("settings.addSelectedModels")}
            </button>}
          </div>
          <div className="settings-candidate-list">
            {candidateModels.map((m) => (
              <div key={m.id} className="settings-candidate-item">
                <label className="settings-candidate-check">
                  <input type="checkbox" checked={m.selected} onChange={() => handleToggleCandidate(m.id)} />
                </label>
                <div className="settings-model-info">
                  <span className="settings-model-id">{m.id}</span>
                  <span className="settings-model-name">
                    {m.provider || providerLabel}
                    {m.name && m.name !== m.id ? ` · ${m.name}` : ""}
                  </span>
                  {m.error && <span className="settings-model-error">{localizeDiagnostic(m.error, locale)}</span>}
                </div>
                <span className={`settings-model-status settings-model-status-${m.status}`}>
                  {candidateStatusLabel(m.status)}
                </span>
                <button
                  className="settings-model-remove"
                  onClick={() => handleTestCandidate(m.id)}
                  disabled={candidateModels.some(item => item.status === "testing")}
                >
                  {t("settings.testModel")}
                </button>
              </div>
            ))}
          </div>
        </div>
      )}

      {hasModels && (
        <div className="settings-field" style={{ marginTop: "16px" }}>
          <label className="settings-label">{t("settings.activeModel")}</label>
          <select
            className="settings-select"
            value={settings.selected_model}
            onChange={(e) => {
              const selected_model = e.target.value;
              const selected = settings.models.find((m) => m.id === selected_model);
              const options = uiReasoningEfforts(selected?.supported_reasoning_levels);
              const reasoning_effort = settings.reasoning_effort && !options.includes(settings.reasoning_effort)
                ? resolveReasoningEffort("", selected, settings.effective_reasoning_effort)
                : settings.reasoning_effort;
              setSettings({ ...settings, selected_model, reasoning_effort });
            }}
          >
            <option value="">{t("settings.selectModel")}</option>
            {settings.models?.map((m) => (
              <option key={`${m.provider || "unknown"}:${m.id}`} value={m.id}>
                {m.name || m.id} ({m.provider || "unknown"})
              </option>
            ))}
          </select>
        </div>
      )}

      {isCodexMode && hasModels && (() => {
        const selected = settings.models.find((m) => m.id === settings.selected_model);
        const options = uiReasoningEfforts(selected?.supported_reasoning_levels);
        const displayEffort = settings.reasoning_effort && options.includes(settings.reasoning_effort)
          ? settings.reasoning_effort
          : resolveReasoningEffort("", selected, settings.effective_reasoning_effort);
        const locked = selected?.supports_reasoning_effort_updates === false;
        const effortLabel = (effort: string) => {
          const key = REASONING_EFFORT_LABEL_KEYS[effort as keyof typeof REASONING_EFFORT_LABEL_KEYS];
          return key ? t(key) : effort;
        };
        return (
          <div className="settings-field" style={{ marginTop: "16px" }}>
            <label className="settings-label">{t("settings.reasoningEffort")}</label>
            <select
              className="settings-select"
              value={displayEffort}
              disabled={locked || options.length === 0}
              onChange={(e) => setSettings({ ...settings, reasoning_effort: e.target.value })}
            >
              {options.map((effort) => (
                <option key={effort} value={effort}>
                  {effortLabel(effort)}
                </option>
              ))}
            </select>
            <div className="settings-help">
              {locked ? t("settings.reasoningEffortLocked") : t("settings.reasoningEffortHelp")}
            </div>
          </div>
        );
      })()}

      <div className="settings-field" style={{ marginTop: "16px" }}>
        <label className="settings-label">
          {t("settings.configuredModels")}
          {hasModels && <span className="settings-label-hint">({settings.models.length})</span>}
        </label>
        {hasModels && (
          <button
            className="settings-btn settings-btn-secondary settings-btn-full"
            onClick={handleClearModels}
            style={{ marginBottom: "8px" }}
          >
            {t("settings.clearModels")}
          </button>
        )}
        {hasModels ? (
          <div className="settings-models-list">
            {settings.models?.map((m) => (
              <div key={`${m.provider || "unknown"}:${m.id}`} className="settings-model-item">
                <div className="settings-model-info">
                  <span className="settings-model-id">{m.id}</span>
                  {m.name && m.name !== m.id && <span className="settings-model-name">{m.name}</span>}
                  <span className="settings-model-provider">{m.provider || "unknown"}</span>
                  {isCodexMode && catalogSource && !candidateModels.some((candidate) => candidate.id === m.id) && (
                    <span className="settings-model-name">{t("settings.codexCatalogPreviouslySaved")}</span>
                  )}
                </div>
                <button
                  className="settings-model-remove settings-model-delete"
                  onClick={() => handleRemoveModel(m.id)}
                  title={t("settings.removeModel")}
                  aria-label={t("settings.removeModel")}
                >
                  <TrashIcon />
                </button>
              </div>
            ))}
          </div>
        ) : (
          <div className="settings-empty">
            <div className="settings-empty-icon"><ModelIcon /></div>
            <div>{t("settings.noModels")}</div>
            <div style={{ fontSize: "11px", marginTop: "4px" }}>{t("settings.noModelsHint")}</div>
          </div>
        )}
      </div>

      <button
        type="button"
        className="settings-advanced-toggle"
        onClick={() => setModelsAdvancedOpen((o) => !o)}
      >
        {t("settings.advanced")}
        <span>{modelsAdvancedOpen ? "−" : "+"}</span>
      </button>
      {modelsAdvancedOpen && (
        <div className="settings-advanced-body">
          <div className="settings-field">
            <label className="settings-label">{t("settings.addManually")}</label>
            <div className="settings-add-model">
              <input
                type="text"
                className="settings-input"
                value={newModelId}
                onChange={(e) => setNewModelId(e.target.value)}
                placeholder={t("settings.modelId")}
                onKeyDown={(e) => e.key === "Enter" && handleAddModel()}
              />
              <input
                type="text"
                className="settings-input"
                value={newModelName}
                onChange={(e) => setNewModelName(e.target.value)}
                placeholder={t("settings.displayName")}
                onKeyDown={(e) => e.key === "Enter" && handleAddModel()}
              />
              <button
                className="settings-btn settings-btn-secondary"
                onClick={handleAddModel}
                disabled={!newModelId.trim()}
                title={t("settings.addModel")}
              >
                <PlusIcon />
              </button>
            </div>
          </div>
        </div>
      )}

      <div style={{ marginTop: "20px" }}>{renderSaveBar()}</div>
    </div>
  );

  const renderSkillEditor = (target: SkillEditorTarget) => (
    <div className="settings-field">
      <button
        className="settings-btn settings-btn-secondary"
        style={{ marginBottom: "12px" }}
        onClick={() => setEditingSkill(null)}
        disabled={savingSkill}
      >
        {t("settings.closeEditor")}
      </button>
      <div className="settings-label">{target.name ?? t("settings.addSkill")}</div>
      <textarea
        className="settings-textarea"
        aria-label="SKILL.md"
        value={skillContent}
        onChange={(e) => setSkillContent(e.target.value)}
        readOnly={savingSkill}
      />
      <button className="settings-btn settings-btn-primary settings-btn-full" onClick={handleSaveSkill} disabled={savingSkill}>
        {savingSkill ? t("settings.saving") : t("settings.saveDoc")}
      </button>
    </div>
  );

  const renderSkillRow = (skill: SkillSummary) => (
    <div key={skill.name} className="settings-doc-row settings-skill-row">
      <div className="settings-skill-info">
        <div className="settings-doc-row-title">
          {skill.name}
          {!skill.valid && <span className="settings-skill-invalid">{t("settings.skillInvalid")}</span>}
        </div>
        {skill.description && <div className="settings-doc-row-meta">{skill.description}</div>}
        {skill.error && <div className="settings-doc-row-meta settings-skill-error">{localizeDiagnostic(skill.error, locale)}</div>}
      </div>
      <div className="settings-skill-actions">
        <label className="settings-skill-toggle">
          <input
            type="checkbox"
            checked={skill.enabled}
            disabled={!skill.valid}
            onChange={(e) => handleToggleSkill(skill.name, e.target.checked)}
          />
          {t("settings.skillEnabled")}
        </label>
        {/* The API rejects these names, so the folder can only be fixed on disk. */}
        {SKILL_NAME_RE.test(skill.name) && (
          <>
            <button className="settings-btn settings-btn-secondary" onClick={() => handleEditSkill(skill.name)}>
              {t("settings.editDoc")}
            </button>
            <button className="settings-btn settings-btn-secondary" onClick={() => handleDeleteSkill(skill.name)}>
              {t("ssh.delete")}
            </button>
          </>
        )}
      </div>
    </div>
  );

  const renderMcpEntries = (field: "env" | "headers", label: string) => {
    const entries = mcpForm[field];
    const setEntries = (next: McpEntry[]) => setMcpForm((form) => ({ ...form, [field]: next }));
    const updateEntry = (index: number, change: Partial<McpEntry>) =>
      setEntries(entries.map((entry, i) => (i === index ? { ...entry, ...change } : entry)));
    return (
      <div className="settings-field" role="group" aria-label={label}>
        <div className="settings-label">{label}</div>
        {entries.map((entry, index) => (
          <div key={index} className="settings-mcp-entry">
            {/* Renaming a stored entry would save its masked value as the new secret. */}
            <input
              type="text"
              className="settings-input"
              aria-label={t("settings.mcpEntryName")}
              placeholder={t("settings.mcpEntryName")}
              value={entry.key}
              readOnly={entry.masked !== undefined}
              onChange={(e) => updateEntry(index, { key: e.target.value.trim() })}
            />
            <input
              type="text"
              className="settings-input"
              aria-label={t("settings.mcpEntryValue")}
              placeholder={t("settings.mcpEntryValue")}
              autoComplete="off"
              spellCheck={false}
              value={entry.value}
              onChange={(e) => updateEntry(index, { value: e.target.value })}
              // Typing then replaces the whole mask instead of editing part of it.
              onFocus={(e) => {
                if (entry.value === entry.masked) e.target.select();
              }}
            />
            <button
              type="button"
              className="settings-model-remove settings-model-delete"
              title={t("settings.mcpRemoveEntry")}
              aria-label={`${t("settings.mcpRemoveEntry")} ${entry.key}`}
              onClick={() => setEntries(entries.filter((_, i) => i !== index))}
            >
              <TrashIcon />
            </button>
          </div>
        ))}
        <button
          type="button"
          className="settings-btn settings-btn-secondary"
          onClick={() => setEntries([...entries, { key: "", value: "" }])}
        >
          <PlusIcon />
          {t("settings.mcpAddEntry")}
        </button>
        {entries.some((entry) => entry.masked !== undefined) && (
          <div className="settings-help">{t("settings.mcpSecretHelp")}</div>
        )}
      </div>
    );
  };

  const renderMcpEditor = (target: McpEditorTarget) => {
    const isLocal = mcpForm.transport === "stdio";
    const updateForm = (change: Partial<McpForm>) => setMcpForm((form) => ({ ...form, ...change }));
    return (
      <fieldset className="settings-mcp-editor" disabled={mcpPending !== null}>
        <button
          className="settings-btn settings-btn-secondary"
          style={{ marginBottom: "12px" }}
          onClick={closeMcpEditor}
        >
          {t("settings.closeEditor")}
        </button>
        <div className="settings-doc-row-title" style={{ marginBottom: "12px" }}>
          {target.name ?? t("settings.addMcp")}
        </div>

        <div className="settings-mcp-input-switch" role="group" aria-label={t("settings.mcpInputMode")}>
          <button
            type="button"
            className={`settings-btn ${mcpInputMode === "form" ? "settings-btn-primary" : "settings-btn-secondary"}`}
            aria-pressed={mcpInputMode === "form"}
            onClick={() => switchMcpInputMode("form")}
          >
            {t("settings.mcpForm")}
          </button>
          <button
            type="button"
            className={`settings-btn ${mcpInputMode === "paste" ? "settings-btn-primary" : "settings-btn-secondary"}`}
            aria-pressed={mcpInputMode === "paste"}
            onClick={() => switchMcpInputMode("paste")}
          >
            {t("settings.mcpPaste")}
          </button>
        </div>

        {mcpInputMode === "paste" ? (
          <div className="settings-field">
            <label className="settings-label" htmlFor="mcp-paste">{t("settings.mcpPaste")}</label>
            <textarea
              id="mcp-paste"
              className="settings-textarea settings-mcp-textarea"
              value={mcpPasteText}
              onChange={(e) => setMcpPasteText(e.target.value)}
              placeholder={'{ "mcpServers": { ... } }'}
              spellCheck={false}
            />
            <div className="settings-help">
              {t(target.name === null ? "settings.mcpPasteHelp" : "settings.mcpPasteHelpEdit")}
            </div>
            <button
              className="settings-btn settings-btn-secondary"
              style={{ marginTop: "8px" }}
              onClick={handleParseMcp}
              disabled={!mcpPasteText.trim()}
            >
              {mcpPending === "parsing" && <span className="settings-spinner" />}
              {t("settings.mcpParse")}
            </button>
          </div>
        ) : (
          <>
            {target.name === null && (
              <div className="settings-field">
                <label className="settings-label" htmlFor="mcp-name">{t("settings.mcpName")}</label>
                <input
                  id="mcp-name"
                  type="text"
                  className="settings-input"
                  value={mcpForm.name}
                  onChange={(e) => updateForm({ name: e.target.value })}
                  placeholder="context7"
                />
                <div className="settings-help">{t("settings.mcpNameHelp")}</div>
              </div>
            )}

            <div className="settings-field">
              <label className="settings-label" htmlFor="mcp-transport">{t("settings.mcpTransport")}</label>
              <select
                id="mcp-transport"
                className="settings-select"
                value={mcpForm.transport}
                onChange={(e) => updateForm({ transport: e.target.value as McpTransport })}
              >
                <option value="stdio">{t("settings.mcpLocal")}</option>
                <option value="http">{t("settings.mcpRemote")}</option>
              </select>
            </div>

            {isLocal ? (
              <>
                <div className="settings-field">
                  <label className="settings-label" htmlFor="mcp-command">{t("settings.mcpCommand")}</label>
                  <input
                    id="mcp-command"
                    type="text"
                    className="settings-input"
                    value={mcpForm.command}
                    onChange={(e) => updateForm({ command: e.target.value })}
                    placeholder="npx"
                  />
                </div>
                <div className="settings-field">
                  <label className="settings-label" htmlFor="mcp-args">{t("settings.mcpArgs")}</label>
                  <textarea
                    id="mcp-args"
                    className="settings-textarea settings-mcp-textarea"
                    value={mcpForm.args.join("\n")}
                    onChange={(e) => updateForm({ args: e.target.value.split("\n") })}
                    spellCheck={false}
                  />
                </div>
                {renderMcpEntries("env", t("settings.mcpEnv"))}
              </>
            ) : (
              <>
                <div className="settings-field">
                  <label className="settings-label" htmlFor="mcp-url">{t("settings.mcpUrl")}</label>
                  <input
                    id="mcp-url"
                    type="text"
                    className="settings-input"
                    value={mcpForm.url}
                    onChange={(e) => updateForm({ url: e.target.value })}
                    placeholder="https://example.com/mcp"
                  />
                </div>
                {renderMcpEntries("headers", t("settings.mcpHeaders"))}
              </>
            )}

            <div className="settings-field settings-skill-actions">
              <label className="settings-skill-toggle">
                <input
                  type="checkbox"
                  checked={mcpForm.enabled}
                  onChange={(e) => updateForm({ enabled: e.target.checked })}
                />
                {t("settings.mcpEnabled")}
              </label>
              <label className="settings-skill-toggle">
                <input
                  type="checkbox"
                  checked={mcpForm.require_approval}
                  onChange={(e) => updateForm({ require_approval: e.target.checked })}
                />
                {t("settings.mcpRequireApproval")}
              </label>
            </div>
          </>
        )}

        {mcpFormError && (
          <div className="settings-error settings-mcp-error" role="alert">
            <span className="settings-error-icon"><ErrorIcon /></span>
            {localizeDiagnostic(mcpFormError, locale)}
          </div>
        )}
        {mcpInputMode === "form" && (
          <button className="settings-btn settings-btn-primary settings-btn-full" onClick={handleSaveMcp}>
            {mcpPending === "saving" && <span className="settings-spinner" />}
            {mcpPending === "saving" ? t("settings.saving") : t("settings.saveDoc")}
          </button>
        )}
        {mcpPending === "saving" && (
          <div className="settings-help" role="status">{t("settings.mcpConnectWait")}</div>
        )}
      </fieldset>
    );
  };

  const renderMcpLoginPanel = (name: string) => (
    <div className="settings-codex-auth-panel settings-mcp-login">
      <label className="settings-label" htmlFor="mcp-auth-url">{t("settings.mcpAuthUrl")}</label>
      <input
        id="mcp-auth-url"
        type="text"
        className="settings-input settings-codex-auth-url"
        value={mcpAuthUrl}
        readOnly
        onFocus={(e) => e.target.select()}
      />
      <div className="settings-help">{t("settings.mcpAuthUrlHelp")}</div>
      <div className="settings-codex-auth-actions">
        <button className="settings-btn settings-btn-primary" onClick={() => openAuthUrlInBrowser(mcpAuthUrl)}>
          {t("settings.codexOpenInBrowser")}
        </button>
        <button className="settings-btn settings-btn-secondary" onClick={() => handleCopyAuthUrl(mcpAuthUrl)}>
          {t("settings.codexCopyAuthUrl")}
        </button>
      </div>
      <label className="settings-label" htmlFor="mcp-callback" style={{ marginTop: "12px" }}>
        {t("settings.mcpCallback")}
      </label>
      <textarea
        id="mcp-callback"
        className="settings-textarea settings-mcp-textarea"
        value={mcpCallbackUrl}
        onChange={(e) => setMcpCallbackUrl(e.target.value)}
        readOnly={mcpCallbackSubmitting}
        spellCheck={false}
      />
      <div className="settings-help">{t("settings.mcpCallbackHelp")}</div>
      {mcpCallbackError && (
        <div className="settings-error settings-mcp-error" role="alert" style={{ marginTop: "8px" }}>
          {localizeDiagnostic(mcpCallbackError, locale)}
        </div>
      )}
      <div className="settings-codex-auth-actions">
        <button
          className="settings-btn settings-btn-primary"
          onClick={() => handleMcpCallbackSubmit(name)}
          disabled={mcpCallbackSubmitting || !mcpCallbackUrl.trim()}
        >
          {mcpCallbackSubmitting && <span className="settings-spinner" />}
          {mcpCallbackSubmitting ? t("settings.codexCallbackSubmitting") : t("settings.codexCallbackSubmit")}
        </button>
        <button
          className="settings-btn settings-btn-secondary"
          onClick={() => setMcpLoginName(null)}
          disabled={mcpCallbackSubmitting}
        >
          {t("ssh.cancel")}
        </button>
      </div>
    </div>
  );

  const renderMcpRow = (server: McpServerSummary) => {
    const loginOpen = mcpLoginName === server.name;
    const busy = mcpBusy.includes(server.name) || (loginOpen && mcpCallbackSubmitting);
    return (
      <div key={server.name} className="settings-doc-row settings-skill-row" aria-busy={busy}>
        <div className="settings-skill-info">
          <div className="settings-doc-row-title">
            {server.name}
            <span className={`settings-mcp-status settings-mcp-status-${server.status}`}>
              {t(MCP_STATUS_LABEL_KEYS[server.status])}
            </span>
          </div>
          <div className="settings-doc-row-meta">
            {t(server.transport === "stdio" ? "settings.mcpLocal" : "settings.mcpRemote")}
            {server.status === "connected"
              && ` · ${t("settings.mcpToolCount").replace("{count}", String(server.tool_count))}`}
          </div>
          {server.error && <div className="settings-doc-row-meta settings-skill-error">{localizeDiagnostic(server.error, locale)}</div>}
        </div>
        <div className="settings-skill-actions">
          {busy && <span className="settings-spinner" />}
          <label className="settings-skill-toggle">
            <input
              type="checkbox"
              checked={server.enabled}
              disabled={busy}
              onChange={(e) => handleToggleMcp(server.name, { enabled: e.target.checked })}
            />
            {t("settings.mcpEnabled")}
          </label>
          <label className="settings-skill-toggle">
            <input
              type="checkbox"
              checked={server.require_approval}
              disabled={busy}
              onChange={(e) => handleToggleMcp(server.name, { require_approval: e.target.checked })}
            />
            {t("settings.mcpRequireApproval")}
          </label>
          {server.status === "needs_login" && (
            <button
              className="settings-btn settings-btn-primary"
              onClick={() => handleMcpLogin(server.name)}
              disabled={busy}
            >
              {t("settings.mcpLogin")}
            </button>
          )}
          {server.oauth_logged_in && (
            <button
              className="settings-btn settings-btn-secondary"
              onClick={() => handleMcpLogout(server.name)}
              disabled={busy}
            >
              {t("settings.mcpLogout")}
            </button>
          )}
          <button
            className="settings-btn settings-btn-secondary"
            onClick={() => handleEditMcp(server.name)}
            disabled={busy}
          >
            {t("settings.editDoc")}
          </button>
          <button
            className="settings-btn settings-btn-secondary"
            onClick={() => handleDeleteMcp(server.name)}
            disabled={busy}
          >
            {t("ssh.delete")}
          </button>
        </div>
        {loginOpen && renderMcpLoginPanel(server.name)}
      </div>
    );
  };

  const renderMcpList = () => (
    <>
      <div className="settings-skills-header">
        <div>
          <div className="settings-doc-row-title">{t("settings.mcp")}</div>
          <div className="settings-help">{t("settings.mcpHelp")}</div>
        </div>
        <button className="settings-btn settings-btn-secondary" onClick={handleAddMcp}>
          {t("settings.addMcp")}
        </button>
      </div>
      {mcpStatus === "loading" && (
        <div className="settings-loading" role="status">
          <span className="settings-spinner" />
          {t("settings.fetching")}
        </div>
      )}
      {mcpStatus === "error" && (
        <div className="settings-error" role="alert">
          <span>
            {t("settings.mcpLoadFailed")}
            {mcpLoadError && ` (${localizeDiagnostic(mcpLoadError, locale)})`}
          </span>
          <button className="settings-btn settings-btn-secondary" onClick={handleRetryMcp}>
            {t("settings.mcpRetry")}
          </button>
        </div>
      )}
      {mcpStatus === "ready" && mcpServers.length === 0 && (
        <div className="settings-help">{t("settings.noMcp")}</div>
      )}
      {/* A failed reload keeps the last loaded rows below the error. */}
      {mcpServers.length > 0 && <div className="settings-doc-list">{mcpServers.map(renderMcpRow)}</div>}
    </>
  );

  const renderAgentBehaviorSection = () => (
    <div className="settings-section-body">
      {editingSkill ? (
        renderSkillEditor(editingSkill)
      ) : editingMcp ? (
        renderMcpEditor(editingMcp)
      ) : !editingDoc ? (
        <>
          <p className="settings-section-desc" style={{ padding: 0, marginBottom: "12px" }}>
            {t("settings.docListIntro")}
          </p>
          <div className="settings-doc-list">
            <div className="settings-doc-row">
              <div>
                <div className="settings-doc-row-title">{t("settings.agentsMd")}</div>
                <div className="settings-doc-row-meta">agents.md</div>
              </div>
              <button className="settings-btn settings-btn-secondary" onClick={() => handleEditDoc("agents")}>
                {t("settings.editDoc")}
              </button>
            </div>
            <div className="settings-doc-row">
              <div>
                <div className="settings-doc-row-title">{t("settings.memoryMd")}</div>
                <div className="settings-doc-row-meta">memory.md</div>
              </div>
              <button className="settings-btn settings-btn-secondary" onClick={() => handleEditDoc("memory")}>
                {t("settings.editDoc")}
              </button>
            </div>
          </div>
          <div className="settings-skills-header">
            <div>
              <div className="settings-doc-row-title">{t("settings.skills")}</div>
              <div className="settings-help">{t("settings.skillsHelp")}</div>
            </div>
            <button className="settings-btn settings-btn-secondary" onClick={handleAddSkill}>
              {t("settings.addSkill")}
            </button>
          </div>
          {skillsStatus === "error" && (
            <div className="settings-error" role="alert">
              <span>{t("settings.skillsLoadFailed")}</span>
              <button
                className="settings-btn settings-btn-secondary"
                onClick={handleRetrySkills}
                disabled={retryingSkills}
              >
                {t("settings.skillsRetry")}
              </button>
            </div>
          )}
          {skillsStatus === "ready" && skills.length === 0 && (
            <div className="settings-help">{t("settings.noSkills")}</div>
          )}
          {/* A failed reload keeps the last loaded rows below the error. */}
          {skills.length > 0 && <div className="settings-doc-list">{skills.map(renderSkillRow)}</div>}
          {renderMcpList()}
        </>
      ) : editingDoc === "agents" ? (
        <div className="settings-field">
          <button className="settings-btn settings-btn-secondary" style={{ marginBottom: "12px" }} onClick={() => setEditingDoc(null)}>
            {t("settings.closeEditor")}
          </button>
          <label className="settings-label">{t("settings.agentsMd")}</label>
          <textarea className="settings-textarea" value={agentsMd} onChange={(e) => setAgentsMd(e.target.value)} />
          <div className="settings-help">{t("settings.agentsMdHelp")}</div>
          <button className="settings-btn settings-btn-primary settings-btn-full" onClick={handleSaveAgentsMd} disabled={savingAgentsMd}>
            {savingAgentsMd ? t("settings.saving") : t("settings.saveDoc")}
          </button>
        </div>
      ) : (
        <div className="settings-field">
          <button className="settings-btn settings-btn-secondary" style={{ marginBottom: "12px" }} onClick={() => setEditingDoc(null)}>
            {t("settings.closeEditor")}
          </button>
          <label className="settings-label">{t("settings.memoryMd")}</label>
          <textarea className="settings-textarea" value={memoryMd} onChange={(e) => setMemoryMd(e.target.value)} />
          <div className="settings-help">{t("settings.memoryMdHelp")}</div>
          <button className="settings-btn settings-btn-primary settings-btn-full" onClick={handleSaveMemoryMd} disabled={savingMemoryMd}>
            {savingMemoryMd ? t("settings.saving") : t("settings.saveDoc")}
          </button>
        </div>
      )}
    </div>
  );

  const renderSecuritySection = () => (
    <div className="settings-section-body">
      <div className="settings-field">
        <label className="settings-label">{t("settings.agentApiToken")}</label>
        <div className="settings-help" style={{ marginBottom: "8px" }}>{t("settings.agentApiTokenHelp")}</div>
        <input
          type="text"
          className="settings-input"
          value={tokenEditing ? settings.agent_api_token : (settings.agent_api_token ? maskToken(settings.agent_api_token) : "")}
          readOnly={!tokenEditing}
          onChange={(e) => setSettings({ ...settings, agent_api_token: e.target.value })}
          placeholder="token..."
        />
        <div style={{ display: "flex", gap: "8px", marginTop: "8px", flexWrap: "wrap" }}>
          <button
            className="settings-btn settings-btn-secondary"
            onClick={() => setTokenEditing((v) => !v)}
            type="button"
          >
            {tokenEditing ? t("settings.doneEditingToken") : t("settings.editToken")}
          </button>
          <button className="settings-btn settings-btn-secondary" onClick={handleCopyToken} type="button" disabled={!settings.agent_api_token}>
            {t("settings.revealToken")}
          </button>
          <button className="settings-btn settings-btn-secondary" onClick={handleGenerateToken} type="button">
            {t("settings.agentApiTokenGenerate")}
          </button>
        </div>
        {tokenEditing && (
          <div className="settings-help" style={{ marginTop: "6px" }}>{t("settings.tokenManualEditHelp")}</div>
        )}
      </div>

      <div className="settings-field">
        <label className="settings-label">{t("settings.agentAccess")}</label>
        <div className="settings-help" style={{ marginBottom: "8px" }}>{t("settings.agentAccessDesc")}</div>
        <textarea
          className="settings-input"
          value={installPrompt}
          readOnly
          rows={2}
          onFocus={(e) => e.target.select()}
          style={{ resize: "none", fontFamily: "monospace" }}
        />
        <div style={{ display: "flex", gap: "8px", marginTop: "8px" }}>
          <button className="settings-btn settings-btn-primary" onClick={handleCopyInstallPrompt} style={{ flex: 1 }}>
            {t("settings.agentAccessCopy")}
          </button>
          <a
            className="settings-btn settings-btn-secondary"
            href={installGuideUrl}
            target="_blank"
            rel="noreferrer"
            style={{ flex: 1, textDecoration: "none", textAlign: "center" }}
          >
            {t("settings.agentAccessOpen")}
          </a>
        </div>
      </div>

      <div className="settings-field">
        <label className="settings-label">{t("settings.webAccessKey")}</label>
        <div className="settings-help" style={{ marginBottom: "8px" }}>{t("settings.webAccessKeyHelp")}</div>
        <div style={{ display: "flex", gap: "8px" }}>
          <input
            type="text"
            className="settings-input"
            value={settings.web_access_key}
            onChange={(e) => setSettings({ ...settings, web_access_key: e.target.value })}
            placeholder="key..."
            style={{ flex: 1 }}
          />
          <button className="settings-btn settings-btn-secondary" onClick={handleGenerateWebKey} type="button">
            {t("settings.agentApiTokenGenerate")}
          </button>
        </div>
      </div>

      <a
        className="settings-btn settings-btn-secondary settings-btn-full"
        href={`${getApiBaseUrl() || (typeof window !== "undefined" ? window.location.origin : "")}/api/settings/export`}
        download="winkterm-config.json"
        style={{ textDecoration: "none", textAlign: "center", display: "block", marginTop: "8px" }}
      >
        {t("settings.exportConfig")}
      </a>
      <div className="settings-help" style={{ marginTop: "6px" }}>{t("settings.exportConfigHelp")}</div>

      <div style={{ marginTop: "20px" }}>{renderSaveBar()}</div>
    </div>
  );

  const renderAppearanceSection = () => (
    <div className="settings-section-body">
      <div className="settings-field">
        <label className="settings-label">{t("settings.language")}</label>
        <select
          className="settings-select"
          value={preference}
          onChange={(e) => {
            const lang = e.target.value;
            if (!isLocalePreference(lang)) return;
            setLocale(lang);
            axios.post("/api/settings", { language: lang }).catch(() => {});
          }}
        >
          <option value="system">{t("settings.themeSystem")}</option>
          <option value="zh">{locale === "zh-TW" ? "簡體中文" : "简体中文"}</option>
          <option value="zh-TW">繁體中文</option>
          <option value="en">English</option>
          <option value="fr">Français</option>
        </select>
      </div>
      <div className="settings-field">
        <label className="settings-label">{t("settings.theme")}</label>
        <select
          className="settings-select"
          value={themeMode}
          onChange={(e) => {
            const mode = e.target.value as "system" | "dark" | "light";
            setThemeMode(mode);
            setSettings((prev) => ({ ...prev, theme: mode }));
            axios.post("/api/settings", { theme: mode }).catch(() => {});
          }}
        >
          <option value="system">{t("settings.themeSystem")}</option>
          <option value="dark">{t("settings.themeDark")}</option>
          <option value="light">{t("settings.themeLight")}</option>
        </select>
      </div>
      <div className="settings-field visual-preferences">
        <label className="visual-switch-row">
          <input type="checkbox" role="switch" checked={visual.mode === "modern"} onChange={e => visual.setMode(e.target.checked ? "modern" : "classic")} />
          <span>{t("settings.modernVisualStyle")}</span>
        </label>
        <div className="settings-help">{t("settings.modernVisualStyleHelp")}</div>
        {visual.mode === "modern" && <>
          <label className="visual-switch-row">
            <input type="checkbox" role="switch" checked={visual.animations} onChange={e => visual.setAnimations(e.target.checked)} />
            <span>{t("settings.visualAnimations")}</span>
          </label>
          <VisualWavePreview />
        </>}
      </div>
      <TerminalFontSettings />
    </div>
  );

  const renderAboutSection = () => (
    <div className="settings-section-body">
      <div className="settings-field">
        <label className="settings-label">{t("settings.version")}</label>
        <div className="settings-update-row">
          <span className="settings-version">{updateInfo?.current_version || "0.4.0"}</span>
          <button className="settings-btn settings-btn-secondary" onClick={handleCheckUpdate} disabled={checkingUpdate}>
            {checkingUpdate ? (
              <>
                <span className="settings-spinner" />
                {t("settings.checkingUpdate")}
              </>
            ) : (
              <>
                <RefreshIcon />
                {t("settings.checkUpdate")}
              </>
            )}
          </button>
        </div>
        {updateInfo && (
          <div className={updateInfo.update_available ? "settings-update-available" : "settings-help"}>
            {updateInfo.error ? (
              localizeDiagnostic(updateInfo.error, locale)
            ) : updateInfo.update_available ? (
              <>
                {t("settings.updateAvailable")} {updateInfo.latest_version}
                <ul className="settings-update-notes">
                  {summarizeReleaseNotes(updateInfo.release_notes).map((line) => (
                    <li key={line}>{line.replace(/^- /, "")}</li>
                  ))}
                </ul>
                {installingUpdate && (
                  <div className="settings-update-progress">
                    <div>
                      <span>{updateJob?.progress || 0}%</span>
                      <span>{updateJob?.status || "downloading"}</span>
                    </div>
                    <progress max={100} value={updateJob?.progress || 0} />
                    <div>
                      <span>
                        {formatBytes(updateJob?.downloaded || 0)} / {formatBytes(updateJob?.total || updateInfo.asset_size || 0)}
                      </span>
                      <span>{formatBytes(updateJob?.speed || 0)}/s</span>
                    </div>
                  </div>
                )}
                {updateJob?.error && (
                  <div className="settings-error" style={{ marginTop: "8px" }}>
                    <span className="settings-error-icon"><ErrorIcon /></span>
                    {localizeDiagnostic(updateJob.error, locale)}
                  </div>
                )}
                {isDesktop ? (
                  <button
                    className="settings-btn settings-btn-primary settings-btn-full"
                    onClick={handleInstallUpdate}
                    disabled={installingUpdate}
                    style={{ marginTop: "8px" }}
                  >
                    {installingUpdate ? (
                      <>
                        <span className="settings-spinner" />
                        {t("settings.downloadingUpdate")}
                      </>
                    ) : (
                      t("settings.installUpdate")
                    )}
                  </button>
                ) : (
                  <button
                    className="settings-btn settings-btn-primary settings-btn-full"
                    onClick={() => window.open(updateInfo.release_url, "_blank", "noopener,noreferrer")}
                    style={{ marginTop: "8px" }}
                  >
                    {t("settings.viewRelease")}
                  </button>
                )}
                <button
                  className="settings-btn settings-btn-secondary settings-btn-full"
                  onClick={handleSkipUpdate}
                  style={{ marginTop: "8px" }}
                >
                  {t("settings.skipUpdateVersion")}
                </button>
              </>
            ) : (
              t("settings.noUpdate")
            )}
          </div>
        )}
      </div>
      <a
        className="settings-btn settings-btn-secondary settings-btn-full"
        href={GITHUB_REPO_URL}
        target="_blank"
        rel="noreferrer"
        style={{ textDecoration: "none", textAlign: "center", display: "block" }}
      >
        {t("settings.githubProject")}
      </a>
      <div className="settings-help" style={{ marginTop: "6px" }}>{t("settings.githubProjectHelp")}</div>
    </div>
  );

  const renderActiveSection = () => {
    switch (activeSection) {
      case "ai-setup": return renderAiSetupSection();
      case "models": return renderModelsSection();
      case "agent-behavior": return renderAgentBehaviorSection();
      case "security": return renderSecuritySection();
      case "appearance": return renderAppearanceSection();
      case "about": return renderAboutSection();
      default: return null;
    }
  };

  const NavIcon = ({ section }: { section: SettingsSectionId }) => {
    if (section === "ai-setup") return <ApiIcon />;
    if (section === "models") return <ModelIcon />;
    return <SettingsIcon />;
  };

  return (
    <div className="settings-panel">
      <div className="settings-header">
        <span className="settings-header-icon"><SettingsIcon /></span>
        <span className="settings-header-title">{t("settings.title")}</span>
      </div>

      <div className="settings-mobile-tabs">
        {SECTION_IDS.map((id) => (
          <button
            key={id}
            type="button"
            className={`settings-mobile-tab ${activeSection === id ? "active" : ""}`}
            onClick={() => setActiveSection(id)}
          >
            {sectionTitle(id)}
          </button>
        ))}
      </div>

      <div className="settings-shell">
        <nav className="settings-nav" aria-label={t("settings.title")}>
          {SECTION_IDS.map((id) => (
            <button
              key={id}
              type="button"
              className={`settings-nav-item ${activeSection === id ? "active" : ""}`}
              onClick={() => setActiveSection(id)}
            >
              <NavIcon section={id} />
              {sectionTitle(id)}
            </button>
          ))}
        </nav>

        <div className="settings-section-panel">
          <h2 className="settings-section-title">{sectionTitle(activeSection)}</h2>
          {renderActiveSection()}
        </div>
      </div>
    </div>
  );
}
