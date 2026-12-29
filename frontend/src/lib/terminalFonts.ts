export interface TerminalFontPreferences {
  family: string;
  size: number;
}

export const DEFAULT_TERMINAL_FONT: TerminalFontPreferences = { family: "", size: 0 };
const NERD_FONTS = ["MesloLGS NF", "FiraCode Nerd Font Mono", "JetBrainsMono Nerd Font Mono", "CaskaydiaCove Nerd Font Mono", "MartianMono Nerd Font Mono", "Hack Nerd Font Mono", "SauceCodePro Nerd Font Mono", "Iosevka Nerd Font Mono", "FiraCode Nerd Font", "JetBrainsMono Nerd Font", "CaskaydiaCove Nerd Font", "MartianMono Nerd Font"];
const TEXT_FONTS = ["Cascadia Code", "Fira Code", "JetBrains Mono", "SF Mono", "Menlo", "Consolas", "DejaVu Sans Mono", "Monaco", "Courier New"];
const GLYPH_FONTS = ["Symbols Nerd Font Mono", "PingFang TC", "Microsoft JhengHei", "Noto Sans Mono CJK TC", "Noto Sans CJK TC"];

export function normalizeFontFamily(value: unknown): string {
  if (typeof value !== "string" || /[\u0000-\u001f\u007f]/.test(value)) return "";
  return value.trim().slice(0, 128);
}

export function normalizeFontPreferences(value: { family?: unknown; size?: unknown } | null): TerminalFontPreferences {
  const size = typeof value?.size === "number" && Number.isFinite(value.size) && value.size !== 0
    ? Math.max(10, Math.min(28, Math.round(value.size))) : 0;
  return { family: normalizeFontFamily(value?.family), size };
}

function quoteFamily(family: string): string {
  return `"${family.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}

export function terminalFontStack(selected: string): string {
  const family = normalizeFontFamily(selected);
  // Preserve private-use prompt icons even with an ordinary selected font.
  return [...new Set([family, ...NERD_FONTS, ...TEXT_FONTS, ...GLYPH_FONTS].filter(Boolean))].map(quoteFamily).concat("monospace").join(", ");
}

export function terminalFontSize(size: number, compact: boolean): number {
  return normalizeFontPreferences({ size }).size || (compact ? 11 : 14);
}

export function fontChoices(installed: string[], selected: string): string[] {
  const found = [...new Set(installed.map(normalizeFontFamily).filter(Boolean))];
  const recommended = [...NERD_FONTS, ...TEXT_FONTS];
  const options = found.length ? [...recommended.filter(f => found.includes(f)), ...found.sort((a,b) => a.localeCompare(b))] : recommended;
  return [...new Set([...options, normalizeFontFamily(selected)].filter(Boolean))];
}
