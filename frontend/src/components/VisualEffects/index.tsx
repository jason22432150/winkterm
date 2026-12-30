"use client";
import { Component, lazy, Suspense, type ReactNode } from "react";
import { useVisualMode } from "@/lib/visualMode";
import type { EffectKind } from "./ModernEffects";

const DynamicAdornment = lazy(() => import("./ModernEffects").then(m => ({ default: m.ModernAdornment })));
const DynamicWave = lazy(() => import("./ModernEffects").then(m => ({ default: m.ModernWavePreview })));

class DecorativeBoundary extends Component<{ children: ReactNode; fallback?: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  render() { return this.state.failed ? (this.props.fallback ?? null) : this.props.children; }
}

export function VisualAdornment({ fallback = null, ...props }: { kind: EffectKind; busy?: boolean; provider?: string; fallback?: ReactNode }) {
  const { active } = useVisualMode();
  if (!active) return fallback;
  return <DecorativeBoundary fallback={fallback}><Suspense fallback={fallback}><DynamicAdornment {...props} /></Suspense></DecorativeBoundary>;
}
export function VisualWavePreview() {
  const { active } = useVisualMode();
  if (!active) return null;
  return <DecorativeBoundary><Suspense fallback={null}><DynamicWave /></Suspense></DecorativeBoundary>;
}
