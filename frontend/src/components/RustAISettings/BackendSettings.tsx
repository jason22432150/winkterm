"use client";

import { useBackendEngine } from "@/lib/backendEngine";
import SettingsPanel from "@/components/SettingsPanel";
import RustAISettings from "./index";

export default function BackendSettings() {
  const { engine } = useBackendEngine();
  return engine === "python" ? <SettingsPanel /> : <RustAISettings />;
}
