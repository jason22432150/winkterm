"use client";

import { useBackendEngine } from "@/lib/backendEngine";
import SettingsPanel from "@/components/SettingsPanel";
import RustAISettings from "./index";

export default function BackendSettings({localSetup=0}:{localSetup?:number}) {
  const { engine } = useBackendEngine();
  return engine === "python" ? <SettingsPanel /> : <RustAISettings localSetup={localSetup}/>;
}
