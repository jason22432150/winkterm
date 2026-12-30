"use client";
import { createContext, useContext, useEffect, useState, useCallback, type ReactNode } from "react";
import { effectsEnabled, readVisualMode, writeVisualMode, readAnimations, writeAnimations, type VisualMode } from "./visualPreferences";

type VisualContext = {
  mode: VisualMode; setMode: (value: VisualMode) => void;
  animations: boolean; setAnimations: (value: boolean) => void; active: boolean;
};
const Context = createContext<VisualContext>({ mode: "classic", setMode: () => {}, animations: true, setAnimations: () => {}, active: false });
export const useVisualMode = () => useContext(Context);

export function VisualModeProvider({ children }: { children: ReactNode }) {
  const [mode, setModeState] = useState<VisualMode>("classic");
  const [animations, setAnimationsState] = useState(true);
  const [visible, setVisible] = useState(false);
  const [reduced, setReduced] = useState(true);
  const setMode = useCallback((value: VisualMode) => {
    setModeState(value);
    document.documentElement.dataset.visualMode = value;
    try { writeVisualMode(window.localStorage, value); } catch { /* unavailable storage */ }
  }, []);
  const setAnimations = useCallback((value: boolean) => {
    setAnimationsState(value);
    try { writeAnimations(window.localStorage, value); } catch { /* unavailable storage */ }
  }, []);
  useEffect(() => {
    try {
      const saved = readVisualMode(window.localStorage);
      setModeState(saved);
      document.documentElement.dataset.visualMode = saved;
      setAnimationsState(readAnimations(window.localStorage));
    } catch { document.documentElement.dataset.visualMode = "classic"; }
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const sync = () => {
      setVisible(!document.hidden);
      setReduced(mq.matches);
    };
    sync();
    document.addEventListener("visibilitychange", sync);
    if (mq.addEventListener) mq.addEventListener("change", sync);
    else mq.addListener(sync);
    return () => {
      document.removeEventListener("visibilitychange", sync);
      if (mq.removeEventListener) mq.removeEventListener("change", sync);
      else mq.removeListener(sync);
    };
  }, []);
  return <Context.Provider value={{ mode, setMode, animations, setAnimations, active: effectsEnabled(mode, animations, visible, reduced) }}>{children}</Context.Provider>;
}
