import { ditherPresets as Ae } from "./index.es.js";
const He = 2, ze = 3.2, Ge = 0.3, Ee = 4, Jt = Math.PI * 2, Ke = 22, Ye = 140, Us = 16, ke = 0.95, Ue = 170, Ve = 13, Nt = typeof matchMedia < "u" ? matchMedia("(prefers-reduced-motion: reduce)") : null, Xe = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5].map((o) => (o + 0.5) / 16);
function ps(o, s) {
  let t = Math.imul(o, 668265261) ^ Math.imul(s, 374761393);
  return t = Math.imul(t ^ t >>> 15, 2246822507), t ^= t >>> 13, (t >>> 0) / 4294967296;
}
const re = 1.7, fs = [
  [0.33, -0.074, 70, 40],
  [0.12, -0.05, 60, 35],
  [0.021, 0.683, 40, 70],
  [0.021, 0.683, 20, 35],
  [0.744, 1, 180, 32],
  [0.55, 1, 85, 26],
  [0.939, 0, 74, 32],
  [1, 0.271, 26, 42],
  [1, 0.271, 52, 48]
], Rs = {
  colorful: [[255, 50, 100], [40, 140, 255], [50, 200, 80], [30, 185, 170], [100, 70, 255], [40, 140, 255], [255, 120, 40], [240, 50, 180], [180, 40, 240]],
  ocean: [[100, 80, 220], [60, 120, 255], [80, 100, 200], [50, 140, 220], [120, 80, 255], [70, 130, 255], [140, 100, 240], [90, 110, 230], [130, 70, 255]],
  sunset: [[255, 80, 50], [255, 160, 40], [255, 120, 60], [255, 200, 50], [255, 100, 80], [255, 180, 60], [255, 60, 60], [255, 140, 50], [255, 90, 70]],
  forest: [[46, 160, 90], [30, 190, 120], [70, 180, 70], [20, 150, 130], [90, 200, 80], [40, 170, 110], [120, 210, 70], [35, 145, 100], [60, 195, 140]],
  candy: [[240, 70, 170], [255, 90, 140], [215, 60, 200], [255, 110, 180], [200, 80, 240], [250, 60, 150], [230, 120, 220], [245, 85, 165], [210, 70, 230]],
  ice: [[90, 200, 240], [60, 175, 230], [130, 220, 250], [70, 190, 215], [110, 210, 255], [50, 165, 220], [150, 230, 250], [85, 195, 235], [65, 180, 245]],
  gold: [[240, 190, 60], [255, 210, 90], [225, 165, 40], [250, 200, 70], [255, 225, 120], [230, 175, 50], [245, 205, 85], [215, 155, 35], [255, 215, 100]],
  mono: [[180, 180, 180], [140, 140, 140], [160, 160, 160], [130, 130, 130], [170, 170, 170], [150, 150, 150], [190, 190, 190], [145, 145, 145], [165, 165, 165]]
}, Ts = 0, ts = 1, gs = 2, ys = 3, je = [[1, Ts], [2, Ts], [3, gs], [1, gs], [2, ys], [3, ys], [1, ts], [2, ts], [3, ts]], Se = [[65, 35], [55, 30], [35, 65], [15, 30], [173, 28], [80, 22], [69, 28], [22, 38], [47, 44]], Ze = [
  [0, 1, Ts, 80, 19, 0.27, 0],
  [6, 2, ts, 74, 11, 0.73, -0.01],
  [7, 3, ts, 15, 44, 1, 0.33],
  [8, 1, ys, 19, 38, 1.01, 0.72],
  [4, 2, ys, 84, 13, 0.67, 1],
  [1, 3, gs, 60, 21, 0.24, 1.01],
  [2, 1, gs, 17, 40, 0, 0.6],
  [3, 2, Ts, 13, 32, -0.01, 0.28]
], Qe = [
  [0, 1, Ts, 110, 30, 0.27, 0.03],
  [6, 2, ts, 100, 20, 0.73, 0.01],
  [7, 3, ts, 26, 62, 1, 0.33],
  [8, 1, ys, 30, 56, 1.01, 0.72],
  [4, 2, ys, 120, 22, 0.67, 0.99],
  [1, 3, gs, 88, 32, 0.24, 0.99],
  [2, 1, gs, 28, 58, 0, 0.6]
], Le = [[0, 0], [0.3, 0], [0.36, 0.1], [0.44, 0.35], [0.52, 1], [0.8, 1], [0.86, 0.35], [0.92, 0.1], [0.95, 0], [1, 0]], Je = [[0, 0], [0.54, 0], [0.57, 0.1], [0.6, 0.3], [0.63, 0.6], [0.66, 0.75], [0.69, 0.6], [0.72, 0.3], [0.75, 0.1], [0.78, 0], [1, 0]], Ie = [
  [0, 36, 36, 0, 2],
  [5, 30, 32, 39, 0],
  [2, 33, 28, -36, 2],
  [8, 29, 34, -54, 0],
  [6, 27, 30, 51, -1],
  [4, 36, 24, 21, 1],
  [1, 30, 22, -21, 0],
  [7, 25, 28, 66, 1],
  [3, 23, 30, -66, -1]
], qe = [
  [0.08, 0.8, 92, 0, 1],
  [0.22, 10, 35, 3, 2],
  [0.36, 2, 72, 4, -1],
  [0.5, 14, 28, 6, 2],
  [0.64, 1.2, 85, 2, -2],
  [0.78, 7, 45, 8, 1],
  [0.92, 0.6, 60, 1, -1]
], t0 = [[0, 0.06], [0.1, 0.15], [0.2, 0.25], [0.3, 0.35], [0.4, 0.44], [0.5, 0.5], [0.6, 0.56], [0.7, 0.65], [0.8, 0.75], [0.9, 0.85], [1, 0.94]], s0 = [[0, 0.5], [0.1, 0.8], [0.2, 1.1], [0.3, 1.3], [0.4, 1.45], [0.5, 1.5], [0.6, 1.45], [0.7, 1.3], [0.8, 1.1], [0.9, 0.8], [1, 0.5]], e0 = [[0, 0], [0.125, 0], [0.325, 1], [0.675, 1], [0.875, 0], [1, 0]], o0 = [[0, 0.8], [0.25, 1.25], [0.55, 0.85], [0.8, 1.3], [1, 0.8]], n0 = [[0, 0.8], [0.25, 1.3], [0.5, 0.9], [0.75, 1.4], [1, 0.8]], a0 = [[0, 1.2], [0.25, 0.7], [0.5, 1.4], [0.75, 0.8], [1, 1.2]], ms = (o, s) => s >= o[o.length - 1][0] ? 0 : $t(o, s), i0 = [[0, 1], [0.45, 0.5], [1, 0]], Ne = [[0, 1], [0.35, 0.5], [1, 0]], h0 = [[0, 1], [0.2, 0.9], [0.5, 0.5], [1, 0]], c0 = [[0, 0.3], [0.25, 0.12], [0.55, 0.03], [0.8, 0]], r0 = [[0, 1], [0.3, 0.32], [0.65, 0]], l0 = [0.28, 0.42, 0.56, 0.7, 0.84, 0.98], le = 0.05, $e = 7, d0 = [!1, !1, !1, !0, !0, !1, !0];
function u0(o, s, t, e, n) {
  const a = n / 2;
  switch (s) {
    case 0:
      o.moveTo(t + a, e), o.arc(t, e, a, 0, Jt);
      break;
    case 1:
      o.rect(t - a, e - a, n, n);
      break;
    case 2: {
      const i = n * 0.34;
      o.rect(t - a, e - i / 2, n, i), o.rect(t - i / 2, e - a, i, (n - i) / 2), o.rect(t - i / 2, e + i / 2, i, (n - i) / 2);
      break;
    }
    case 3:
      o.moveTo(t + a, e), o.arc(t, e, a, 0, Jt), o.moveTo(t + a * 0.62, e), o.arc(t, e, a * 0.62, 0, Jt), o.moveTo(t + a * 0.3, e), o.arc(t, e, a * 0.3, 0, Jt);
      break;
    case 4:
      o.rect(t - a, e - a, n, n), o.moveTo(t, e - a * 0.82), o.lineTo(t + a * 0.82, e), o.lineTo(t, e + a * 0.82), o.lineTo(t - a * 0.82, e), o.closePath(), o.moveTo(t, e - a * 0.42), o.lineTo(t + a * 0.42, e), o.lineTo(t, e + a * 0.42), o.lineTo(t - a * 0.42, e), o.closePath();
      break;
    case 5: {
      const i = n / 5;
      for (let h = 0; h < 3; h++) o.rect(t - a, e - a + h * 2 * i, n, i);
      break;
    }
    default: {
      o.rect(t - a, e - a, n, n);
      const i = a * 0.6;
      o.rect(t - i, e - i, i * 2, i * 2);
      const h = a * 0.28;
      o.rect(t - h, e - h, h * 2, h * 2);
    }
  }
}
function _e(o, s, t) {
  let e = 0;
  for (let a = 0; a < o.length; a++) e += o[a] * o[a];
  if (!(e > 1e-9)) return 0;
  let n = ps(s + 41, t + 7) * e;
  for (let a = 0; a < o.length; a++)
    if (n -= o[a] * o[a], n <= 0) return a % $e;
  return (o.length - 1) % $e;
}
function $t(o, s) {
  for (let t = 1; t < o.length; t++)
    if (s <= o[t][0]) {
      const [e, n] = o[t - 1], [a, i] = o[t];
      return n + (i - n) * (s - e) / Math.max(1e-6, a - e);
    }
  return 0;
}
function f0(o) {
  return o <= 0 ? Le : Le.map(([s, t]) => s > 0 && s < 0.6 ? [s + (0.6 - s) * 0.72 * o, t] : s > 0.8 && s < 1 ? [0.8 + (s - 0.8) * (1 - 0.45 * o), t] : [s, t]);
}
function m0(o) {
  const s = o * Math.PI / 180, t = Math.cos(s), e = Math.sin(s);
  return [
    0.213 + t * 0.787 - e * 0.213,
    0.715 - t * 0.715 - e * 0.715,
    0.072 - t * 0.072 + e * 0.928,
    0.213 - t * 0.213 + e * 0.143,
    0.715 + t * 0.285 + e * 0.14,
    0.072 - t * 0.072 - e * 0.283,
    0.213 - t * 0.213 - e * 0.787,
    0.715 - t * 0.715 + e * 0.715,
    0.072 + t * 0.928 + e * 0.072
  ];
}
function M0(o) {
  return [
    0.213 + 0.787 * o,
    0.715 - 0.715 * o,
    0.072 - 0.072 * o,
    0.213 - 0.213 * o,
    0.715 + 0.285 * o,
    0.072 - 0.072 * o,
    0.213 - 0.213 * o,
    0.715 - 0.715 * o,
    0.072 + 0.928 * o
  ];
}
function p0(o, s) {
  const t = new Array(9);
  for (let e = 0; e < 3; e++) for (let n = 0; n < 3; n++) t[e * 3 + n] = o[e * 3] * s[n] + o[e * 3 + 1] * s[3 + n] + o[e * 3 + 2] * s[6 + n];
  return t;
}
const O = (o) => o < 0 ? 0 : o > 1 ? 1 : o, Fe = {
  /** The whole effect's strength: scales all of its light, × 1. */
  strength: 1,
  /** The whole effect's opacity, 0–1: pixels, dust and halo fade together,
   *  none of them turning off (Strength lights fewer pixels instead). */
  opacity: 1,
  /** Where the effect sits, px: the light is drawn round the element's box
   *  grown by this much (+, further out) or shrunk (−, closer in). Outside
   *  light never covers the element; inside light never leaves it. */
  offset: 0,
  /** Clear space kept between the element's border and the effect, px: no
   *  pixel, dust or halo shows within it. */
  gap: 0,
  /** The magnet, 0–1 (voice-glow's pixelMagnet): the few lit pixels nearest
   *  the pointer (up to sixteen at 1) fly toward it and spring home as it
   *  moves on. 0 turns it off; off under prefers-reduced-motion. Outside,
   *  they gather at the element's border and never cross onto it. */
  magnet: 0.7,
  /** How far from the pointer a pixel can be caught, × voice's 140 px. */
  magnetReach: 1,
  /** 'rotate' (md's travelling beam), 'pulse' (pulse-outside's breathing)
   *  or 'line' (border-beam's line: a glow sweeping the bottom edge). */
  type: "rotate",
  /** Where the light lives: 'inner' (inside the border) or 'outer' (outside it). */
  region: "inner",
  palette: "colorful",
  theme: "dark",
  /** Pixel pitch, × voice's 3.2 px. */
  pixelSize: 0.8,
  /** 'dither' (on/off by the Bayer threshold), 'halftone' (size by light)
   *  or 'mosaic' (voice-glow Pro's mosaic: a glyph per cell, its shape the
   *  blob that lights it most, its size by how bright it is there). */
  style: "dither",
  /** Each pixel's shape: 'square' or 'round'. */
  shape: "square",
  /** A pixel's size within its cell, the rest is the gap between them. */
  fill: 0.77,
  /** How readily pixels light: > 1 lights more of the dither, < 1 fewer. */
  density: 1,
  /** Colour levels per channel (voice's 6). */
  levels: 6,
  /** How far the brightest light and the head go toward white. */
  whiten: 1,
  /** Seconds per turn (rotate) or the breath's base period (pulse, 2.3 = default). */
  duration: 1.96,
  speed: 1,
  /** How far the light reaches from the border, px (inner wash or outer bloom). */
  depth: 28,
  /** The edge stroke's brightness, and the wash's. */
  stroke: 0.85,
  wash: 0.7,
  /** The edge stroke's thickness, in cells. */
  edgeWidth: 1.25,
  /** The wash's falloff curve: < 1 holds its light further out, > 1 hugs the edge. */
  falloff: 1,
  /** The white head's brightness (rotate), or the pulse's wandering
   *  highlights: two bright spots that glide round through the glow. */
  head: 0.9,
  /** Rotate: pulls the window's tail in toward the head, 0–1. */
  lean: 0,
  /** Rotate: 'cw' or 'ccw'. */
  direction: "cw",
  /** Rotate: how many beams chase round the border. */
  beams: 1,
  /** Rotate: the beam's length, × md's window. */
  arc: 1,
  /** Rotate: the white head's length, × md's. */
  headSize: 1,
  /** Line: the glow's height and the rays' height, × border-beam's. */
  glowHeight: 1,
  rayHeight: 1,
  /** Pulse: blob size multiplier. */
  spread: 1.5,
  /** Pulse: how soft each blob's edge is (1 = border-beam's blur). */
  blobSoftness: 1,
  /** Pulse: how much the blobs grow and shrink as they breathe, × pulseParams'. */
  swing: 1,
  /** Pulse: how far the blobs wander, × pulseParams'. */
  wander: 1,
  /** Pulse outside: the wide bloom under the edge-hugging core, × its opacity. */
  bloom: 1,
  /** Pulse: how far the glow dims as it breathes out, 0–1. At 0 it never
   *  hides: the blobs only drift, swell and change colour. */
  hide: 1,
  /** Pulse: how uneven the glow is, 0–1: blobs fade in and out on their
   *  own, quadrants dip nearly dark, and the reach swells in patches. */
  unequal: 0,
  /** Only an edge track this many cells deep is drawn (0 = no track). The
   *  track and the edge line keep each other's width: widen either and the
   *  lit band widens with it. */
  track: 0,
  /** Ghost grid: 'near' (where the light is, voice's), 'all' (the whole region), 'off'. */
  ghost: "near",
  /** The ghost grid's opacity and its pixels' size, × a lit pixel's. */
  ghostAlpha: 0.16,
  ghostSize: 0.42,
  /** Halo strength, 0–1.5. */
  halo: 0.6,
  /** The halo's blur, × the default (7 px × √pixel size), and its saturation. */
  haloBlur: 1,
  haloSaturate: 1.3,
  /** Dust: seconds for the charge to fall to a third (0 = off). */
  dust: 0,
  /** Dust drift along the border's normal, px over the speck's life (+ out, − in). */
  dustDrift: 0,
  /** How much dust: dimmer light leaves it, more of it shows (1 = voice's). */
  dustAmount: 1,
  /** How far a drifting speck strays sideways, as a share of its drift. */
  dustScatter: 0.6,
  /** Which way dust drifts: 0 along the border's normal, 1 straight out from
   *  the element's centre. */
  dustRadial: 0,
  /** Quake: every so often a wave runs out from the element, a small ripple
   *  through the dust that pushes each speck it passes and lights it a
   *  little. Its height, px (0 = off), the seconds between waves, how fast
   *  it travels (px/s) and how wide it is (px). */
  quake: 0,
  /** How much the lit pixels ride the wave too, 0–1 (0 = only the dust). */
  quakePixels: 0,
  /** A tremor as each wave starts, px (0 = none): everything shakes. */
  quakeShake: 0,
  quakeEvery: 3.2,
  quakeSpeed: 40,
  quakeWidth: 10,
  /** Completed (complete()): the light fades out over this many seconds.
   *  A success plugin can play its own moment instead. */
  doneFade: 0.5,
  /** A speck's size, × a pixel's. */
  dustSize: 0.8,
  /** Hue drift: degrees each side (rotate), or the seconds of one sway
   *  (pulse, ±PULSE_HUE_SWAY°; 0 = static). */
  hueRange: 30,
  /** Overall brightness and saturation, as the beam's filter. */
  brightness: 1.3,
  saturation: 1.2,
  /** Room around the element for the outside light, px. */
  pad: 44
}, Pe = ["region", "pad", "offset", "gap", "pixelSize", "palette", "lean", "theme", "depthMax", "edgeWidthMax", "trackMax"], g0 = ["depth", "edgeWidth", "track"], y0 = ["haloBlur", "haloSaturate"], Fs = /* @__PURE__ */ new Set();
let ss = 0, Vs = 0;
function Oe(o) {
  if (!Fs.size) {
    ss = 0;
    return;
  }
  ss = requestAnimationFrame(Oe);
  const s = Vs ? Math.min(0.05, (o - Vs) / 1e3) : 0;
  Vs = o, Fs.forEach((t) => {
    t.visible && (t.paused ? t.dirty && (t.dirty = !1, t.frame(0)) : t.frame(s));
  });
}
function x0() {
  ss || (Vs = 0, ss = requestAnimationFrame(Oe));
}
const Ms = typeof IntersectionObserver < "u" ? new IntersectionObserver(
  (o) => {
    for (const s of o) {
      const t = s.target.__beamDither;
      t && (t.visible = s.isIntersecting);
    }
  },
  { rootMargin: "120px" }
) : null;
function b0(o, s = {}) {
  const t = new w0(o, s);
  return Fs.add(t), x0(), t;
}
class w0 {
  constructor(s, t) {
    this.host = s, this.o = { ...Fe, ...t }, this.visible = !0, this.t = Math.random() * 20, this.fadeIn = 0, this.done = !1, this.lightK = 1, this.success = null, this.paused = !1, this.dirty = !0, getComputedStyle(s).position === "static" && (s.style.position = "relative");
    const e = document.createElement("div");
    e.setAttribute("data-beam-dither", ""), e.style.cssText = "position:absolute;pointer-events:none;";
    const n = document.createElement("canvas");
    n.style.cssText = "position:absolute;inset:0;width:100%;height:100%;";
    const a = document.createElement("canvas");
    a.style.cssText = "position:absolute;inset:0;width:100%;height:100%;", e.append(n, a), s.append(e), this.layer = e, this.canvas = a, this.ctx = a.getContext("2d"), this.haloCanvas = n, this.haloCtx = n.getContext("2d"), this.pointer = null, this.caught = /* @__PURE__ */ new Map(), this.cPull = new Float32Array(Us), this.cBx = new Float32Array(Us), this.cBy = new Float32Array(Us), this.mMoving = !1, this.onPointer = (i) => {
      if (!(this.o.magnet > 0) || i.type === "pointerleave" || i.type === "blur") {
        this.pointer = null;
        return;
      }
      const h = this.layer.getBoundingClientRect(), M = i.clientX - h.left, m = i.clientY - h.top;
      this.pointer = M >= 0 && m >= 0 && M <= h.width && m <= h.height ? { x: M, y: m } : null;
    }, addEventListener("pointermove", this.onPointer, { passive: !0 }), addEventListener("pointerdown", this.onPointer, { passive: !0 }), addEventListener("blur", this.onPointer), document.documentElement.addEventListener("pointerleave", this.onPointer, { passive: !0 }), this.ro = new ResizeObserver(() => this.layout()), this.ro.observe(s), s.__beamDither = this, Ms == null || Ms.observe(s), this.layout();
  }
  set(s) {
    const t = this.o;
    this.o = { ...this.o, ...s }, this.dirty = !0;
    const e = this.o, n = this.lb;
    g0.some((i) => t[i] !== e[i] && (!n || e[i] > n[i] || e[i + "Max"] == null)) || Pe.some((i) => t[i] !== e[i]) ? this.layout() : y0.some((i) => t[i] !== this.o[i]) && this.styleHalo();
  }
  styleHalo() {
    const s = this.o, t = 7 * Math.sqrt(s.pixelSize) * s.haloBlur;
    this.haloCanvas.style.filter = `blur(${t.toFixed(1)}px) saturate(${s.haloSaturate})`, this.haloCanvas.style.mixBlendMode = s.theme === "dark" ? "plus-lighter" : "normal";
  }
  destroy() {
    var s, t;
    Fs.delete(this), !Fs.size && ss && (cancelAnimationFrame(ss), ss = 0), removeEventListener("pointermove", this.onPointer), removeEventListener("pointerdown", this.onPointer), removeEventListener("blur", this.onPointer), document.documentElement.removeEventListener("pointerleave", this.onPointer), this.ro.disconnect(), Ms == null || Ms.unobserve(this.host), this.layer.remove(), (t = (s = this.success) == null ? void 0 : s.destroy) == null || t.call(s), this.success = null, delete this.host.__beamDither;
  }
  /** Sizes the canvases and lays out the grid, with each cell's fixed facts:
   *  its distance from the border, the border's normal there, its angle
   *  around the centre (for the conic window) and its base colour. */
  layout() {
    this.dirty = !0;
    const s = this.o, t = this.cols, e = this.rows, n = this.host.offsetWidth, a = this.host.offsetHeight;
    if (!n || !a) return;
    const i = getComputedStyle(this.host), h = Math.min(parseFloat(i.borderTopLeftRadius) || 0, n / 2, a / 2), M = s.region === "outer", m = M ? s.pad + Math.max(0, s.offset || 0) : 0, u = n + m * 2, f = a + m * 2, d = parseFloat(i.borderTopWidth) || 0, E = parseFloat(i.borderRightWidth) || 0, p = parseFloat(i.borderBottomWidth) || 0, b = parseFloat(i.borderLeftWidth) || 0;
    this.border = { bt: d, br: E, bb: p, bl: b }, Object.assign(this.layer.style, {
      // Outside, the light sits under the element (its container must be a
      // stacking context, e.g. isolation: isolate); inside, over its face.
      zIndex: M ? "-1" : "3",
      inset: `${-m - d}px ${-m - E}px ${-m - p}px ${-m - b}px`,
      borderRadius: M ? "0" : `${h}px`,
      overflow: M ? "visible" : "hidden"
    });
    const l = Math.max(0, s.gap || 0);
    let r = "";
    if (M) {
      const I = Math.max(0, h - 1 + l), U = m - l, k = m - l, kt = m + n + l, Z = m + a + l, St = `<svg xmlns="http://www.w3.org/2000/svg" width="${u}" height="${f}"><path fill-rule="evenodd" d="M0 0H${u}V${f}H0Z M${U + I} ${k}H${kt - I}A${I} ${I} 0 0 1 ${kt} ${k + I}V${Z - I}A${I} ${I} 0 0 1 ${kt - I} ${Z}H${U + I}A${I} ${I} 0 0 1 ${U} ${Z - I}V${k + I}A${I} ${I} 0 0 1 ${U + I} ${k}Z"/></svg>`;
      r = `url("data:image/svg+xml,${encodeURIComponent(St)}") 0 0 / 100% 100% no-repeat`;
    }
    this.haloCanvas.style.mask = r, this.haloCanvas.style.webkitMask = r, this.canvas.style.mask = r, this.canvas.style.webkitMask = r, this.styleHalo();
    const g = Math.min(He, window.devicePixelRatio || 1);
    this.canvas.width = Math.round(u * g), this.canvas.height = Math.round(f * g), this.dpr = g;
    const A = Math.max(1, Math.ceil(u / Ee)), $ = Math.max(1, Math.ceil(f / Ee));
    this.haloCanvas.width = A, this.haloCanvas.height = $;
    const y = ze * s.pixelSize, _ = Math.ceil(u / y), w = Math.ceil(f / y), wt = (u - _ * y) / 2, et = (f - w * y) / 2;
    Object.assign(this, { w: n, h: a, R: h, pad: m, lw: u, lh: f, cell: y, cols: _, rows: w, x0: wt, y0: et });
    const rt = Math.max(s.edgeWidth, s.edgeWidthMax ?? 0), K = Math.max(s.track, s.trackMax ?? 0), V = Math.max(s.depth, s.depthMax ?? 0);
    this.lb = { depth: V, edgeWidth: rt, track: K };
    const X = K > 0 ? Math.max(K, rt + 0.75) * y : 0, lt = s.type === "rotate" ? y * Math.max(0.2, rt, X ? K - 0.75 : 0) * re : 0, J = Math.max(V, rt * y, X, lt) + y * 2, j = [], R = n / 2, C = a / 2, v = Math.max(-(Math.min(n, a) / 2 - 1), s.offset || 0), D = n + v * 2, F = a + v * 2, B = Math.max(0, Math.min(h + v, D / 2, F / 2)), vt = D / 2 - B, At = F / 2 - B, es = n / 2 - h, _t = a / 2 - h, os = l + y * 0.55, z = l + y * 0.55;
    Object.assign(this, { off: v, vw: D, vh: F });
    const x = _ * w;
    this.sd = new Float32Array(x), this.ed = new Float32Array(x), this.nx = new Float32Array(x), this.ny = new Float32Array(x), this.ang = new Float32Array(x), this.base = new Float32Array(x * 3), this.has = new Float32Array(x), this.hasIn = new Float32Array(x), this.hasE = new Float32Array(x), this.bump = new Float32Array(x), this.bumpB = new Float32Array(x), this.dIn = new Float32Array(x), this.gk = new Uint8Array(x);
    const zt = new Float32Array(fs.length), pt = Math.max(0.35, Math.min(4, D / 350)), ns = Math.max(0.35, Math.min(4, F / 140));
    let xs = 1, as = 1;
    for (const [, I, U, k] of fs)
      I <= 0.05 || I >= 0.95 ? xs = Math.max(xs, k * ns) : as = Math.max(as, U * pt);
    const Et = Rs[s.palette] || Rs.colorful;
    for (let I = 0; I < w; I++)
      for (let U = 0; U < _; U++) {
        const k = I * _ + U, kt = wt + (U + 0.5) * y - m, Z = et + (I + 0.5) * y - m, St = kt - R, Gt = Z - C, bs = Math.abs(St) - vt, ws = Math.abs(Gt) - At, vs = Math.max(bs, 0), As = Math.max(ws, 0), is = Math.hypot(vs, As), Kt = is + Math.min(Math.max(bs, ws), 0) - B;
        this.sd[k] = Kt;
        const Ps = Math.abs(St) - es, Es = Math.abs(Gt) - _t, ot = Math.hypot(Math.max(Ps, 0), Math.max(Es, 0)) + Math.min(Math.max(Ps, Es), 0) - h;
        this.ed[k] = M ? Math.max(0, ot - os) : l > 0 ? Math.max(0, -ot - z) : Math.abs(ot), is > 0 ? (this.nx[k] = vs / is * Math.sign(St), this.ny[k] = As / is * Math.sign(Gt)) : bs > ws ? this.nx[k] = Math.sign(St) : this.ny[k] = Math.sign(Gt), this.ang[k] = (Math.atan2(St, -Gt) / (Math.PI * 2) + 1) % 1;
        const Os = M ? Kt : -Kt;
        if (!(M ? Kt < J && ot > os && ot < m - y : -Kt < J && (l > 0 ? ot < -z : ot < y * 0.4))) continue;
        j.push(k), this.dIn[k] = Os;
        let tt = 0, Rt = 0, ks = 0, gt = 0, H = 1, Ss = 1, Ls = 1, dt = 0, Is = 0;
        const Cs = kt + v - this.nx[k] * ot, js = Z + v - this.ny[k] * ot;
        for (let Lt = 0; Lt < fs.length; Lt++) {
          const [qs, Tt, Ft, Pt] = fs[Lt], Ot = kt + v - qs * D, Yt = Z + v - Tt * F, hs = Ot / (Ft * pt * 1.4), Ds = Yt / (Pt * ns * 1.4), Zs = hs * hs + Ds * Ds, Ct = Math.exp(-2.2 * Zs);
          zt[Lt] = Ct, tt += Et[Lt][0] * Ct, Rt += Et[Lt][1] * Ct, ks += Et[Lt][2] * Ct, gt += Ct, H *= 1 - O(1 - Math.hypot(Ot / Ft, Yt / Pt)), Ss *= 1 - O(1 - Math.hypot(Ot / (Ft * 0.9), Yt / (Pt * 0.9)));
          const Ut = (Cs - qs * D) / (Ft * pt), st = (js - Tt * F) / (Pt * ns);
          Ls *= 1 - O(1 - Math.hypot(Ut, st));
          const Ns = Tt <= 0.05 || Tt >= 0.95, Vt = Math.exp(-3.2 * (Ut * Ut + st * st)), Xt = Vt * (Ns ? Pt * ns / xs : Ft * pt / as);
          Xt > dt && (dt = Xt), Vt > Is && (Is = Vt);
        }
        gt = Math.max(1e-6, gt), this.base[k * 3] = tt / gt / 255, this.base[k * 3 + 1] = Rt / gt / 255, this.base[k * 3 + 2] = ks / gt / 255, this.has[k] = 1 - H, this.hasIn[k] = 1 - Ss, this.hasE[k] = 1 - Ls, this.bump[k] = dt, this.bumpB[k] = Is, this.gk[k] = _e(zt, U, I);
      }
    this.idx = Int32Array.from(j), this.dust && this.dust.length === x && t === _ && e === w || (this.dust = new Float32Array(x), this.dustC = new Int32Array(x), this.mx = new Float32Array(x), this.my = new Float32Array(x), this.mvx = new Float32Array(x), this.mvy = new Float32Array(x), this.dustAny = !1, this.dropped && (this.dropped = new Uint8Array(x))), this.litM = new Int32Array(x), this.litX = new Float32Array(x), this.litY = new Float32Array(x), this.litN = 0, this.mMoving = !1, this.window = f0(s.lean), this.frame(0);
  }
  frame(s) {
    var Xt, ue, Ws, fe;
    const t = this.o, { ctx: e, cell: n, cols: a, idx: i, sd: h, ed: M, nx: m, ny: u, ang: f, base: d, has: E, dpr: p } = this;
    if (!e || !i) return;
    this.t += s * t.speed, this.fadeIn = Math.min(1, this.fadeIn + s / 0.6);
    const b = this.done && !this.shedding, l = Math.max(0.01, (t.doneFade ?? 0.5) / 3.3);
    this.lightK += ((b ? 0 : 1) - this.lightK) * (1 - Math.exp(-s / (b ? l : 0.22))), Math.abs(this.lightK - (b ? 0 : 1)) < 2e-3 && (this.lightK = b ? 0 : 1), this.opacityNow !== t.opacity && (this.opacityNow = t.opacity, this.canvas.style.opacity = String(O(t.opacity)));
    const r = this.t, g = t.theme === "dark", A = t.region === "outer", $ = t.type === "pulse", y = t.type === "line";
    let _ = 0;
    if (t.hueRange) {
      const S = y ? Math.min(t.hueRange, 13) : t.hueRange;
      _ = $ ? Ke * Math.sin(Jt * r / t.hueRange) : -S + 2 * S * ((1 - Math.cos(Math.PI * 2 * r / 12)) / 2);
    }
    const w = p0(M0(t.saturation * (g ? 1 : 1.15)), m0(_)).map((S) => S * t.brightness * (g ? 1 : 0.82));
    this.M = w, e.setTransform(p, 0, 0, p, 0, 0), e.clearRect(0, 0, this.lw, this.lh);
    const wt = this.dust.length;
    if (this.dustAny && s > 0) {
      const S = t.dust > 0 ? Math.exp(-(s * t.speed) / t.dust) : 0, c = this.dust;
      let nt = !1;
      for (let P = 0; P < wt; P++)
        c[P] <= 0 || (c[P] *= S, c[P] < 0.02 ? c[P] = 0 : nt = !0);
      this.dustAny = nt;
    }
    const et = r / t.duration % 1;
    let rt = 0, K = 1, V = 1, X = 1, lt = 0, J = 1, j = 1;
    if (y) {
      const S = $t(t0, et);
      rt = (t.direction === "ccw" ? 1 - S : S) * this.vw, K = $t(s0, et) * Math.max(0.1, t.arc), lt = $t(e0, et);
      const c = $t(o0, (r / (t.duration * 1.3) % 1 + 1) % 1);
      V = c * Math.max(0.1, t.glowHeight), X = c * Math.max(0.1, t.rayHeight), J = $t(n0, (r / (t.duration * 1.33) % 1 + 1) % 1), j = $t(a0, (r / (t.duration * 1.7) % 1 + 1) % 1);
    }
    const R = this.window, C = $ ? this.breath(r) : null, v = Rs[t.palette] || Rs.colorful, D = this.fadeIn * this.fadeIn * (3 - 2 * this.fadeIn) * this.lightK * (this.fallen ? 0 : 1), F = this.shedding ? this.dropped : null, B = F ? [] : null, vt = F ? this.letGo : null, At = Math.max(1, n * t.fill), es = At * t.ghostSize, _t = Math.max(0.8, At * t.dustSize), os = t.shape === "round", z = Math.max(2, Math.round(t.levels)), x = z - 1, zt = n * Math.max(0.2, t.edgeWidth, t.track > 0 ? t.track - 0.75 : 0), pt = t.track > 0 ? Math.max(t.track, t.edgeWidth + 0.75) * n : 0, ns = t.type === "rotate" ? n * Math.max(0.2, t.edgeWidth, pt ? t.track - 0.75 : 0) * re : 0, xs = pt ? Math.max(pt, ns) : 1 / 0, as = this.dIn, Et = Math.max(0.1, t.falloff), de = Math.max(1, Math.round(t.beams)), I = t.direction === "ccw" ? -1 : 1, U = Math.max(0.1, t.arc), k = Math.max(0.1, t.headSize), kt = 2.3 / Math.max(0.2, t.blobSoftness), Z = 1.6 * Math.sqrt(Math.max(0.2, t.blobSoftness)), St = Z * Z, Gt = $ && t.head > 0, bs = (r / (t.duration * 3.1) % 1 + 1) % 1, ws = ((0.42 - r / (t.duration * 4.7)) % 1 + 1) % 1, vs = 0.075 * k, As = 1 / (2 * vs * vs), is = 0.8 + 0.2 * Math.sin(r * 1.3), Kt = 0.5 + 0.2 * Math.sin(r * 0.9 + 2), Ps = 0.35, Es = /* @__PURE__ */ new Map(), ot = /* @__PURE__ */ new Map(), Os = t.depth, Xs = t.style === "halftone", tt = t.style === "mosaic", Rt = new Float32Array(9), ks = z * z * z, gt = t.dustDrift, H = [0, 0, 0], { x0: Ss, y0: Ls } = this, dt = O(t.unequal), Is = dt * 0.8 * ($ ? 0.6 + 0.4 * O(t.hide) : 1), Cs = Math.max(0.2, t.dustAmount), js = Math.max(0.08, Ge / Cs), Lt = 0.75 + 0.25 * Cs, qs = this.magnetBegin(s, n, Ss, Ls, a, A), Tt = Nt != null && Nt.matches ? 0 : Math.max(0, t.quake || 0);
    let Ft = 0, Pt = 0, Ot = 1, Yt = 0, hs = 0;
    const Ds = this.pad + this.w / 2, Zs = this.pad + this.h / 2;
    if (Tt > 0) {
      const S = Math.max(0.5, t.quakeEvery), c = (r % S + S) % S;
      Ot = Math.max(2, t.quakeWidth), Ft = (A ? -Ot : -t.depth - Ot) + Math.max(5, t.quakeSpeed) * c, Pt = Math.exp(-c / (S * 0.55));
      const nt = Math.max(0, t.quakeShake || 0) * Math.exp(-c / 0.22);
      Yt = nt * Math.sin(c * 71), hs = nt * Math.sin(c * 53 + 1.3);
    }
    let Ct = !1;
    this.litN = 0;
    for (let S = 0; S < i.length; S++) {
      const c = i[S];
      if (as[c] > xs) continue;
      const nt = pt > 0 && as[c] > pt;
      tt && Rt.fill(0);
      const P = c % a, q = c / a | 0, Y = Ss + (P + 0.5) * n, yt = Ls + (q + 0.5) * n;
      let jt = Y, Zt = yt;
      this.cox = 0, this.coy = 0, qs.live && this.magnetCell(qs, c, P, q, Y, yt) && (jt += this.mox, Zt += this.moy, this.cox = this.mox, this.coy = this.moy, Ct = !0);
      const ut = h[c], me = A ? ut : -ut;
      let $s = 0;
      if (this.qx = 0, this.qy = 0, this.qEnv = 0, Tt > 0) {
        const L = (ut - Ft) / Ot;
        $s = Math.abs(L) < 3 ? Math.exp(-L * L) * Pt : 0;
        let W = Y - Ds, N = yt - Zs;
        const G = Math.hypot(W, N) || 1;
        W /= G, N /= G;
        const Q = Tt * $s * Math.sin(L * 2.4);
        this.qx = W * Q + Yt, this.qy = N * Q + hs, this.qEnv = $s;
        const mt = O(t.quakePixels || 0);
        jt += W * Q * mt + Yt, Zt += N * Q * mt + hs, $s *= mt;
      }
      let Bs = 1, Hs = Os;
      if (dt > 0) {
        const L = f[c] * Math.PI * 2;
        Bs = 0.5 + 0.5 * Math.sin(L * 3 + r * 0.9) * Math.sin(L * 2 - r * 0.55 + 1.7), Hs = Os * (1 - 0.5 * dt + dt * Bs);
      }
      const cs = O(1 - M[c] / zt), Me = O(1 - me / Hs), zs = Et === 1 ? Me : Math.pow(Me, Et), Ce = zs * zs * (A ? 1 : zs * 0.6 + 0.4);
      let ft = 0, It = 0, Qs = 1;
      if (y) {
        const L = Y - this.pad + this.off, W = yt - this.pad + this.off, N = L - rt, G = W - this.vh, Q = ms(i0, Math.hypot(N / (78 * K), G / (60 * V))), mt = ms(Ne, Math.hypot(N / (84 * K), G / (110 * V))), at = ms(Ne, Math.hypot(N / (84 * K), G / (110 * X)));
        if (Q <= 1e-3 && mt <= 1e-3 && at <= 1e-3 && t.ghost !== "all") {
          this.dustOnly(c, P, q, Y, yt, ut, _t, gt);
          continue;
        }
        let it = 1, Mt = 0, xt = 0, bt = 0, T = 0;
        for (let ct = 0; ct < Ie.length; ct++) {
          const [ls, he, ce, ds, _s] = Ie[ct], Ys = Math.hypot((N - ds) / (he * K), (G - _s) / (ce * V));
          if (Ys >= 1) continue;
          const Ht = 1 - Ys;
          it *= 1 - Ht, tt && (Rt[ls] += Ht), Mt += v[ls][0] * Ht, xt += v[ls][1] * Ht, bt += v[ls][2] * Ht, T += Ht;
        }
        const ht = 1 - it;
        let Wt = 0;
        if (at > 1e-3)
          for (let ct = 0; ct < qe.length; ct++) {
            const [ls, he, ce, ds, _s] = qe[ct], Ys = _s === 1 ? J : _s === 2 ? j : _s === -1 ? 2 - J : 2 - j, Ht = Math.max(n * 0.6, he * Ys), ve = Math.hypot((L - ls * this.vw) / Ht, (G + 3) / (ce * X));
            if (ve >= 0.9) continue;
            const us = 1 - ve / 0.9;
            Wt = 1 - (1 - Wt) * (1 - us), tt && (Rt[ds] += us), Mt += v[ds][0] * us, xt += v[ds][1] * us, bt += v[ds][2] * us, T += us;
          }
        const qt = Math.max(0.1, t.headSize), rs = ms(h0, Math.hypot(N / (21 * J * qt), (G - 1) / (15 * j * qt))), Ks = ms(r0, Math.hypot(N / (24 * K * qt), (G - 2) / (28 * V * qt))) * 0.38, Bt = ms(c0, Math.hypot(N / (42 * K), G / (40 * V)));
        It = Math.max(rs, Ks) * t.head * lt, ft = lt * (Q * ht * (t.stroke * 1.2 * cs + t.wash * Ce) + at * t.bloom * 0.8 * Wt + mt * Bt) + It * Math.max(cs, 0.6), T > 0 ? (H[0] = Mt / T / 255, H[1] = xt / T / 255, H[2] = bt / T / 255) : (H[0] = d[c * 3], H[1] = d[c * 3 + 1], H[2] = d[c * 3 + 2]);
      } else if ($) {
        let L = Y - this.pad + this.off, W = yt - this.pad + this.off;
        (A ? ut < 0 : ut > 0) && (L -= m[c] * ut, W -= u[c] * ut);
        let N = 1, G = 0, Q = 0, mt = 0, at = 0;
        const it = C.layers;
        for (let T = 0; T < it.length; T += 7) {
          const ht = it[T + 2], Wt = it[T + 3], qt = (L - it[T]) / ht;
          if (qt > Z || qt < -Z) continue;
          const rs = (W - it[T + 1]) / Wt;
          if (rs > Z || rs < -Z) continue;
          const Ks = qt * qt + rs * rs;
          if (Ks >= St) continue;
          const Bt = Math.exp(-kt * Ks) * it[T + 4];
          N *= 1 - Bt;
          const ct = it[T + 5];
          tt && (Rt[ct] += Bt), G += v[ct][0] * Bt, Q += v[ct][1] * Bt, mt += v[ct][2] * Bt, at += Bt;
        }
        let Mt = 1 - N;
        if (Mt *= A ? O(1 - Math.max(0, ut) / Hs) ** (1.25 * Et) : zs ** 1.3, ft = Math.max(Mt * t.wash, cs * Mt * t.stroke * 1.6), Gt && Mt > 0.02) {
          let T = Math.abs(f[c] - bs), ht = Math.abs(f[c] - ws);
          T = Math.min(T, 1 - T), ht = Math.min(ht, 1 - ht), It = (Math.exp(-As * T * T) * is + Math.exp(-As * ht * ht) * Kt) * t.head * Math.min(1, Mt * 1.8), ft += It * Math.max(cs, 0.7) * 0.8;
        }
        const xt = at > 0 ? Ps * Math.min(1, at * 2) : 0, bt = xt / Math.max(1e-6, at) / 255;
        H[0] = d[c * 3] * (1 - xt) + G * bt, H[1] = d[c * 3 + 1] * (1 - xt) + Q * bt, H[2] = d[c * 3 + 2] * (1 - xt) + mt * bt;
      } else {
        const L = ((I * f[c] * de - et) % 1 + 1) % 1, W = U === 1 ? L : 0.66 + (L - 0.66) / U, N = k === 1 ? L : 0.66 + (L - 0.66) / k, G = W < 0 || W > 1 ? 0 : $t(R, W);
        if (It = N < 0 || N > 1 ? 0 : $t(Je, N) * t.head, G <= 1e-3 && It <= 1e-3 && t.ghost !== "all") {
          this.dustOnly(c, P, q, Y, yt, ut, _t, gt);
          continue;
        }
        const Q = this.bumpB[c], mt = Math.max(n * 0.9, zt * (0.05 + (re - 0.05) * this.bump[c])), at = O(1 - M[c] / mt), it = at * at * (3 - 2 * at), Mt = 0.12 * this.hasE[c] + Q * Q * 1.9, xt = Hs * (0.15 + 0.85 * this.bump[c]), bt = O(1 - me / xt), T = Et === 1 ? bt : Math.pow(bt, Et), ht = T * T * (A ? 1 : T * 0.6 + 0.4), Wt = 0.12 * this.hasIn[c] + Q * 1.9;
        ft = G * (t.stroke * it * Mt + t.wash * ht * Wt) + It * Math.max(cs, ht * 0.85), H[0] = d[c * 3], H[1] = d[c * 3 + 1], H[2] = d[c * 3 + 2], Qs = O((W - 0.5) / 0.2);
      }
      dt > 0 && (ft *= 1 - Is * (1 - Bs) * (1 - Bs), ft = Math.min(1, Math.pow(ft, 1 + 0.6 * dt) * (1 + 0.5 * dt))), ft = O(ft * D * t.strength * (1 + 0.35 * $s));
      const Qt = ft <= 4e-3 ? 0 : Math.min(1, Math.pow(ft, 0.65) * 1.15), Js = Xe[(q & 3) * 4 + (P & 3)], Gs = Qt * t.density;
      let Dt = tt ? Qt >= le : Xs ? Gs > 0.05 : Gs >= Js * 0.92 + 0.03, te = t.dust > 0 && Qt >= js && Qs > 0, pe = !1;
      F && vt(P, q, Y - this.pad, yt - this.pad) && (te = !1, Dt && !F[c] ? (F[c] = 1, pe = !0) : Dt = !1);
      let se = !1;
      if (!Dt) {
        const L = this.dustDraw(c, P, q, Y, yt, ut, _t, gt, Qt);
        if (se = !tt && !L && !nt && !(t.ghost === "off" || t.ghost === "near" && Qt < 0.06), !se && !te) continue;
      }
      const ee = H[0], oe = H[1], ne = H[2];
      let De = O(w[0] * ee + w[1] * oe + w[2] * ne), We = O(w[3] * ee + w[4] * oe + w[5] * ne), Be = O(w[6] * ee + w[7] * oe + w[8] * ne);
      const ge = Math.min(1.6, t.whiten * Math.max(Math.max(0, Qt - 0.7) / 0.3, Math.min(1, It * 1.1) * cs * 0.9, It * 0.55)), ae = g ? (L) => Math.min(x, Math.floor((L + (1 - L) * ge * 0.6) * x + Js)) : (L) => Math.min(x, Math.floor(L * (1 - ge * 0.45) * x + Js)), ye = ae(De), xe = ae(We), be = ae(Be), we = tt ? $ || y ? _e(Rt, P, q) : this.gk[c] : 0, ie = (ye * z + xe) * z + be + we * ks;
      if (pe)
        B.push(jt, Zt, At, ie);
      else if (Dt || se) {
        const L = Dt ? Es : ot;
        let W = L.get(ie);
        W || L.set(ie, W = new Path2D());
        const N = Dt ? tt ? l0[Math.min(5, Math.floor((Gs - le) / (1 - le) * 6.6))] * n * Math.min(1.25, t.fill / 0.77) : Xs ? At * Math.min(1.15, 0.25 + Math.sqrt(Math.min(1, Gs)) * 0.95) : At : es;
        tt && Dt ? u0(W, we, jt, Zt, N) : os ? (W.moveTo(jt + N / 2, Zt), W.arc(jt, Zt, N / 2, 0, Jt)) : W.rect(jt - N / 2, Zt - N / 2, N, N), Dt && this.pushLit(c, Y, yt);
      }
      if (te) {
        const L = Math.min(1, Qt * Qs * Lt);
        L > this.dust[c] && (this.dust[c] = L, this.dustC[c] = Math.round(ye / x * 255) << 16 | Math.round(xe / x * 255) << 8 | Math.round(be / x * 255), this.dustAny = !0);
      }
    }
    this.mMoving = Ct;
    const Ut = (S) => {
      const c = S % z, nt = Math.floor(S / z) % z, P = Math.floor(S / (z * z)) % z, q = (Y) => Math.round(Y / x * 255);
      return `rgb(${q(P)},${q(nt)},${q(c)})`;
    };
    e.globalAlpha = Math.min(1, (g ? t.ghostAlpha : t.ghostAlpha * 0.8) * (t.ghost === "all" ? 1.25 : 1)), ot.forEach((S, c) => {
      e.fillStyle = Ut(c), e.fill(S);
    }), e.globalAlpha = 1, Es.forEach((S, c) => {
      e.fillStyle = Ut(c), e.fill(S, tt && d0[Math.floor(c / ks)] ? "evenodd" : "nonzero");
    });
    const st = this.haloCtx, Ns = this.haloCanvas.width, Vt = this.haloCanvas.height;
    if (st.clearRect(0, 0, Ns, Vt), this.haloCanvas.style.opacity = String(Math.min(1, t.halo) * Math.min(1, t.strength) * O(t.opacity) * (g ? 1 : 0.55) * this.lightK), t.halo > 0 && (st.imageSmoothingEnabled = !0, st.imageSmoothingQuality = "high", st.drawImage(this.canvas, 0, 0, Ns, Vt), t.halo > 1 && (st.globalAlpha = t.halo - 1, st.globalCompositeOperation = "lighter", st.drawImage(this.canvas, 0, 0, Ns, Vt), st.globalCompositeOperation = "source-over", st.globalAlpha = 1)), F && (B.length || this.shedD.length)) {
      const S = this.pad || 0, c = [];
      for (let q = 0; q < B.length; q += 4) c.push(B[q] - S, B[q + 1] - S, B[q + 2], Ut(B[q + 3]).slice(4, -1));
      const nt = [], P = this.shedD;
      for (let q = 0; q < P.length; q += 5) {
        const Y = P[q + 3];
        nt.push(P[q] - S, P[q + 1] - S, P[q + 2], `${Y >> 16 & 255},${Y >> 8 & 255},${Y & 255}`, P[q + 4]);
      }
      this.shedD = [], (ue = (Xt = this.success) == null ? void 0 : Xt.drop) == null || ue.call(Xt, c, nt);
    }
    (fe = (Ws = this.success) == null ? void 0 : Ws.frame) == null || fe.call(Ws, s);
  }
  /** Completed: the light fades out over doneFade, or the success plugin
   *  plays its moment (not with reduced motion: then it only fades). */
  complete() {
    var s, t;
    this.done || (this.done = !0, Nt != null && Nt.matches || (t = (s = this.success) == null ? void 0 : s.start) == null || t.call(s));
  }
  /** Holds the picture where it is (the clock, the dust, the springs). */
  pause() {
    this.paused = !0;
  }
  play() {
    this.paused = !1;
  }
  /** Back to work: the light fades in again. */
  resume() {
    var s, t;
    this.done = !1, this.endShed(!1), this.fallen = !1, (t = (s = this.success) == null ? void 0 : s.resume) == null || t.call(s);
  }
  /** A success plugin (Libraries Pro): a function given this beam and the
   *  beam's type, returning { start, frame, drop, resume, destroy }, all
   *  optional. Null takes it off. */
  setSuccess(s, t) {
    var e, n;
    (n = (e = this.success) == null ? void 0 : e.destroy) == null || n.call(e), this.success = s ? s(this, { ...t || {}, ring: fs, palettes: Rs }) : null;
  }
  /** Starts shedding: the beam keeps moving, and each cell, once letGo(c, r,
   *  x, y) says it has let go (x, y in the element's border box), drops its
   *  pixel or dust speck the first time it is lit, to the plugin's drop(). */
  beginShed(s) {
    this.dust && (this.shedding = !0, this.letGo = s, this.dropped = new Uint8Array(this.dust.length), this.shedD = []);
  }
  /** Stops shedding; out (the default) leaves the beam dark until resumed. */
  endShed(s = !0) {
    var t;
    this.shedding = !1, this.letGo = null, this.dropped = null, this.shedD = null, s && (this.fallen = !0, (t = this.dust) == null || t.fill(0), this.dustAny = !1);
  }
  /** Before a frame: pick the caught few (last frame's lit pixels whose
   *  homes are nearest the pointer, within reach) and split the frame's
   *  time into fixed small steps, so the springs act alike at any rate. */
  magnetBegin(s, t, e, n, a, i) {
    const h = this.o, M = Nt != null && Nt.matches ? 0 : O(h.magnet), m = this.caught;
    m.clear();
    let u = NaN, f = NaN;
    if (M > 0 && this.pointer) {
      if (u = this.pointer.x, f = this.pointer.y, i) {
        const r = this.w / 2, g = this.h / 2, A = this.pad + r, $ = this.pad + g, y = u - A, _ = f - $, w = Math.max(0, h.gap || 0) + t;
        Math.abs(y) < r + w && Math.abs(_) < g + w && (r + w - Math.abs(y) < g + w - Math.abs(_) ? u = A + (y < 0 ? -1 : 1) * (r + w) : f = $ + (_ < 0 ? -1 : 1) * (g + w));
      }
      const p = Ye * Math.max(0.1, h.magnetReach) * (0.55 + 0.45 * M), b = Math.max(1, Math.round(Us * M)), l = [];
      for (let r = 0; r < this.litN; r++) {
        const g = Math.hypot(u - this.litX[r], f - this.litY[r]);
        g > p || (l.length < b ? (l.push([g, r]), l.sort((A, $) => A[0] - $[0])) : g < l[b - 1][0] && (l[b - 1] = [g, r], l.sort((A, $) => A[0] - $[0])));
      }
      for (let r = 0; r < l.length; r++) {
        const [g, A] = l[r], $ = g / p;
        m.set(this.litM[A], r), this.cPull[r] = (1 - $ * $) * (1 - 0.35 * r / Math.max(1, l.length)), this.cBx[r] = this.litX[A], this.cBy[r] = this.litY[A];
      }
    }
    const d = Math.min(0.05, s), E = d > 0 ? Math.max(1, Math.ceil(d / (1 / 120))) : 0;
    return { px: u, py: f, steps: E, h: E ? d / E : 0, live: m.size > 0 || this.mMoving };
  }
  /** Notes a drawn pixel or speck (its cell and its place before any pull)
   *  for next frame's magnet to catch from. */
  pushLit(s, t, e) {
    const n = this.litN++;
    this.litM[n] = s, this.litX[n] = t, this.litY[n] = e;
  }
  /** One cell's spring for this frame; its offset from home lands in
   *  this.mox / this.moy. False when the cell is at rest at home. */
  magnetCell(s, t, e, n, a, i) {
    const { mx: h, my: M, mvx: m, mvy: u } = this;
    let f = h[t], d = M[t], E = m[t], p = u[t];
    const b = this.caught.get(t), l = b === void 0 ? 0 : this.cPull[b];
    if (l <= 1e-3 && f === 0 && d === 0 && E === 0 && p === 0) return !1;
    if (s.steps) {
      const r = l > 0 ? (s.px - this.cBx[b]) * ke * l : 0, g = l > 0 ? (s.py - this.cBy[b]) * ke * l : 0, A = 0.8 + 0.4 * ps(e, n), $ = Ue / A, y = Ve / A, _ = s.h;
      for (let w = 0; w < s.steps; w++)
        E += ((r - f) * $ - E * y) * _, p += ((g - d) * $ - p * y) * _, f += E * _, d += p * _;
      l <= 1e-3 && Math.abs(f) + Math.abs(d) < 0.02 && Math.abs(E) + Math.abs(p) < 0.05 && (f = d = E = p = 0), h[t] = f, M[t] = d, m[t] = E, u[t] = p;
    }
    return this.mox = f, this.moy = d, f !== 0 || d !== 0 || l > 1e-3;
  }
  /** The pulse's blobs this frame, flattened: x, y, rx, ry, alpha, colour, _. */
  breath(s) {
    const t = this.o, e = t.theme === "dark", n = t.duration / 2.3, a = O(t.unequal), i = Math.min(0.9, (e ? 0.28 : 0.36) * (1 + 0.7 * a) * t.swing), h = (e ? 14 : 19) * (1 + 0.5 * a) * t.wander, M = e ? 0.46 : 0.3, m = O(t.hide), u = (M + (0.92 - M) * a) * m, f = e ? 0.16 : 0.58, d = (e ? 2.3 : 3.7) * n, E = (e ? 6.4 : 4.6) * n, p = (e ? 2.4 : 3.8) * n, b = (R, C = 0) => (1 - Math.cos(Math.PI * 2 * (s - C) / R)) / 2, l = (R, C, v, D) => R + (C - R) * b(v, D), r = [0, l(1 - i, 1 + i * 1.1, E * 0.9), l(1 + i, 1 - i * 0.85, E * 1.1), l(1 - i * 0.6, 1 + i * 1.15, E * 0.98)], g = [0, l(1 + i * 0.9, 1 - i * 0.85, E * 1.26), l(1 - i * 0.8, 1 + i * 1.05, E * 0.81), l(1 + i * 0.75, 1 - i, E * 1.4)], A = [0, l(-h, h * 0.9, d * 1.6), l(h * 0.8, -h * 0.9, d * 1.88), l(-h * 0.6, h, d * 1.45)], $ = [0, l(h * 0.55, -h * 0.7, d * 1.6), l(-h, h * 0.65, d * 1.88), l(-h * 0.85, h * 0.45, d * 1.45)], y = 1 - 0.9 * m;
    for (let R = 1; R < 4; R++)
      r[R] = Math.max(y, r[R]), g[R] = Math.max(y, g[R]);
    const _ = l(1 - f, 1 + f, p), w = [l(1 - u, 1, d), l(1 - u, 1, d * 1.32, d * 0.28), l(1 - u, 1, d * 0.84, d * 0.55), l(1 - u, 1, d * 1.58, d * 0.83)], wt = this.vw, et = this.vh, rt = Math.max(0.35, Math.min(4, wt / 350)) * t.spread, K = Math.max(0.35, Math.min(4, et / 140)) * t.spread, V = [];
    let X = 0;
    const lt = t.region === "outer", J = 0.3 + 0.7 * m, j = (R, C, v, D, F, B, vt, At) => {
      let es = 1;
      if (a > 0) {
        const x = X * 0.618034 % 1, zt = (X * 0.381966 + 0.27) % 1;
        es = (1 - a * 0.92 * m * b(d * (1.2 + 1.1 * x), d * 3 * zt)) * (1 + 0.35 * a * m);
      }
      X++;
      const _t = B > 0.05 && B < 0.95, os = lt && !_t ? J : 1, z = lt && _t ? J : 1;
      V.push(B * wt + A[C] * os, vt * et + $[C] * z, Math.max(1, D * r[C] * rt), Math.max(1, F * g[C] * _ * K), At * w[v] * es, R, 0);
    };
    if (t.region === "outer") {
      for (const [R, C, v, D, F, B, vt] of Ze) j(R, C, v, D, F, B, vt, 0.95);
      for (const [R, C, v, D, F, B, vt] of Qe) j(R, C, v, D, F, B, vt, 0.45 * (1 - 0.6 * a) * t.bloom);
    } else
      fs.forEach(([R, C], v) => {
        const [D, F] = je[v];
        j(v, D, F, Se[v][0], Se[v][1], R, C, 0.9);
      });
    return { layers: V };
  }
  /** A cell the light is not on: just its dust, if any. */
  dustOnly(s, t, e, n, a, i, h, M) {
    this.dust[s] > 0 && this.dustDraw(s, t, e, n, a, i, h, M);
  }
  /** Draws the cell's speck if its charge is over its threshold and the
   *  light there has fallen away from it (`vv`, the light now); true if
   *  drawn. A drifting speck hops a cell at a time along the border's normal
   *  as it fades. */
  dustDraw(s, t, e, n, a, i, h, M, m = 0) {
    const u = this.dust[s];
    if (!(u > 0) || m > u * 0.75) return !1;
    const f = Math.max(0.2, this.o.dustAmount), d = (0.22 + 0.78 * ps(t + 17, e + 31)) / (0.6 + 0.4 * f);
    if (u < d) return !1;
    const E = Math.min(1, Math.min(1, (u - d) * 5) * Math.min(1, 0.85 + 0.07 * f) * (1 + 0.5 * (this.qEnv || 0))), p = this.dustC[s];
    let b = n, l = a;
    if (M) {
      const g = this.cell, A = M * (1 - u) * (0.6 + 0.8 * ps(t + 5, e + 9)), $ = this.o.dustScatter, y = O(this.o.dustRadial || 0);
      let _ = this.nx[s], w = this.ny[s];
      if (y > 0) {
        const C = n - this.pad - this.w / 2, v = a - this.pad - this.h / 2, D = Math.hypot(C, v) || 1;
        _ = _ * (1 - y) + C / D * y, w = w * (1 - y) + v / D * y;
        const F = Math.hypot(_, w) || 1;
        _ /= F, w /= F;
      }
      const wt = _ * A + (ps(t, e + 3) - 0.5) * Math.abs(A) * $, et = w * A + (ps(t + 3, e) - 0.5) * Math.abs(A) * $;
      b += Math.round(wt / g) * g, l += Math.round(et / g) * g;
      const rt = this.o.region === "outer", K = b - this.pad - this.w / 2, V = l - this.pad - this.h / 2, X = this.R, lt = Math.abs(K) - (this.w / 2 - X), J = Math.abs(V) - (this.h / 2 - X), j = Math.hypot(Math.max(lt, 0), Math.max(J, 0)) + Math.min(Math.max(lt, J), 0) - X, R = Math.max(0, this.o.gap || 0);
      if (rt ? j < h * 0.6 + R : j > -R) return !1;
    }
    this.pushLit(s, b, l), b += (this.cox || 0) + (this.qx || 0), l += (this.coy || 0) + (this.qy || 0);
    const r = this.ctx;
    return this.shedding && this.letGo(t, e, n - this.pad, a - this.pad) ? (this.dropped[s] || (this.dropped[s] = 1, this.shedD.push(b, l, h, p, E)), this.dust[s] = 0, !0) : (r.fillStyle = `rgba(${p >> 16 & 255},${p >> 8 & 255},${p & 255},${E.toFixed(3)})`, this.o.shape === "round" ? (r.beginPath(), r.arc(b, l, h / 2, 0, Jt), r.fill()) : r.fillRect(b - h / 2, l - h / 2, h, h), !0);
  }
}
const v0 = 0.4;
function Re(o) {
  const s = Ae[o.size] ?? Ae.md, t = (n) => {
    const a = { ...n, theme: o.theme, palette: o.colorVariant };
    return a.opacity = (typeof n.opacity == "number" ? n.opacity : 1) * Math.max(0, Math.min(1, o.strength)), o.duration != null && (a.duration = o.duration), a;
  }, e = { ...Fe, ...s.calm };
  return {
    calm: t(e),
    confused: t({ ...e, ...s.moods.confused }),
    frustrated: t({ ...e, ...s.moods.frustrated })
  };
}
function Te(o, s) {
  let t = s.confused, e = s.frustrated;
  const n = t + e;
  n > 1 && (t /= n, e /= n);
  const { calm: a, confused: i, frustrated: h } = o, M = /* @__PURE__ */ new Set([...Object.keys(a), ...Object.keys(i), ...Object.keys(h)]), m = {};
  M.forEach((u) => {
    const f = a[u], d = i[u] ?? f, E = h[u] ?? f;
    typeof f == "number" && typeof d == "number" && typeof E == "number" && !Pe.includes(u) ? m[u] = f + (d - f) * t + (E - f) * e : m[u] = e >= 0.5 ? E : t >= 0.5 ? d : f;
  });
  for (const u of ["depth", "edgeWidth", "track"])
    m[`${u}Max`] = Math.max(Number(a[u]) || 0, Number(i[u]) || 0, Number(h[u]) || 0);
  return m;
}
function E0(o, s, t = { confused: 0, frustrated: 0 }) {
  let e = Re(s);
  const n = { ...t };
  let a = { ...t }, i = Te(e, n);
  const h = b0(o, i);
  let M = 0, m = 0, u = s.success ?? null;
  h.setSuccess(u, { size: s.size });
  let f = !!s.done;
  f && h.complete();
  const d = () => {
    const p = Te(e, n), b = {};
    let l = !1;
    for (const r of Object.keys(p))
      p[r] !== i[r] && (b[r] = p[r], l = !0);
    i = p, l && h.set(b);
  }, E = (p) => {
    M = 0;
    const b = m ? Math.min(0.1, (p - m) / 1e3) : 1 / 60;
    m = p;
    const l = 1 - Math.exp(-b / v0);
    let r = !1;
    for (const g of ["confused", "frustrated"]) {
      const A = a[g] - n[g];
      Math.abs(A) > 2e-3 ? (n[g] += A * l, r = !0) : n[g] = a[g];
    }
    d(), r ? M = requestAnimationFrame(E) : m = 0;
  };
  return {
    /** New props: rebuilds the looks and applies them. */
    update(p) {
      const b = p.size !== s.size;
      s = p, e = Re(s), d(), ((p.success ?? null) !== u || b) && (u = p.success ?? null, h.setSuccess(u, { size: s.size })), !!p.done !== f && (f = !!p.done, f ? h.complete() : h.resume());
    },
    /** Where each mood's look should be; eases there. */
    setMood(p) {
      a = { ...p }, M || (M = requestAnimationFrame(E));
    },
    destroy() {
      M && cancelAnimationFrame(M), M = 0, h.destroy();
    }
  };
}
export {
  E0 as createDither
};
