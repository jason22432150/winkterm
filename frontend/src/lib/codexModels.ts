interface CatalogModel {
  id: string;
  name: string;
  provider?: string;
}

// Identifier syntax is not a statement of account entitlement.
export const isCodexModelId = (id: string) => typeof id === "string" && /^gpt-[0-9][a-z0-9.-]{0,79}$/.test(id.trim());

export function mergeDiscoveredCodexModels(existing: CatalogModel[], discovered: CatalogModel[]): CatalogModel[] {
  const result = new Map<string, CatalogModel>();
  for (const model of [...existing, ...discovered]) {
    if (isCodexModelId(model.id) && !result.has(model.id)) result.set(model.id, model);
  }
  return [...result.values()];
}

export function canDiscoverModels(format: string, baseUrl: string, apiKey: string): boolean {
  if (format === "codex") return true;
  if (!baseUrl.trim()) return false;
  if (apiKey.trim()) return true;
  if (format !== "openai") return false;
  try {
    const url = new URL(baseUrl);
    return ["http:", "https:"].includes(url.protocol) && !url.username && !url.password &&
      ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  } catch { return false; }
}
