"use client";
import { useRef } from "react";
import { MetalFx } from "metal-fx";
import { BorderBeam } from "border-beam";
import { ThinkingOrb } from "thinking-orbs";
import { DistortionWave, type DistortionWaveHandle } from "distortion-waves";
import { BotAvatar } from "bot-avatars";
import { VoiceBeam } from "voice-glow";
import { useTheme } from "@/lib/theme";
import { useI18n } from "@/lib/i18n";

export type EffectKind = "metal" | "beam" | "orb" | "avatar" | "voice";

/** Gather the glow into a beam that sweeps while the assistant is streaming. */
function streamingVoiceMotion() {
  const cycleSec = 1.1;
  const travel = 1.55;
  const phase = (performance.now() / 1000 / cycleSec) % 2;
  const unit = phase < 1 ? phase : 2 - phase;
  const eased = unit * unit * (3 - 2 * unit);
  return {
    gather: 1,
    offset: (eased * 2 - 1) * travel,
    heldLevel: 0.35,
    cornerFollow: 0.45,
  };
}

export function ModernAdornment({ kind, busy = false, provider = "" }: { kind: EffectKind; busy?: boolean; provider?: string }) {
  const { resolvedTheme } = useTheme();
  if (kind === "voice") return <div className="ai-voice-beam" aria-hidden="true"><VoiceBeam look="dither" pixelMagnet={0} motion={streamingVoiceMotion} theme={resolvedTheme} level={0.35} idle={0} strength={0.6} distortion={0} borderRadius={20}><span /></VoiceBeam></div>;
  if (kind === "metal") return <div aria-hidden="true" className="visual-metal-layer"><MetalFx preset="chromatic" variant="circle" strength={0.78} theme={resolvedTheme} innerShadow><span className="visual-metal-shape" /></MetalFx></div>;
  if (kind === "beam") return <div aria-hidden="true" className="visual-beam-layer"><BorderBeam size="md" strength={0.55} active theme={resolvedTheme} colorVariant="colorful" borderRadius={12}><div className="visual-beam-shape" /></BorderBeam></div>;
  if (kind === "orb") return <span aria-hidden="true" className="visual-orb"><ThinkingOrb state="working" size={20} color="#9aaaf5" theme={resolvedTheme} /></span>;
  const type = provider === "cursor" ? "hexagon" : provider === "codex" ? "clover" : "circle";
  return <span aria-hidden="true" className="visual-avatar"><BotAvatar type={type} size={30} state={busy ? "working" : "default"} shading="plastic" theme={resolvedTheme} interactive={false} paused={!busy} jumpEvery={0} /></span>;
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
