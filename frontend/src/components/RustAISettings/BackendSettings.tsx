"use client";

import { useEffect, useState } from "react";
import axios from "@/lib/axios";
import { getApiBaseUrl } from "@/lib/config";
import { chatApiOrigin, chatEngine, type ChatEngine } from "@/lib/chatTransport";
import SettingsPanel from "@/components/SettingsPanel";
import RustAISettings from "./index";

export default function BackendSettings() {
  const [engine, setEngine] = useState<ChatEngine>("unknown");
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const abort = new AbortController();
    const detect = async () => {
      try {
        const origin = chatApiOrigin(window.location.href, getApiBaseUrl(), axios.defaults.baseURL || "");
        const result = await axios.get("/health", { signal: abort.signal });
        if (origin !== chatApiOrigin(window.location.href, getApiBaseUrl(), axios.defaults.baseURL || "")) throw new Error();
        if (!abort.signal.aborted) setEngine(chatEngine(result.data));
      } catch {
        if (!abort.signal.aborted) setFailed(true);
      }
    };
    void detect();
    return () => abort.abort();
  }, []);
  if (engine === "python") return <SettingsPanel />;
  if (engine === "rust") return <RustAISettings />;
  return <div className="settings-panel"><p role="status">{failed ? "Backend unavailable / 無法辨識後端，請重新開啟設定。" : "Detecting backend / 正在辨識後端…"}</p></div>;
}
