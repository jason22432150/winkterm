export type VisualMode = "classic" | "modern";
type PreferenceStorage = Pick<Storage, "getItem" | "setItem">;
export const VISUAL_MODE_KEY = "winkterm-visual-mode";
export const VISUAL_ANIMATIONS_KEY = "winkterm-visual-animations";

export function normalizeVisualMode(value: unknown): VisualMode {
  return value === "modern" ? "modern" : "classic";
}
export function readVisualMode(storage: PreferenceStorage): VisualMode {
  try { return normalizeVisualMode(storage.getItem(VISUAL_MODE_KEY)); }
  catch { return "classic"; }
}
export function writeVisualMode(storage: PreferenceStorage, mode: VisualMode): void {
  try { storage.setItem(VISUAL_MODE_KEY, mode); } catch { /* private browser */ }
}
export function readAnimations(storage: PreferenceStorage): boolean {
  try { return storage.getItem(VISUAL_ANIMATIONS_KEY) !== "off"; }
  catch { return true; }
}
export function writeAnimations(storage: PreferenceStorage, enabled: boolean): void {
  try { storage.setItem(VISUAL_ANIMATIONS_KEY, enabled ? "on" : "off"); } catch { /* private browser */ }
}
export function effectsEnabled(mode: VisualMode, enabled: boolean, visible: boolean, reducedMotion: boolean): boolean {
  return mode === "modern" && enabled && visible && !reducedMotion;
}
