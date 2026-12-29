"use client";

import { createContext, useContext, useEffect, useRef, useState, ReactNode, useCallback } from "react";
import axios from "./axios";
import { DEFAULT_TERMINAL_FONT, normalizeFontPreferences, TerminalFontPreferences } from "./terminalFonts";

const STORAGE = "winkterm-terminal-font";
const FontContext = createContext({ preferences: DEFAULT_TERMINAL_FONT, updateFont: async (_font: TerminalFontPreferences) => {} });

export function TerminalFontProvider({ children }: { children: ReactNode }) {
  const [preferences, setPreferences] = useState(DEFAULT_TERMINAL_FONT);
  const touched = useRef(false);
  const saveQueue = useRef(Promise.resolve());
  useEffect(() => {
    let active = true;
    try {
      const raw = localStorage.getItem(STORAGE);
      if (raw) {
        setPreferences(normalizeFontPreferences(JSON.parse(raw)));
        return;
      }
    } catch { /* The backend preference is the fallback on a fresh desktop origin. */ }
    axios.get("/api/settings").then(({ data }) => {
      if (!active || touched.current) return;
      const value = normalizeFontPreferences({family: data.terminal_font_family, size: data.terminal_font_size});
      setPreferences(value);
    }).catch(() => {});
    return () => { active = false; };
  }, []);

  const updateFont = useCallback((font: TerminalFontPreferences) => {
    const value = normalizeFontPreferences(font);
    touched.current = true;
    setPreferences(value);
    try { localStorage.setItem(STORAGE, JSON.stringify(value)); } catch { /* Backend persists across desktop ports. */ }
    // Serialize rapid changes so an older save cannot overwrite a newer preference.
    const save = saveQueue.current.catch(() => {}).then(async () => {
      await axios.post("/api/settings", {terminal_font_family: value.family, terminal_font_size: value.size});
    });
    saveQueue.current = save;
    return save;
  }, []);
  return <FontContext.Provider value={{preferences, updateFont}}>{children}</FontContext.Provider>;
}

export const useTerminalFont = () => useContext(FontContext);
