"use client";
import { useRef, type ReactNode } from "react";
import { MetalFx } from "metal-fx";
import { BorderBeam } from "border-beam";
import { ThinkingOrb } from "thinking-orbs";
import { DistortionWave, type DistortionWaveHandle } from "distortion-waves";
import { VoiceRing } from "voice-ring";
import { useTheme } from "@/lib/theme";
import { useI18n } from "@/lib/i18n";

export type EffectKind = "metal" | "beam" | "orb" | "avatar";

export function ModernAdornment({ kind, busy = false }: { kind: EffectKind; busy?: boolean; provider?: string }) {
  const { resolvedTheme } = useTheme();
  if (kind === "metal") return <div aria-hidden="true" className="visual-metal-layer"><MetalFx preset="chromatic" variant="circle" strength={0.78} theme={resolvedTheme} innerShadow><span className="visual-metal-shape" /></MetalFx></div>;
  if (kind === "beam") return <div aria-hidden="true" className="visual-beam-layer"><BorderBeam size="md" strength={0.55} active theme={resolvedTheme} colorVariant="colorful" borderRadius={12}><div className="visual-beam-shape" /></BorderBeam></div>;
  if (kind === "orb") return <span aria-hidden="true" className="visual-orb"><ThinkingOrb state="working" size={20} color="#9aaaf5" theme={resolvedTheme} /></span>;
  // Decorative presence orb: follow chat busy state, never open the microphone.
  // At 30px the library's default waiting pace (calm 0.4) reads as frozen, so keep idle drifting.
  return <span aria-hidden="true" className="visual-avatar"><VoiceRing size={30} state={busy ? "processing" : "idle"} hoverBend theme={resolvedTheme} calm={1} idle={0.32} speed={1.35} /></span>;
}

/** Idle uses Pulse Outside; streaming switches the same beam to Rotate Large. */
export function ModernComposerBeam({ children, active }: { children: ReactNode; active: boolean }) {
  const { resolvedTheme } = useTheme();
  return (
    <BorderBeam
      className="ai-composer-beam"
      size={active ? "md" : "pulse-outside"}
      look="dither"
      active
      theme={resolvedTheme}
      colorVariant="colorful"
      borderRadius={20}
    >
      {children}
    </BorderBeam>
  );
}

/** Only this synthetic preview tile can be touched by the wave. No chat, terminal or credentials. */
export function ModernWavePreview() {
  const { t } = useI18n();
  const wave = useRef<DistortionWaveHandle>(null);
  const source = useRef<HTMLButtonElement>(null);
  return <DistortionWave ref={wave} type="horizontal" source={source} palette="ocean" capture={false} live={false} prewarm={false} resolution={1} reducedMotion="system" className="visual-wave-preview"
    overlay={<button type="button" ref={source} className="settings-btn settings-btn-secondary visual-wave-button" onClick={() => wave.current?.play({ source })}>{t("settings.previewWave")}</button>}>
    <div className="visual-wave-tile">{t("settings.modernVisualStyle")}</div>
  </DistortionWave>;
}
