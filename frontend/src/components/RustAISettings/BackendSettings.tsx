"use client";

import { useBackendEngine } from "@/lib/backendEngine";
import SettingsPanel from "@/components/SettingsPanel";
import RustAISettings from "./index";

export default function BackendSettings({localSetup=0,modelSetup=0}:{localSetup?:number;modelSetup?:number}) {
  const { engine } = useBackendEngine();
  return engine === "python" ? <SettingsPanel /> : <RustAISettings localSetup={localSetup} modelSetup={modelSetup}/>;
}
