import { useEffect, useState } from "react";

export const TERMINAL_PREF_KEY = "winkterm-rust-terminal-appearance";
const EVENT = "winkterm-rust-terminal-appearance-changed";
export const fonts = {
  default: "'Cascadia Code', 'Fira Code', 'JetBrains Mono', Consolas, monospace",
  monospace: "monospace",
  jetbrains: "'JetBrains Mono', monospace",
  firacode: "'Fira Code', monospace",
  menlo: "Menlo, monospace",
} as const;
export type Appearance = {
  font: keyof typeof fonts;
  fontSize: number | null;
  lineHeight: number | null;
  cursorStyle: "bar" | "block" | "underline";
  cursorBlink: boolean;
  scrollback: number;
  copyOnSelection: boolean;
  copyShortcut: "selection" | "terminal";
  confirmMultilinePaste: boolean;
};
export const defaultAppearance: Appearance = {
  font: "default", fontSize: null, lineHeight: null, cursorStyle: "bar", cursorBlink: true, scrollback: 5000, copyOnSelection: false, copyShortcut: "selection", confirmMultilinePaste: true,
};
export function normalizeAppearance(input: unknown): Appearance {
  const p = input && typeof input === "object" ? input as Partial<Appearance> : {};
  return {
    font: typeof p.font === "string" && Object.prototype.hasOwnProperty.call(fonts, p.font) ? p.font : "default",
    fontSize: typeof p.fontSize === "number" && Number.isInteger(p.fontSize) && p.fontSize >= 10 && p.fontSize <= 24 ? p.fontSize : null,
    lineHeight: typeof p.lineHeight === "number" && Number.isFinite(p.lineHeight) && p.lineHeight >= 1 && p.lineHeight <= 1.8 ? p.lineHeight : null,
    cursorStyle: p.cursorStyle === "block" || p.cursorStyle === "underline" ? p.cursorStyle : "bar",
    cursorBlink: typeof p.cursorBlink === "boolean" ? p.cursorBlink : true,
    copyOnSelection: p.copyOnSelection === true,
    copyShortcut: p.copyShortcut === "terminal" ? "terminal" : "selection",
    confirmMultilinePaste: p.confirmMultilinePaste !== false,
    scrollback: typeof p.scrollback === "number" && [1000, 5000, 10000, 20000].includes(p.scrollback) ? p.scrollback : 5000,
  };
}
export function readAppearance(): Appearance {
  try { return normalizeAppearance(JSON.parse(localStorage.getItem(TERMINAL_PREF_KEY) || "null")); }
  catch { return { ...defaultAppearance }; }
}
export function saveAppearance(value: Appearance) {
  localStorage.setItem(TERMINAL_PREF_KEY, JSON.stringify(normalizeAppearance(value)));
  window.dispatchEvent(new Event(EVENT));
}
export function useRustAppearance(enabled: boolean) {
  const [value, setValue] = useState(defaultAppearance);
  useEffect(() => {
    if (!enabled) return;
    const refresh = () => setValue(readAppearance());
    const storage = (event: StorageEvent) => {
      if (event.key === TERMINAL_PREF_KEY || event.key === null) refresh();
    };
    refresh();
    window.addEventListener(EVENT, refresh);
    window.addEventListener("storage", storage);
    return () => {
      window.removeEventListener(EVENT, refresh);
      window.removeEventListener("storage", storage);
    };
  }, [enabled]);
  return enabled ? value : defaultAppearance;
}
