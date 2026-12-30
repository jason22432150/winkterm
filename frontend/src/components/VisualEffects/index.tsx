"use client";
import { Component, lazy, Suspense, type ReactNode } from "react";
import { useVisualMode } from "@/lib/visualMode";
import type { EffectKind } from "./ModernEffects";

const DynamicAdornment = lazy(() => import("./ModernEffects").then(m => ({ default: m.ModernAdornment })));
const DynamicWave = lazy(() => import("./ModernEffects").then(m => ({ default: m.ModernWavePreview })));
const DynamicComposerBeam = lazy(() => import("./ModernEffects").then(m => ({ default: m.ModernComposerBeam })));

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
/** Wrap the composer so idle Pulse Outside and working Rotate can decorate the input. */
export function VisualComposerBeam({ children, active }: { children: ReactNode; active: boolean }) {
  const { active: visual } = useVisualMode();
  if (!visual) return children;
  // Keep the inset wrapper during lazy load so the input does not jump.
  const frame = <div className="ai-composer-beam">{children}</div>;
  return <DecorativeBoundary fallback={frame}><Suspense fallback={frame}><DynamicComposerBeam active={active}>{children}</DynamicComposerBeam></Suspense></DecorativeBoundary>;
}
