export interface CatalogModel {
  id: string;
  name: string;
  provider?: string;
  default_reasoning_level?: string;
  supported_reasoning_levels?: string[];
  supports_reasoning_effort_updates?: boolean;
  multi_agent_reasoning_effort?: string;
}

export const FALLBACK_REASONING_EFFORTS = ["low", "medium", "high"] as const;
export type ReasoningEffort = string;

// Identifier syntax is not a statement of account entitlement.
export const isCodexModelId = (id: string) => typeof id === "string" && /^gpt-[0-9][a-z0-9.-]{0,79}$/.test(id.trim());

const REASONING_META_KEYS = [
  "default_reasoning_level",
  "supported_reasoning_levels",
  "supports_reasoning_effort_updates",
  "multi_agent_reasoning_effort",
] as const;

export function mergeDiscoveredCodexModels(existing: CatalogModel[], discovered: CatalogModel[]): CatalogModel[] {
  const result = new Map<string, CatalogModel>();
  for (const model of existing) {
    if (isCodexModelId(model.id) && !result.has(model.id)) result.set(model.id, { ...model });
  }
  for (const model of discovered) {
    if (!isCodexModelId(model.id)) continue;
    const current = result.get(model.id);
    if (!current) {
      result.set(model.id, { ...model });
      continue;
    }
    // Keep the saved display name, but refresh catalog reasoning metadata.
    const next = { ...current };
    for (const key of REASONING_META_KEYS) {
      if (model[key] !== undefined) {
        (next as Record<string, unknown>)[key] = model[key];
      }
    }
    result.set(model.id, next);
  }
  return [...result.values()];
}

export function uiReasoningEfforts(supported?: string[]): ReasoningEffort[] {
  if (!supported?.length) return [...FALLBACK_REASONING_EFFORTS];
  const efforts: string[] = [];
  for (const effort of supported) {
    if (effort && !efforts.includes(effort)) efforts.push(effort);
  }
  return efforts.length ? efforts : [...FALLBACK_REASONING_EFFORTS];
}

export function resolveReasoningEffort(
  saved: string,
  model?: CatalogModel,
  localEffort = "",
): ReasoningEffort {
  const options = uiReasoningEfforts(model?.supported_reasoning_levels);
  const allowed = options.length ? options : [...FALLBACK_REASONING_EFFORTS];
  if (saved && allowed.includes(saved)) return saved;
  if (saved) {
    const fallback = model?.default_reasoning_level;
    if (fallback && allowed.includes(fallback)) return fallback;
    return allowed.includes("medium") ? "medium" : allowed[0];
  }
  if (localEffort && allowed.includes(localEffort)) return localEffort;
  const fallback = model?.default_reasoning_level;
  if (fallback && allowed.includes(fallback)) return fallback;
  return allowed.includes("medium") ? "medium" : allowed[0];
}

export const REASONING_EFFORT_LABEL_KEYS = {
  none: "settings.reasoning.none",
  minimal: "settings.reasoning.minimal",
  low: "settings.reasoning.low",
  medium: "settings.reasoning.medium",
  high: "settings.reasoning.high",
  xhigh: "settings.reasoning.xhigh",
  max: "settings.reasoning.max",
  ultra: "settings.reasoning.ultra",
  persistent: "settings.reasoning.persistent",
} as const;

export function canDiscoverModels(format: string, baseUrl: string, apiKey: string): boolean {
  if (format === "codex" || format === "cursor") return true;
  if (!baseUrl.trim()) return false;
  if (apiKey.trim()) return true;
  if (format !== "openai") return false;
  try {
    const url = new URL(baseUrl);
    return ["http:", "https:"].includes(url.protocol) && !url.username && !url.password &&
      ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  } catch { return false; }
}
