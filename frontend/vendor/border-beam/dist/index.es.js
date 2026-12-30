import { jsxs as Ie, Fragment as Ze, jsx as Ce } from "react/jsx-runtime";
import { forwardRef as Je, useId as eo, useRef as te, useState as N, useEffect as C, useCallback as Ge, useMemo as Ee } from "react";
const oo = {
  sm: {
    borderRadius: 32,
    borderWidth: 1,
    width: 70,
    height: 36
  },
  md: {
    borderRadius: 16,
    borderWidth: 1
  },
  line: {
    borderRadius: 16,
    borderWidth: 1
  },
  "pulse-outside": {
    borderRadius: 16,
    borderWidth: 1
  },
  "pulse-inner": {
    borderRadius: 16,
    borderWidth: 1
  }
}, ue = {
  sm: {
    dark: {
      strokeOpacity: 0.46,
      innerOpacity: 0.24,
      bloomOpacity: 0.38,
      innerShadow: "rgba(255, 255, 255, 0.3)",
      saturation: 1.2
    },
    light: {
      strokeOpacity: 0.12,
      innerOpacity: 0.3,
      bloomOpacity: 0.16,
      innerShadow: "rgba(0, 0, 0, 0.14)",
      saturation: 1.8
    }
  },
  md: {
    dark: {
      strokeOpacity: 0.26,
      innerOpacity: 0.42,
      bloomOpacity: 0.24,
      innerShadow: "rgba(255, 255, 255, 0.27)",
      saturation: 1.2
    },
    light: {
      strokeOpacity: 0.12,
      innerOpacity: 0.26,
      bloomOpacity: 0.34,
      innerShadow: "rgba(0, 0, 0, 0.14)",
      saturation: 1.5
    }
  },
  line: {
    dark: {
      strokeOpacity: 1.14,
      innerOpacity: 0.7,
      bloomOpacity: 0.8,
      innerShadow: "rgba(255, 255, 255, 0.1)",
      saturation: 1.2
    },
    light: {
      strokeOpacity: 0.16,
      innerOpacity: 0.32,
      bloomOpacity: 0.3,
      innerShadow: "rgba(0, 0, 0, 0.14)",
      saturation: 1.95
    }
  },
  // Pulse Outside — outward-blooming breathe (ported from v5 "Breathe Outside Uncropped" / c6)
  "pulse-outside": {
    dark: {
      strokeOpacity: 0.94,
      innerOpacity: 0.34,
      bloomOpacity: 0.3,
      innerShadow: "transparent",
      saturation: 1.2,
      brightness: 1.9,
      // v5 Card 5 frames the card with a single 1px hairline (its box-shadow at
      // 0.3). Wrapped components here already supply their own ~equivalent 1px
      // border, so the beam must NOT add a second hairline on top or the edge
      // reads brighter than v5. Kept at 0 to match v5's single-hairline look.
      hairlineOpacity: 0
    },
    light: {
      strokeOpacity: 1.96,
      innerOpacity: 1.04,
      bloomOpacity: 0.42,
      innerShadow: "transparent",
      saturation: 0.6,
      brightness: 1.7,
      hairlineOpacity: 0
    }
  },
  // Pulse Inner — contained breathe (ported from v5 "Breathe" / c4)
  "pulse-inner": {
    dark: {
      strokeOpacity: 1.54,
      innerOpacity: 0.44,
      bloomOpacity: 0.66,
      innerShadow: "transparent",
      saturation: 1.2,
      brightness: 0.75
    },
    light: {
      strokeOpacity: 0.32,
      innerOpacity: 0.4,
      bloomOpacity: 0.8,
      innerShadow: "transparent",
      saturation: 0.75,
      brightness: 1.3
    }
  }
}, _o = {
  dark: { ...ue.md.dark },
  light: { ...ue.md.light }
}, B = {
  colorful: {
    border: [
      { color: "rgb(255, 50, 100)", pos: "33% -7.4%", size: "70px 40px" },
      { color: "rgb(40, 140, 255)", pos: "12% -5%", size: "60px 35px" },
      { color: "rgb(50, 200, 80)", pos: "2.1% 68.3%", size: "40px 70px" },
      { color: "rgb(30, 185, 170)", pos: "2.1% 68.3%", size: "20px 35px" },
      { color: "rgb(100, 70, 255)", pos: "74.4% 100%", size: "180px 32px" },
      { color: "rgb(40, 140, 255)", pos: "55% 100%", size: "85px 26px" },
      { color: "rgb(255, 120, 40)", pos: "93.9% 0%", size: "74px 32px" },
      { color: "rgb(240, 50, 180)", pos: "100% 27.1%", size: "26px 42px" },
      { color: "rgb(180, 40, 240)", pos: "100% 27.1%", size: "52px 48px" }
    ],
    spike: { primary: "rgb(255, 60, 80)", secondary: "rgba(40, 190, 180, 0.98)" },
    spikeLt: { primary: "rgb(200, 30, 60)", secondary: "rgb(20, 150, 140)" }
  },
  mono: {
    border: [
      { color: "rgb(180, 180, 180)", pos: "33% -7.4%", size: "70px 40px" },
      { color: "rgb(140, 140, 140)", pos: "12% -5%", size: "60px 35px" },
      { color: "rgb(160, 160, 160)", pos: "2.1% 68.3%", size: "40px 70px" },
      { color: "rgb(130, 130, 130)", pos: "2.1% 68.3%", size: "20px 35px" },
      { color: "rgb(170, 170, 170)", pos: "74.4% 100%", size: "180px 32px" },
      { color: "rgb(150, 150, 150)", pos: "55% 100%", size: "85px 26px" },
      { color: "rgb(190, 190, 190)", pos: "93.9% 0%", size: "74px 32px" },
      { color: "rgb(145, 145, 145)", pos: "100% 27.1%", size: "26px 42px" },
      { color: "rgb(165, 165, 165)", pos: "100% 27.1%", size: "52px 48px" }
    ],
    spike: { primary: "rgb(200, 200, 200)", secondary: "rgb(170, 170, 170)" },
    spikeLt: { primary: "rgb(80, 80, 80)", secondary: "rgb(120, 120, 120)" }
  },
  ocean: {
    border: [
      { color: "rgb(100, 80, 220)", pos: "33% -7.4%", size: "70px 40px" },
      { color: "rgb(60, 120, 255)", pos: "12% -5%", size: "60px 35px" },
      { color: "rgb(80, 100, 200)", pos: "2.1% 68.3%", size: "40px 70px" },
      { color: "rgb(50, 140, 220)", pos: "2.1% 68.3%", size: "20px 35px" },
      { color: "rgb(120, 80, 255)", pos: "74.4% 100%", size: "180px 32px" },
      { color: "rgb(70, 130, 255)", pos: "55% 100%", size: "85px 26px" },
      { color: "rgb(140, 100, 240)", pos: "93.9% 0%", size: "74px 32px" },
      { color: "rgb(90, 110, 230)", pos: "100% 27.1%", size: "26px 42px" },
      { color: "rgb(130, 70, 255)", pos: "100% 27.1%", size: "52px 48px" }
    ],
    spike: { primary: "rgb(100, 120, 255)", secondary: "rgba(130, 100, 220, 0.98)" },
    spikeLt: { primary: "rgb(60, 60, 180)", secondary: "rgb(80, 100, 200)" }
  },
  sunset: {
    border: [
      { color: "rgb(255, 80, 50)", pos: "33% -7.4%", size: "70px 40px" },
      { color: "rgb(255, 160, 40)", pos: "12% -5%", size: "60px 35px" },
      { color: "rgb(255, 120, 60)", pos: "2.1% 68.3%", size: "40px 70px" },
      { color: "rgb(255, 200, 50)", pos: "2.1% 68.3%", size: "20px 35px" },
      { color: "rgb(255, 100, 80)", pos: "74.4% 100%", size: "180px 32px" },
      { color: "rgb(255, 180, 60)", pos: "55% 100%", size: "85px 26px" },
      { color: "rgb(255, 60, 60)", pos: "93.9% 0%", size: "74px 32px" },
      { color: "rgb(255, 140, 50)", pos: "100% 27.1%", size: "26px 42px" },
      { color: "rgb(255, 90, 70)", pos: "100% 27.1%", size: "52px 48px" }
    ],
    spike: { primary: "rgb(255, 140, 80)", secondary: "rgba(255, 100, 60, 0.98)" },
    spikeLt: { primary: "rgb(200, 80, 40)", secondary: "rgb(220, 120, 30)" }
  },
  forest: {
    border: [
      { color: "rgb(46, 160, 90)", pos: "33% -7.4%", size: "70px 40px" },
      { color: "rgb(30, 190, 120)", pos: "12% -5%", size: "60px 35px" },
      { color: "rgb(70, 180, 70)", pos: "2.1% 68.3%", size: "40px 70px" },
      { color: "rgb(20, 150, 130)", pos: "2.1% 68.3%", size: "20px 35px" },
      { color: "rgb(90, 200, 80)", pos: "74.4% 100%", size: "180px 32px" },
      { color: "rgb(40, 170, 110)", pos: "55% 100%", size: "85px 26px" },
      { color: "rgb(120, 210, 70)", pos: "93.9% 0%", size: "74px 32px" },
      { color: "rgb(35, 145, 100)", pos: "100% 27.1%", size: "26px 42px" },
      { color: "rgb(60, 195, 140)", pos: "100% 27.1%", size: "52px 48px" }
    ],
    spike: { primary: "rgb(46, 160, 90)", secondary: "rgba(30, 190, 120,, 0.98)" },
    spikeLt: { primary: "rgb(33, 115, 65)", secondary: "rgb(22, 137, 86)" }
  },
  candy: {
    border: [
      { color: "rgb(240, 70, 170)", pos: "33% -7.4%", size: "70px 40px" },
      { color: "rgb(255, 90, 140)", pos: "12% -5%", size: "60px 35px" },
      { color: "rgb(215, 60, 200)", pos: "2.1% 68.3%", size: "40px 70px" },
      { color: "rgb(255, 110, 180)", pos: "2.1% 68.3%", size: "20px 35px" },
      { color: "rgb(200, 80, 240)", pos: "74.4% 100%", size: "180px 32px" },
      { color: "rgb(250, 60, 150)", pos: "55% 100%", size: "85px 26px" },
      { color: "rgb(230, 120, 220)", pos: "93.9% 0%", size: "74px 32px" },
      { color: "rgb(245, 85, 165)", pos: "100% 27.1%", size: "26px 42px" },
      { color: "rgb(210, 70, 230)", pos: "100% 27.1%", size: "52px 48px" }
    ],
    spike: { primary: "rgb(240, 70, 170)", secondary: "rgba(255, 90, 140,, 0.98)" },
    spikeLt: { primary: "rgb(173, 50, 122)", secondary: "rgb(184, 65, 101)" }
  },
  ice: {
    border: [
      { color: "rgb(90, 200, 240)", pos: "33% -7.4%", size: "70px 40px" },
      { color: "rgb(60, 175, 230)", pos: "12% -5%", size: "60px 35px" },
      { color: "rgb(130, 220, 250)", pos: "2.1% 68.3%", size: "40px 70px" },
      { color: "rgb(70, 190, 215)", pos: "2.1% 68.3%", size: "20px 35px" },
      { color: "rgb(110, 210, 255)", pos: "74.4% 100%", size: "180px 32px" },
      { color: "rgb(50, 165, 220)", pos: "55% 100%", size: "85px 26px" },
      { color: "rgb(150, 230, 250)", pos: "93.9% 0%", size: "74px 32px" },
      { color: "rgb(85, 195, 235)", pos: "100% 27.1%", size: "26px 42px" },
      { color: "rgb(65, 180, 245)", pos: "100% 27.1%", size: "52px 48px" }
    ],
    spike: { primary: "rgb(90, 200, 240)", secondary: "rgba(60, 175, 230,, 0.98)" },
    spikeLt: { primary: "rgb(65, 144, 173)", secondary: "rgb(43, 126, 166)" }
  },
  gold: {
    border: [
      { color: "rgb(240, 190, 60)", pos: "33% -7.4%", size: "70px 40px" },
      { color: "rgb(255, 210, 90)", pos: "12% -5%", size: "60px 35px" },
      { color: "rgb(225, 165, 40)", pos: "2.1% 68.3%", size: "40px 70px" },
      { color: "rgb(250, 200, 70)", pos: "2.1% 68.3%", size: "20px 35px" },
      { color: "rgb(255, 225, 120)", pos: "74.4% 100%", size: "180px 32px" },
      { color: "rgb(230, 175, 50)", pos: "55% 100%", size: "85px 26px" },
      { color: "rgb(245, 205, 85)", pos: "93.9% 0%", size: "74px 32px" },
      { color: "rgb(215, 155, 35)", pos: "100% 27.1%", size: "26px 42px" },
      { color: "rgb(255, 215, 100)", pos: "100% 27.1%", size: "52px 48px" }
    ],
    spike: { primary: "rgb(240, 190, 60)", secondary: "rgba(255, 210, 90,, 0.98)" },
    spikeLt: { primary: "rgb(173, 137, 43)", secondary: "rgb(184, 151, 65)" }
  }
}, Be = {
  colorful: {
    border: [
      { color: "rgb(50, 200, 80)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgb(30, 185, 170)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgb(255, 120, 40)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgb(100, 70, 255)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgb(240, 50, 180)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgb(180, 40, 240)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgb(40, 140, 255)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgb(255, 50, 100)", pos: "100% 27%", size: "11px 12px" }
    ],
    inner: [
      { color: "rgba(50, 200, 80, 0.5)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgba(30, 185, 170, 0.45)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgba(255, 120, 40, 0.35)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgba(100, 70, 255, 0.35)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgba(240, 50, 180, 0.3)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgba(180, 40, 240, 0.4)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgba(40, 140, 255, 0.3)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgba(255, 50, 100, 0.3)", pos: "100% 27%", size: "11px 12px" }
    ]
  },
  mono: {
    border: [
      { color: "rgb(160, 160, 160)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgb(140, 140, 140)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgb(180, 180, 180)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgb(150, 150, 150)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgb(170, 170, 170)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgb(155, 155, 155)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgb(145, 145, 145)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgb(165, 165, 165)", pos: "100% 27%", size: "11px 12px" }
    ],
    inner: [
      { color: "rgba(160, 160, 160, 0.25)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgba(140, 140, 140, 0.22)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgba(180, 180, 180, 0.17)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgba(150, 150, 150, 0.17)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgba(170, 170, 170, 0.15)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgba(155, 155, 155, 0.20)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgba(145, 145, 145, 0.15)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgba(165, 165, 165, 0.15)", pos: "100% 27%", size: "11px 12px" }
    ]
  },
  ocean: {
    border: [
      { color: "rgb(60, 140, 200)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgb(50, 120, 180)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgb(100, 80, 220)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgb(80, 100, 255)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgb(120, 70, 240)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgb(90, 80, 220)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgb(70, 110, 255)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgb(110, 90, 230)", pos: "100% 27%", size: "11px 12px" }
    ],
    inner: [
      { color: "rgba(60, 140, 200, 0.5)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgba(50, 120, 180, 0.45)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgba(100, 80, 220, 0.35)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgba(80, 100, 255, 0.35)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgba(120, 70, 240, 0.3)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgba(90, 80, 220, 0.4)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgba(70, 110, 255, 0.3)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgba(110, 90, 230, 0.3)", pos: "100% 27%", size: "11px 12px" }
    ]
  },
  sunset: {
    border: [
      { color: "rgb(255, 180, 50)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgb(255, 150, 40)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgb(255, 80, 60)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgb(255, 100, 80)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgb(255, 60, 80)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgb(255, 120, 60)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgb(255, 200, 50)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgb(255, 90, 70)", pos: "100% 27%", size: "11px 12px" }
    ],
    inner: [
      { color: "rgba(255, 180, 50, 0.5)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgba(255, 150, 40, 0.45)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgba(255, 80, 60, 0.35)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgba(255, 100, 80, 0.35)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgba(255, 60, 80, 0.3)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgba(255, 120, 60, 0.4)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgba(255, 200, 50, 0.3)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgba(255, 90, 70, 0.3)", pos: "100% 27%", size: "11px 12px" }
    ]
  },
  forest: {
    border: [
      { color: "rgb(46, 160, 90)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgb(30, 190, 120)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgb(70, 180, 70)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgb(20, 150, 130)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgb(90, 200, 80)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgb(40, 170, 110)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgb(120, 210, 70)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgb(35, 145, 100)", pos: "100% 27%", size: "11px 12px" }
    ],
    inner: [
      { color: "rgba(60, 195, 140,, 0.5)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgba(46, 160, 90,, 0.45)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgba(30, 190, 120,, 0.35)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgba(70, 180, 70,, 0.35)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgba(20, 150, 130,, 0.3)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgba(90, 200, 80,, 0.4)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgba(40, 170, 110,, 0.3)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgba(120, 210, 70,, 0.3)", pos: "100% 27%", size: "11px 12px" }
    ]
  },
  candy: {
    border: [
      { color: "rgb(240, 70, 170)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgb(255, 90, 140)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgb(215, 60, 200)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgb(255, 110, 180)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgb(200, 80, 240)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgb(250, 60, 150)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgb(230, 120, 220)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgb(245, 85, 165)", pos: "100% 27%", size: "11px 12px" }
    ],
    inner: [
      { color: "rgba(210, 70, 230,, 0.5)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgba(240, 70, 170,, 0.45)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgba(255, 90, 140,, 0.35)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgba(215, 60, 200,, 0.35)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgba(255, 110, 180,, 0.3)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgba(200, 80, 240,, 0.4)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgba(250, 60, 150,, 0.3)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgba(230, 120, 220,, 0.3)", pos: "100% 27%", size: "11px 12px" }
    ]
  },
  ice: {
    border: [
      { color: "rgb(90, 200, 240)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgb(60, 175, 230)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgb(130, 220, 250)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgb(70, 190, 215)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgb(110, 210, 255)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgb(50, 165, 220)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgb(150, 230, 250)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgb(85, 195, 235)", pos: "100% 27%", size: "11px 12px" }
    ],
    inner: [
      { color: "rgba(65, 180, 245,, 0.5)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgba(90, 200, 240,, 0.45)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgba(60, 175, 230,, 0.35)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgba(130, 220, 250,, 0.35)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgba(70, 190, 215,, 0.3)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgba(110, 210, 255,, 0.4)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgba(50, 165, 220,, 0.3)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgba(150, 230, 250,, 0.3)", pos: "100% 27%", size: "11px 12px" }
    ]
  },
  gold: {
    border: [
      { color: "rgb(240, 190, 60)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgb(255, 210, 90)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgb(225, 165, 40)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgb(250, 200, 70)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgb(255, 225, 120)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgb(230, 175, 50)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgb(245, 205, 85)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgb(215, 155, 35)", pos: "100% 27%", size: "11px 12px" }
    ],
    inner: [
      { color: "rgba(255, 215, 100,, 0.5)", pos: "2% 68%", size: "9px 18px" },
      { color: "rgba(240, 190, 60,, 0.45)", pos: "2% 68%", size: "4px 8px" },
      { color: "rgba(255, 210, 90,, 0.35)", pos: "72% -3%", size: "59px 9px" },
      { color: "rgba(225, 165, 40,, 0.35)", pos: "74% 100%", size: "42px 7px" },
      { color: "rgba(250, 200, 70,, 0.3)", pos: "100% 27%", size: "10px 17px" },
      { color: "rgba(255, 225, 120,, 0.4)", pos: "100% 27%", size: "10px 18px" },
      { color: "rgba(230, 175, 50,, 0.3)", pos: "100% 27%", size: "5px 10px" },
      { color: "rgba(245, 205, 85,, 0.3)", pos: "100% 27%", size: "11px 12px" }
    ]
  }
};
function ro(r) {
  return Be[r].border.map((o) => `radial-gradient(ellipse ${o.size} at ${o.pos}, ${o.color}, transparent)`).join(`,
    `);
}
function ao(r) {
  return Be[r].inner.map((o) => `radial-gradient(ellipse ${o.size} at ${o.pos}, ${o.color}, transparent)`).join(`,
    `);
}
function to(r) {
  return B[r].border.map((o) => `radial-gradient(ellipse ${o.size} at ${o.pos}, ${o.color}, transparent)`).join(`,
    `);
}
function so(r) {
  const e = B[r], o = r === "mono" ? 0.225 : 0.45;
  return e.border.map((a) => {
    const t = a.color.replace("rgb(", "rgba(").replace(")", `, ${o})`);
    return `radial-gradient(ellipse ${a.size.split(" ").map((i) => {
      const c = parseInt(i);
      return `${Math.round(c * 0.9)}px`;
    }).join(" ")} at ${a.pos}, ${t}, transparent)`;
  }).join(`,
    `);
}
function io(r, e) {
  const o = B[r];
  return e ? o.spike : o.spikeLt;
}
const no = {
  colorful: {
    dark: [
      { color: "rgb(255, 50, 100)", sizeW: 36, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(40, 180, 220)", sizeW: 30, sizeH: 32, offsetX: 39, offsetY: 0 },
      { color: "rgb(50, 200, 80)", sizeW: 33, sizeH: 28, offsetX: -36, offsetY: 2 },
      { color: "rgb(180, 40, 240)", sizeW: 29, sizeH: 34, offsetX: -54, offsetY: 0 },
      { color: "rgb(255, 160, 30)", sizeW: 27, sizeH: 30, offsetX: 51, offsetY: -1 },
      { color: "rgb(100, 70, 255)", sizeW: 36, sizeH: 24, offsetX: 21, offsetY: 1 },
      { color: "rgb(40, 140, 255)", sizeW: 30, sizeH: 22, offsetX: -21, offsetY: 0 },
      { color: "rgb(240, 50, 180)", sizeW: 25, sizeH: 28, offsetX: 66, offsetY: 1 },
      { color: "rgb(30, 185, 170)", sizeW: 23, sizeH: 30, offsetX: -66, offsetY: -1 }
    ],
    light: [
      { color: "rgb(255, 50, 100)", sizeW: 45, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(40, 140, 255)", sizeW: 35, sizeH: 32, offsetX: 65, offsetY: 0 },
      { color: "rgb(50, 200, 80)", sizeW: 40, sizeH: 28, offsetX: -60, offsetY: 2 },
      { color: "rgb(180, 40, 240)", sizeW: 35, sizeH: 34, offsetX: -90, offsetY: 0 },
      { color: "rgb(30, 185, 170)", sizeW: 38, sizeH: 30, offsetX: 85, offsetY: -1 },
      { color: "rgb(100, 70, 255)", sizeW: 50, sizeH: 24, offsetX: 35, offsetY: 1 },
      { color: "rgb(40, 140, 255)", sizeW: 40, sizeH: 22, offsetX: -35, offsetY: 0 },
      { color: "rgb(255, 120, 40)", sizeW: 35, sizeH: 28, offsetX: 110, offsetY: 1 },
      { color: "rgb(240, 50, 180)", sizeW: 30, sizeH: 30, offsetX: -110, offsetY: -1 }
    ]
  },
  mono: {
    dark: [
      { color: "rgb(200, 200, 200)", sizeW: 36, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(170, 170, 170)", sizeW: 30, sizeH: 32, offsetX: 39, offsetY: 0 },
      { color: "rgb(155, 155, 155)", sizeW: 33, sizeH: 28, offsetX: -36, offsetY: 2 },
      { color: "rgb(185, 185, 185)", sizeW: 29, sizeH: 34, offsetX: -54, offsetY: 0 },
      { color: "rgb(165, 165, 165)", sizeW: 27, sizeH: 30, offsetX: 51, offsetY: -1 },
      { color: "rgb(180, 180, 180)", sizeW: 36, sizeH: 24, offsetX: 21, offsetY: 1 },
      { color: "rgb(160, 160, 160)", sizeW: 30, sizeH: 22, offsetX: -21, offsetY: 0 },
      { color: "rgb(175, 175, 175)", sizeW: 25, sizeH: 28, offsetX: 66, offsetY: 1 },
      { color: "rgb(190, 190, 190)", sizeW: 23, sizeH: 30, offsetX: -66, offsetY: -1 }
    ],
    light: [
      { color: "rgb(100, 100, 100)", sizeW: 45, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(80, 80, 80)", sizeW: 35, sizeH: 32, offsetX: 65, offsetY: 0 },
      { color: "rgb(90, 90, 90)", sizeW: 40, sizeH: 28, offsetX: -60, offsetY: 2 },
      { color: "rgb(70, 70, 70)", sizeW: 35, sizeH: 34, offsetX: -90, offsetY: 0 },
      { color: "rgb(85, 85, 85)", sizeW: 38, sizeH: 30, offsetX: 85, offsetY: -1 },
      { color: "rgb(95, 95, 95)", sizeW: 50, sizeH: 24, offsetX: 35, offsetY: 1 },
      { color: "rgb(75, 75, 75)", sizeW: 40, sizeH: 22, offsetX: -35, offsetY: 0 },
      { color: "rgb(105, 105, 105)", sizeW: 35, sizeH: 28, offsetX: 110, offsetY: 1 },
      { color: "rgb(65, 65, 65)", sizeW: 30, sizeH: 30, offsetX: -110, offsetY: -1 }
    ]
  },
  ocean: {
    dark: [
      { color: "rgb(100, 80, 220)", sizeW: 36, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(60, 120, 255)", sizeW: 30, sizeH: 32, offsetX: 39, offsetY: 0 },
      { color: "rgb(80, 100, 200)", sizeW: 33, sizeH: 28, offsetX: -36, offsetY: 2 },
      { color: "rgb(130, 70, 255)", sizeW: 29, sizeH: 34, offsetX: -54, offsetY: 0 },
      { color: "rgb(70, 130, 255)", sizeW: 27, sizeH: 30, offsetX: 51, offsetY: -1 },
      { color: "rgb(120, 80, 255)", sizeW: 36, sizeH: 24, offsetX: 21, offsetY: 1 },
      { color: "rgb(90, 110, 230)", sizeW: 30, sizeH: 22, offsetX: -21, offsetY: 0 },
      { color: "rgb(110, 90, 240)", sizeW: 25, sizeH: 28, offsetX: 66, offsetY: 1 },
      { color: "rgb(140, 100, 255)", sizeW: 23, sizeH: 30, offsetX: -66, offsetY: -1 }
    ],
    light: [
      { color: "rgb(80, 60, 200)", sizeW: 45, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(50, 100, 220)", sizeW: 35, sizeH: 32, offsetX: 65, offsetY: 0 },
      { color: "rgb(70, 90, 190)", sizeW: 40, sizeH: 28, offsetX: -60, offsetY: 2 },
      { color: "rgb(110, 60, 220)", sizeW: 35, sizeH: 34, offsetX: -90, offsetY: 0 },
      { color: "rgb(60, 110, 230)", sizeW: 38, sizeH: 30, offsetX: 85, offsetY: -1 },
      { color: "rgb(100, 70, 240)", sizeW: 50, sizeH: 24, offsetX: 35, offsetY: 1 },
      { color: "rgb(80, 100, 210)", sizeW: 40, sizeH: 22, offsetX: -35, offsetY: 0 },
      { color: "rgb(90, 80, 225)", sizeW: 35, sizeH: 28, offsetX: 110, offsetY: 1 },
      { color: "rgb(120, 90, 245)", sizeW: 30, sizeH: 30, offsetX: -110, offsetY: -1 }
    ]
  },
  sunset: {
    dark: [
      { color: "rgb(255, 100, 60)", sizeW: 36, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(255, 180, 50)", sizeW: 30, sizeH: 32, offsetX: 39, offsetY: 0 },
      { color: "rgb(255, 140, 70)", sizeW: 33, sizeH: 28, offsetX: -36, offsetY: 2 },
      { color: "rgb(255, 80, 80)", sizeW: 29, sizeH: 34, offsetX: -54, offsetY: 0 },
      { color: "rgb(255, 200, 60)", sizeW: 27, sizeH: 30, offsetX: 51, offsetY: -1 },
      { color: "rgb(255, 120, 50)", sizeW: 36, sizeH: 24, offsetX: 21, offsetY: 1 },
      { color: "rgb(255, 160, 80)", sizeW: 30, sizeH: 22, offsetX: -21, offsetY: 0 },
      { color: "rgb(255, 90, 60)", sizeW: 25, sizeH: 28, offsetX: 66, offsetY: 1 },
      { color: "rgb(255, 70, 70)", sizeW: 23, sizeH: 30, offsetX: -66, offsetY: -1 }
    ],
    light: [
      { color: "rgb(220, 80, 40)", sizeW: 45, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(230, 150, 30)", sizeW: 35, sizeH: 32, offsetX: 65, offsetY: 0 },
      { color: "rgb(210, 110, 50)", sizeW: 40, sizeH: 28, offsetX: -60, offsetY: 2 },
      { color: "rgb(200, 60, 60)", sizeW: 35, sizeH: 34, offsetX: -90, offsetY: 0 },
      { color: "rgb(220, 170, 40)", sizeW: 38, sizeH: 30, offsetX: 85, offsetY: -1 },
      { color: "rgb(210, 100, 30)", sizeW: 50, sizeH: 24, offsetX: 35, offsetY: 1 },
      { color: "rgb(230, 130, 60)", sizeW: 40, sizeH: 22, offsetX: -35, offsetY: 0 },
      { color: "rgb(190, 70, 50)", sizeW: 35, sizeH: 28, offsetX: 110, offsetY: 1 },
      { color: "rgb(180, 50, 50)", sizeW: 30, sizeH: 30, offsetX: -110, offsetY: -1 }
    ]
  },
  forest: {
    dark: [
      { color: "rgb(46, 160, 90)", sizeW: 36, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(30, 190, 120)", sizeW: 30, sizeH: 32, offsetX: 39, offsetY: 0 },
      { color: "rgb(70, 180, 70)", sizeW: 33, sizeH: 28, offsetX: -36, offsetY: 2 },
      { color: "rgb(20, 150, 130)", sizeW: 29, sizeH: 34, offsetX: -54, offsetY: 0 },
      { color: "rgb(90, 200, 80)", sizeW: 27, sizeH: 30, offsetX: 51, offsetY: -1 },
      { color: "rgb(40, 170, 110)", sizeW: 36, sizeH: 24, offsetX: 21, offsetY: 1 },
      { color: "rgb(120, 210, 70)", sizeW: 30, sizeH: 22, offsetX: -21, offsetY: 0 },
      { color: "rgb(35, 145, 100)", sizeW: 25, sizeH: 28, offsetX: 66, offsetY: 1 },
      { color: "rgb(60, 195, 140)", sizeW: 23, sizeH: 30, offsetX: -66, offsetY: -1 }
    ],
    light: [
      { color: "rgb(33, 115, 65)", sizeW: 45, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(22, 137, 86)", sizeW: 35, sizeH: 32, offsetX: 65, offsetY: 0 },
      { color: "rgb(50, 130, 50)", sizeW: 40, sizeH: 28, offsetX: -60, offsetY: 2 },
      { color: "rgb(14, 108, 94)", sizeW: 35, sizeH: 34, offsetX: -90, offsetY: 0 },
      { color: "rgb(65, 144, 58)", sizeW: 38, sizeH: 30, offsetX: 85, offsetY: -1 },
      { color: "rgb(29, 122, 79)", sizeW: 50, sizeH: 24, offsetX: 35, offsetY: 1 },
      { color: "rgb(86, 151, 50)", sizeW: 40, sizeH: 22, offsetX: -35, offsetY: 0 },
      { color: "rgb(25, 104, 72)", sizeW: 35, sizeH: 28, offsetX: 110, offsetY: 1 },
      { color: "rgb(43, 140, 101)", sizeW: 30, sizeH: 30, offsetX: -110, offsetY: -1 }
    ]
  },
  candy: {
    dark: [
      { color: "rgb(240, 70, 170)", sizeW: 36, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(255, 90, 140)", sizeW: 30, sizeH: 32, offsetX: 39, offsetY: 0 },
      { color: "rgb(215, 60, 200)", sizeW: 33, sizeH: 28, offsetX: -36, offsetY: 2 },
      { color: "rgb(255, 110, 180)", sizeW: 29, sizeH: 34, offsetX: -54, offsetY: 0 },
      { color: "rgb(200, 80, 240)", sizeW: 27, sizeH: 30, offsetX: 51, offsetY: -1 },
      { color: "rgb(250, 60, 150)", sizeW: 36, sizeH: 24, offsetX: 21, offsetY: 1 },
      { color: "rgb(230, 120, 220)", sizeW: 30, sizeH: 22, offsetX: -21, offsetY: 0 },
      { color: "rgb(245, 85, 165)", sizeW: 25, sizeH: 28, offsetX: 66, offsetY: 1 },
      { color: "rgb(210, 70, 230)", sizeW: 23, sizeH: 30, offsetX: -66, offsetY: -1 }
    ],
    light: [
      { color: "rgb(173, 50, 122)", sizeW: 45, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(184, 65, 101)", sizeW: 35, sizeH: 32, offsetX: 65, offsetY: 0 },
      { color: "rgb(155, 43, 144)", sizeW: 40, sizeH: 28, offsetX: -60, offsetY: 2 },
      { color: "rgb(184, 79, 130)", sizeW: 35, sizeH: 34, offsetX: -90, offsetY: 0 },
      { color: "rgb(144, 58, 173)", sizeW: 38, sizeH: 30, offsetX: 85, offsetY: -1 },
      { color: "rgb(180, 43, 108)", sizeW: 50, sizeH: 24, offsetX: 35, offsetY: 1 },
      { color: "rgb(166, 86, 158)", sizeW: 40, sizeH: 22, offsetX: -35, offsetY: 0 },
      { color: "rgb(176, 61, 119)", sizeW: 35, sizeH: 28, offsetX: 110, offsetY: 1 },
      { color: "rgb(151, 50, 166)", sizeW: 30, sizeH: 30, offsetX: -110, offsetY: -1 }
    ]
  },
  ice: {
    dark: [
      { color: "rgb(90, 200, 240)", sizeW: 36, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(60, 175, 230)", sizeW: 30, sizeH: 32, offsetX: 39, offsetY: 0 },
      { color: "rgb(130, 220, 250)", sizeW: 33, sizeH: 28, offsetX: -36, offsetY: 2 },
      { color: "rgb(70, 190, 215)", sizeW: 29, sizeH: 34, offsetX: -54, offsetY: 0 },
      { color: "rgb(110, 210, 255)", sizeW: 27, sizeH: 30, offsetX: 51, offsetY: -1 },
      { color: "rgb(50, 165, 220)", sizeW: 36, sizeH: 24, offsetX: 21, offsetY: 1 },
      { color: "rgb(150, 230, 250)", sizeW: 30, sizeH: 22, offsetX: -21, offsetY: 0 },
      { color: "rgb(85, 195, 235)", sizeW: 25, sizeH: 28, offsetX: 66, offsetY: 1 },
      { color: "rgb(65, 180, 245)", sizeW: 23, sizeH: 30, offsetX: -66, offsetY: -1 }
    ],
    light: [
      { color: "rgb(65, 144, 173)", sizeW: 45, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(43, 126, 166)", sizeW: 35, sizeH: 32, offsetX: 65, offsetY: 0 },
      { color: "rgb(94, 158, 180)", sizeW: 40, sizeH: 28, offsetX: -60, offsetY: 2 },
      { color: "rgb(50, 137, 155)", sizeW: 35, sizeH: 34, offsetX: -90, offsetY: 0 },
      { color: "rgb(79, 151, 184)", sizeW: 38, sizeH: 30, offsetX: 85, offsetY: -1 },
      { color: "rgb(36, 119, 158)", sizeW: 50, sizeH: 24, offsetX: 35, offsetY: 1 },
      { color: "rgb(108, 166, 180)", sizeW: 40, sizeH: 22, offsetX: -35, offsetY: 0 },
      { color: "rgb(61, 140, 169)", sizeW: 35, sizeH: 28, offsetX: 110, offsetY: 1 },
      { color: "rgb(47, 130, 176)", sizeW: 30, sizeH: 30, offsetX: -110, offsetY: -1 }
    ]
  },
  gold: {
    dark: [
      { color: "rgb(240, 190, 60)", sizeW: 36, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(255, 210, 90)", sizeW: 30, sizeH: 32, offsetX: 39, offsetY: 0 },
      { color: "rgb(225, 165, 40)", sizeW: 33, sizeH: 28, offsetX: -36, offsetY: 2 },
      { color: "rgb(250, 200, 70)", sizeW: 29, sizeH: 34, offsetX: -54, offsetY: 0 },
      { color: "rgb(255, 225, 120)", sizeW: 27, sizeH: 30, offsetX: 51, offsetY: -1 },
      { color: "rgb(230, 175, 50)", sizeW: 36, sizeH: 24, offsetX: 21, offsetY: 1 },
      { color: "rgb(245, 205, 85)", sizeW: 30, sizeH: 22, offsetX: -21, offsetY: 0 },
      { color: "rgb(215, 155, 35)", sizeW: 25, sizeH: 28, offsetX: 66, offsetY: 1 },
      { color: "rgb(255, 215, 100)", sizeW: 23, sizeH: 30, offsetX: -66, offsetY: -1 }
    ],
    light: [
      { color: "rgb(173, 137, 43)", sizeW: 45, sizeH: 36, offsetX: 0, offsetY: 2 },
      { color: "rgb(184, 151, 65)", sizeW: 35, sizeH: 32, offsetX: 65, offsetY: 0 },
      { color: "rgb(162, 119, 29)", sizeW: 40, sizeH: 28, offsetX: -60, offsetY: 2 },
      { color: "rgb(180, 144, 50)", sizeW: 35, sizeH: 34, offsetX: -90, offsetY: 0 },
      { color: "rgb(184, 162, 86)", sizeW: 38, sizeH: 30, offsetX: 85, offsetY: -1 },
      { color: "rgb(166, 126, 36)", sizeW: 50, sizeH: 24, offsetX: 35, offsetY: 1 },
      { color: "rgb(176, 148, 61)", sizeW: 40, sizeH: 22, offsetX: -35, offsetY: 0 },
      { color: "rgb(155, 112, 25)", sizeW: 35, sizeH: 28, offsetX: 110, offsetY: 1 },
      { color: "rgb(184, 155, 72)", sizeW: 30, sizeH: 30, offsetX: -110, offsetY: -1 }
    ]
  }
};
function co(r, e, o) {
  return no[r][e ? "dark" : "light"].map((t) => {
    const s = t.offsetX === 0 ? "" : t.offsetX > 0 ? ` + ${t.offsetX}px` : ` - ${Math.abs(t.offsetX)}px`, i = t.offsetY === 0 ? "" : t.offsetY > 0 ? ` + ${t.offsetY}px` : ` - ${Math.abs(t.offsetY)}px`;
    return `radial-gradient(ellipse calc(${t.sizeW}px * var(--beam-w-${o})) calc(${t.sizeH}px * var(--beam-h-${o})) at calc(var(--beam-x-${o}) * 100%${s}) calc(100%${i}), ${t.color}, transparent)`;
  }).join(`,
       `);
}
const lo = {
  colorful: [
    { color: "rgba(255, 50, 100, 0.48)", sizeW: 33, sizeH: 30, offsetX: 0, offsetY: 0 },
    { color: "rgba(40, 180, 220, 0.42)", sizeW: 24, sizeH: 26, offsetX: 39, offsetY: -3 },
    { color: "rgba(50, 200, 80, 0.48)", sizeW: 27, sizeH: 24, offsetX: -36, offsetY: 0 },
    { color: "rgba(180, 40, 240, 0.42)", sizeW: 23, sizeH: 28, offsetX: -54, offsetY: -2 },
    { color: "rgba(255, 160, 30, 0.50)", sizeW: 24, sizeH: 24, offsetX: 51, offsetY: -1 },
    { color: "rgba(100, 70, 255, 0.45)", sizeW: 30, sizeH: 20, offsetX: 21, offsetY: 0 },
    { color: "rgba(40, 140, 255, 0.40)", sizeW: 25, sizeH: 18, offsetX: -21, offsetY: -2 },
    { color: "rgba(240, 50, 180, 0.45)", sizeW: 21, sizeH: 24, offsetX: 66, offsetY: 0 },
    { color: "rgba(30, 185, 170, 0.52)", sizeW: 18, sizeH: 26, offsetX: -66, offsetY: -1 }
  ],
  mono: [
    { color: "rgba(200, 200, 200, 0.48)", sizeW: 33, sizeH: 30, offsetX: 0, offsetY: 0 },
    { color: "rgba(170, 170, 170, 0.42)", sizeW: 24, sizeH: 26, offsetX: 39, offsetY: -3 },
    { color: "rgba(155, 155, 155, 0.48)", sizeW: 27, sizeH: 24, offsetX: -36, offsetY: 0 },
    { color: "rgba(185, 185, 185, 0.42)", sizeW: 23, sizeH: 28, offsetX: -54, offsetY: -2 },
    { color: "rgba(165, 165, 165, 0.50)", sizeW: 24, sizeH: 24, offsetX: 51, offsetY: -1 },
    { color: "rgba(180, 180, 180, 0.45)", sizeW: 30, sizeH: 20, offsetX: 21, offsetY: 0 },
    { color: "rgba(160, 160, 160, 0.40)", sizeW: 25, sizeH: 18, offsetX: -21, offsetY: -2 },
    { color: "rgba(175, 175, 175, 0.45)", sizeW: 21, sizeH: 24, offsetX: 66, offsetY: 0 },
    { color: "rgba(190, 190, 190, 0.52)", sizeW: 18, sizeH: 26, offsetX: -66, offsetY: -1 }
  ],
  ocean: [
    { color: "rgba(100, 80, 220, 0.48)", sizeW: 33, sizeH: 30, offsetX: 0, offsetY: 0 },
    { color: "rgba(60, 120, 255, 0.42)", sizeW: 24, sizeH: 26, offsetX: 39, offsetY: -3 },
    { color: "rgba(80, 100, 200, 0.48)", sizeW: 27, sizeH: 24, offsetX: -36, offsetY: 0 },
    { color: "rgba(130, 70, 255, 0.42)", sizeW: 23, sizeH: 28, offsetX: -54, offsetY: -2 },
    { color: "rgba(70, 130, 255, 0.50)", sizeW: 24, sizeH: 24, offsetX: 51, offsetY: -1 },
    { color: "rgba(120, 80, 255, 0.45)", sizeW: 30, sizeH: 20, offsetX: 21, offsetY: 0 },
    { color: "rgba(90, 110, 230, 0.40)", sizeW: 25, sizeH: 18, offsetX: -21, offsetY: -2 },
    { color: "rgba(110, 90, 240, 0.45)", sizeW: 21, sizeH: 24, offsetX: 66, offsetY: 0 },
    { color: "rgba(140, 100, 255, 0.52)", sizeW: 18, sizeH: 26, offsetX: -66, offsetY: -1 }
  ],
  sunset: [
    { color: "rgba(255, 100, 60, 0.48)", sizeW: 33, sizeH: 30, offsetX: 0, offsetY: 0 },
    { color: "rgba(255, 180, 50, 0.42)", sizeW: 24, sizeH: 26, offsetX: 39, offsetY: -3 },
    { color: "rgba(255, 140, 70, 0.48)", sizeW: 27, sizeH: 24, offsetX: -36, offsetY: 0 },
    { color: "rgba(255, 80, 80, 0.42)", sizeW: 23, sizeH: 28, offsetX: -54, offsetY: -2 },
    { color: "rgba(255, 200, 60, 0.50)", sizeW: 24, sizeH: 24, offsetX: 51, offsetY: -1 },
    { color: "rgba(255, 120, 50, 0.45)", sizeW: 30, sizeH: 20, offsetX: 21, offsetY: 0 },
    { color: "rgba(255, 160, 80, 0.40)", sizeW: 25, sizeH: 18, offsetX: -21, offsetY: -2 },
    { color: "rgba(255, 90, 60, 0.45)", sizeW: 21, sizeH: 24, offsetX: 66, offsetY: 0 },
    { color: "rgba(255, 70, 70, 0.52)", sizeW: 18, sizeH: 26, offsetX: -66, offsetY: -1 }
  ],
  forest: [
    { color: "rgba(46, 160, 90,, 0.48)", sizeW: 33, sizeH: 30, offsetX: 0, offsetY: 0 },
    { color: "rgba(30, 190, 120,, 0.42)", sizeW: 24, sizeH: 26, offsetX: 39, offsetY: -3 },
    { color: "rgba(70, 180, 70,, 0.48)", sizeW: 27, sizeH: 24, offsetX: -36, offsetY: 0 },
    { color: "rgba(20, 150, 130,, 0.42)", sizeW: 23, sizeH: 28, offsetX: -54, offsetY: -2 },
    { color: "rgba(90, 200, 80,, 0.50)", sizeW: 24, sizeH: 24, offsetX: 51, offsetY: -1 },
    { color: "rgba(40, 170, 110,, 0.45)", sizeW: 30, sizeH: 20, offsetX: 21, offsetY: 0 },
    { color: "rgba(120, 210, 70,, 0.40)", sizeW: 25, sizeH: 18, offsetX: -21, offsetY: -2 },
    { color: "rgba(35, 145, 100,, 0.45)", sizeW: 21, sizeH: 24, offsetX: 66, offsetY: 0 },
    { color: "rgba(60, 195, 140,, 0.52)", sizeW: 18, sizeH: 26, offsetX: -66, offsetY: -1 }
  ],
  candy: [
    { color: "rgba(240, 70, 170,, 0.48)", sizeW: 33, sizeH: 30, offsetX: 0, offsetY: 0 },
    { color: "rgba(255, 90, 140,, 0.42)", sizeW: 24, sizeH: 26, offsetX: 39, offsetY: -3 },
    { color: "rgba(215, 60, 200,, 0.48)", sizeW: 27, sizeH: 24, offsetX: -36, offsetY: 0 },
    { color: "rgba(255, 110, 180,, 0.42)", sizeW: 23, sizeH: 28, offsetX: -54, offsetY: -2 },
    { color: "rgba(200, 80, 240,, 0.50)", sizeW: 24, sizeH: 24, offsetX: 51, offsetY: -1 },
    { color: "rgba(250, 60, 150,, 0.45)", sizeW: 30, sizeH: 20, offsetX: 21, offsetY: 0 },
    { color: "rgba(230, 120, 220,, 0.40)", sizeW: 25, sizeH: 18, offsetX: -21, offsetY: -2 },
    { color: "rgba(245, 85, 165,, 0.45)", sizeW: 21, sizeH: 24, offsetX: 66, offsetY: 0 },
    { color: "rgba(210, 70, 230,, 0.52)", sizeW: 18, sizeH: 26, offsetX: -66, offsetY: -1 }
  ],
  ice: [
    { color: "rgba(90, 200, 240,, 0.48)", sizeW: 33, sizeH: 30, offsetX: 0, offsetY: 0 },
    { color: "rgba(60, 175, 230,, 0.42)", sizeW: 24, sizeH: 26, offsetX: 39, offsetY: -3 },
    { color: "rgba(130, 220, 250,, 0.48)", sizeW: 27, sizeH: 24, offsetX: -36, offsetY: 0 },
    { color: "rgba(70, 190, 215,, 0.42)", sizeW: 23, sizeH: 28, offsetX: -54, offsetY: -2 },
    { color: "rgba(110, 210, 255,, 0.50)", sizeW: 24, sizeH: 24, offsetX: 51, offsetY: -1 },
    { color: "rgba(50, 165, 220,, 0.45)", sizeW: 30, sizeH: 20, offsetX: 21, offsetY: 0 },
    { color: "rgba(150, 230, 250,, 0.40)", sizeW: 25, sizeH: 18, offsetX: -21, offsetY: -2 },
    { color: "rgba(85, 195, 235,, 0.45)", sizeW: 21, sizeH: 24, offsetX: 66, offsetY: 0 },
    { color: "rgba(65, 180, 245,, 0.52)", sizeW: 18, sizeH: 26, offsetX: -66, offsetY: -1 }
  ],
  gold: [
    { color: "rgba(240, 190, 60,, 0.48)", sizeW: 33, sizeH: 30, offsetX: 0, offsetY: 0 },
    { color: "rgba(255, 210, 90,, 0.42)", sizeW: 24, sizeH: 26, offsetX: 39, offsetY: -3 },
    { color: "rgba(225, 165, 40,, 0.48)", sizeW: 27, sizeH: 24, offsetX: -36, offsetY: 0 },
    { color: "rgba(250, 200, 70,, 0.42)", sizeW: 23, sizeH: 28, offsetX: -54, offsetY: -2 },
    { color: "rgba(255, 225, 120,, 0.50)", sizeW: 24, sizeH: 24, offsetX: 51, offsetY: -1 },
    { color: "rgba(230, 175, 50,, 0.45)", sizeW: 30, sizeH: 20, offsetX: 21, offsetY: 0 },
    { color: "rgba(245, 205, 85,, 0.40)", sizeW: 25, sizeH: 18, offsetX: -21, offsetY: -2 },
    { color: "rgba(215, 155, 35,, 0.45)", sizeW: 21, sizeH: 24, offsetX: 66, offsetY: 0 },
    { color: "rgba(255, 215, 100,, 0.52)", sizeW: 18, sizeH: 26, offsetX: -66, offsetY: -1 }
  ]
};
function bo(r, e) {
  return lo[r].map((a) => {
    const t = a.offsetX === 0 ? "" : a.offsetX > 0 ? ` + ${a.offsetX}px` : ` - ${Math.abs(a.offsetX)}px`, s = a.offsetY === 0 ? "" : ` - ${Math.abs(a.offsetY)}px`;
    return `radial-gradient(ellipse calc(${a.sizeW}px * var(--beam-w-${e})) calc(${a.sizeH}px * var(--beam-h-${e})) at calc(var(--beam-x-${e}) * 100%${t}) calc(100%${s}), ${a.color}, transparent)`;
  }).join(`,
    `);
}
const po = {
  colorful: {
    dark: {
      spikes: [
        { color1: "rgb(100, 70, 255)", color2: "rgba(100, 70, 255, 1)" },
        // 36%
        { color1: "rgba(255, 170, 40, 0.59)", color2: "rgba(255, 170, 40, 0.29)" },
        // 50%
        { color1: "rgb(50, 200, 100)", color2: "rgba(50, 200, 100, 1)" },
        // 64%
        { color1: "rgba(200, 50, 240, 0.91)", color2: "rgba(200, 50, 240, 0.45)" },
        // 78%
        { color1: "rgb(40, 140, 255)", color2: "rgba(40, 140, 255, 1)" }
        // 92%
      ]
    },
    light: {
      spikes: [
        { color1: "rgb(80, 50, 200)", color2: "rgba(80, 50, 200, 0.8)" },
        // 36%
        { color1: "rgba(210, 130, 0, 0.7)", color2: "rgba(210, 130, 0, 0.46)" },
        // 50%
        { color1: "rgb(30, 160, 70)", color2: "rgba(30, 160, 70, 0.82)" },
        // 64%
        { color1: "rgb(160, 30, 190)", color2: "rgba(160, 30, 190, 0.7)" },
        // 78%
        { color1: "rgb(30, 100, 200)", color2: "rgba(30, 100, 200, 0.78)" }
        // 92%
      ]
    }
  },
  mono: {
    dark: {
      spikes: [
        { color1: "rgb(200, 200, 200)", color2: "rgba(200, 200, 200, 1)" },
        { color1: "rgba(180, 180, 180, 0.59)", color2: "rgba(180, 180, 180, 0.29)" },
        { color1: "rgb(190, 190, 190)", color2: "rgba(190, 190, 190, 1)" },
        { color1: "rgba(170, 170, 170, 0.91)", color2: "rgba(170, 170, 170, 0.45)" },
        { color1: "rgb(185, 185, 185)", color2: "rgba(185, 185, 185, 1)" }
      ]
    },
    light: {
      spikes: [
        { color1: "rgb(80, 80, 80)", color2: "rgba(80, 80, 80, 0.8)" },
        { color1: "rgba(100, 100, 100, 0.7)", color2: "rgba(100, 100, 100, 0.46)" },
        { color1: "rgb(70, 70, 70)", color2: "rgba(70, 70, 70, 0.82)" },
        { color1: "rgb(90, 90, 90)", color2: "rgba(90, 90, 90, 0.7)" },
        { color1: "rgb(85, 85, 85)", color2: "rgba(85, 85, 85, 0.78)" }
      ]
    }
  },
  ocean: {
    dark: {
      spikes: [
        { color1: "rgb(100, 80, 255)", color2: "rgb(100, 80, 255)" },
        { color1: "rgba(80, 130, 220, 0.59)", color2: "rgba(80, 130, 220, 0.29)" },
        { color1: "rgb(60, 100, 255)", color2: "rgb(60, 100, 255)" },
        { color1: "rgba(90, 120, 200, 0.91)", color2: "rgba(90, 120, 200, 0.45)" },
        { color1: "rgb(120, 90, 255)", color2: "rgb(120, 90, 255)" }
      ]
    },
    light: {
      spikes: [
        { color1: "rgb(50, 40, 180)", color2: "rgba(50, 40, 180, 0.8)" },
        { color1: "rgba(40, 80, 200, 0.7)", color2: "rgba(40, 80, 200, 0.46)" },
        { color1: "rgb(30, 50, 190)", color2: "rgba(30, 50, 190, 0.82)" },
        { color1: "rgb(60, 90, 180)", color2: "rgba(60, 90, 180, 0.7)" },
        { color1: "rgb(70, 60, 200)", color2: "rgba(70, 60, 200, 0.78)" }
      ]
    }
  },
  sunset: {
    dark: {
      spikes: [
        { color1: "rgb(255, 100, 80)", color2: "rgb(255, 100, 80)" },
        { color1: "rgba(255, 150, 80, 0.59)", color2: "rgba(255, 150, 80, 0.29)" },
        { color1: "rgb(255, 80, 60)", color2: "rgb(255, 80, 60)" },
        { color1: "rgba(255, 120, 50, 0.91)", color2: "rgba(255, 120, 50, 0.45)" },
        { color1: "rgb(255, 140, 70)", color2: "rgb(255, 140, 70)" }
      ]
    },
    light: {
      spikes: [
        { color1: "rgb(200, 60, 30)", color2: "rgba(200, 60, 30, 0.8)" },
        { color1: "rgba(220, 100, 20, 0.7)", color2: "rgba(220, 100, 20, 0.46)" },
        { color1: "rgb(180, 40, 20)", color2: "rgba(180, 40, 20, 0.82)" },
        { color1: "rgb(210, 80, 10)", color2: "rgba(210, 80, 10, 0.7)" },
        { color1: "rgb(190, 70, 30)", color2: "rgba(190, 70, 30, 0.78)" }
      ]
    }
  },
  forest: {
    dark: {
      spikes: [
        { color1: "rgb(46, 160, 90)", color2: "rgb(30, 190, 120)" },
        { color1: "rgba(70, 180, 70,, 0.59)", color2: "rgba(20, 150, 130,, 0.29)" },
        { color1: "rgb(90, 200, 80)", color2: "rgb(40, 170, 110)" },
        { color1: "rgba(120, 210, 70,, 0.91)", color2: "rgba(35, 145, 100,, 0.45)" },
        { color1: "rgb(60, 195, 140)", color2: "rgb(46, 160, 90)" }
      ]
    },
    light: {
      spikes: [
        { color1: "rgb(33, 115, 65)", color2: "rgba(22, 137, 86,, 0.8)" },
        { color1: "rgba(50, 130, 50,, 0.7)", color2: "rgba(14, 108, 94,, 0.46)" },
        { color1: "rgb(65, 144, 58)", color2: "rgba(29, 122, 79,, 0.82)" },
        { color1: "rgb(86, 151, 50)", color2: "rgba(25, 104, 72,, 0.7)" },
        { color1: "rgb(43, 140, 101)", color2: "rgba(33, 115, 65,, 0.78)" }
      ]
    }
  },
  candy: {
    dark: {
      spikes: [
        { color1: "rgb(240, 70, 170)", color2: "rgb(255, 90, 140)" },
        { color1: "rgba(215, 60, 200,, 0.59)", color2: "rgba(255, 110, 180,, 0.29)" },
        { color1: "rgb(200, 80, 240)", color2: "rgb(250, 60, 150)" },
        { color1: "rgba(230, 120, 220,, 0.91)", color2: "rgba(245, 85, 165,, 0.45)" },
        { color1: "rgb(210, 70, 230)", color2: "rgb(240, 70, 170)" }
      ]
    },
    light: {
      spikes: [
        { color1: "rgb(173, 50, 122)", color2: "rgba(184, 65, 101,, 0.8)" },
        { color1: "rgba(155, 43, 144,, 0.7)", color2: "rgba(184, 79, 130,, 0.46)" },
        { color1: "rgb(144, 58, 173)", color2: "rgba(180, 43, 108,, 0.82)" },
        { color1: "rgb(166, 86, 158)", color2: "rgba(176, 61, 119,, 0.7)" },
        { color1: "rgb(151, 50, 166)", color2: "rgba(173, 50, 122,, 0.78)" }
      ]
    }
  },
  ice: {
    dark: {
      spikes: [
        { color1: "rgb(90, 200, 240)", color2: "rgb(60, 175, 230)" },
        { color1: "rgba(130, 220, 250,, 0.59)", color2: "rgba(70, 190, 215,, 0.29)" },
        { color1: "rgb(110, 210, 255)", color2: "rgb(50, 165, 220)" },
        { color1: "rgba(150, 230, 250,, 0.91)", color2: "rgba(85, 195, 235,, 0.45)" },
        { color1: "rgb(65, 180, 245)", color2: "rgb(90, 200, 240)" }
      ]
    },
    light: {
      spikes: [
        { color1: "rgb(65, 144, 173)", color2: "rgba(43, 126, 166,, 0.8)" },
        { color1: "rgba(94, 158, 180,, 0.7)", color2: "rgba(50, 137, 155,, 0.46)" },
        { color1: "rgb(79, 151, 184)", color2: "rgba(36, 119, 158,, 0.82)" },
        { color1: "rgb(108, 166, 180)", color2: "rgba(61, 140, 169,, 0.7)" },
        { color1: "rgb(47, 130, 176)", color2: "rgba(65, 144, 173,, 0.78)" }
      ]
    }
  },
  gold: {
    dark: {
      spikes: [
        { color1: "rgb(240, 190, 60)", color2: "rgb(255, 210, 90)" },
        { color1: "rgba(225, 165, 40,, 0.59)", color2: "rgba(250, 200, 70,, 0.29)" },
        { color1: "rgb(255, 225, 120)", color2: "rgb(230, 175, 50)" },
        { color1: "rgba(245, 205, 85,, 0.91)", color2: "rgba(215, 155, 35,, 0.45)" },
        { color1: "rgb(255, 215, 100)", color2: "rgb(240, 190, 60)" }
      ]
    },
    light: {
      spikes: [
        { color1: "rgb(173, 137, 43)", color2: "rgba(184, 151, 65,, 0.8)" },
        { color1: "rgba(162, 119, 29,, 0.7)", color2: "rgba(180, 144, 50,, 0.46)" },
        { color1: "rgb(184, 162, 86)", color2: "rgba(166, 126, 36,, 0.82)" },
        { color1: "rgb(176, 148, 61)", color2: "rgba(155, 112, 25,, 0.7)" },
        { color1: "rgb(184, 155, 72)", color2: "rgba(173, 137, 43,, 0.78)" }
      ]
    }
  }
};
function se(r, e) {
  const o = r.match(/^rgba\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*[\d.]+\s*\)$/);
  if (o) return `rgba(${o[1]}, ${o[2]}, ${o[3]}, ${e})`;
  const a = r.match(/^rgb\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*\)$/);
  return a ? `rgba(${a[1]}, ${a[2]}, ${a[3]}, ${e})` : r;
}
function A(r, e) {
  const o = r.match(/^rgba\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*\)$/);
  if (o) return `rgba(${o[1]}, ${o[2]}, ${o[3]}, ${(parseFloat(o[4]) * e).toFixed(2)})`;
  const a = r.match(/^rgb\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*\)$/);
  return a ? `rgba(${a[1]}, ${a[2]}, ${a[3]}, ${e.toFixed(2)})` : r;
}
function fo(r, e, o) {
  const a = io(r, e), t = po[r][e ? "dark" : "light"], s = r === "mono", i = s ? 0.14 : 1, c = s ? A(a.primary, 0.14) : a.primary, f = s ? A(a.primary, 0.09) : a.primary, l = s ? A(a.secondary, 0.12) : a.secondary, d = s ? se(a.secondary, 0.06) : se(a.secondary, 0.49), n = t.spikes.map(
    (u) => s ? { color1: A(u.color1, i), color2: A(u.color2, i * 0.7) } : u
  ), b = s ? "12px" : "0.8px", g = s ? "14px" : "2px", v = s ? "12px" : "1.2px", y = s ? "10px" : "0.6px", m = s ? "42px" : "92px", z = s ? "38px" : "72px", X = s ? "40px" : "85px", Y = s ? "32px" : "60px", W = s ? "12px" : "1px", x = s ? "rgba(255, 255, 255, 0.5)" : "rgba(255, 255, 255, 1)", $ = s ? "rgba(255, 255, 255, 0.45)" : "rgba(255, 255, 255, 0.9)", h = s ? "rgba(255, 255, 255, 0.25)" : "rgba(255, 255, 255, 0.5)", H = s ? "rgba(255, 255, 255, 0.15)" : "rgba(255, 255, 255, 0.3)", k = s ? "rgba(255, 255, 255, 0.06)" : "rgba(255, 255, 255, 0.12)", O = s ? "rgba(255, 255, 255, 0.015)" : "rgba(255, 255, 255, 0.03)";
  if (e)
    return `radial-gradient(ellipse calc(${b} * var(--beam-spike-${o}) * var(--beam-spike-mul, 1)) calc(${m} * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 8% calc(100% - 2px), ${c}, ${f} 30%, transparent 88%),
       radial-gradient(ellipse calc(10px * var(--beam-spike2-${o}) * var(--beam-spike-mul, 1)) calc(35px * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 22% calc(100% - 4px), ${l}, ${d} 50%, transparent 95%),
       radial-gradient(ellipse calc(${g} * (2 - var(--beam-spike-${o})) * var(--beam-spike-mul, 1)) calc(${z} * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 36% calc(100% - 3px), ${n[0].color1}, ${n[0].color2} 40%, transparent 90%),
       radial-gradient(ellipse calc(14px * var(--beam-spike2-${o}) * var(--beam-spike-mul, 1)) calc(28px * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 50% calc(100% - 2px), ${n[1].color1}, ${n[1].color2} 55%, transparent 96%),
       radial-gradient(ellipse calc(${v} * (2 - var(--beam-spike2-${o})) * var(--beam-spike-mul, 1)) calc(${X} * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 64% calc(100% - 4px), ${n[2].color1}, ${n[2].color2} 35%, transparent 89%),
       radial-gradient(ellipse calc(7px * var(--beam-spike-${o}) * var(--beam-spike-mul, 1)) calc(45px * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 78% calc(100% - 2px), ${n[3].color1}, ${n[3].color2} 48%, transparent 94%),
       radial-gradient(ellipse calc(${y} * (2 - var(--beam-spike-${o})) * var(--beam-spike-mul, 1)) calc(${Y} * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 92% calc(100% - 3px), ${n[4].color1}, ${n[4].color2} 42%, transparent 91%),
       radial-gradient(ellipse calc(21px * var(--beam-spike-${o})) calc(15px * var(--beam-spike2-${o})) at calc(var(--beam-x-${o}) * 100%) calc(100% + 1px), ${x} 0%, ${$} 20%, ${h} 50%, transparent 100%),
       radial-gradient(ellipse calc(42px * var(--beam-w-${o})) calc(40px * var(--beam-h-${o})) at calc(var(--beam-x-${o}) * 100%) 100%, ${H} 0%, ${k} 25%, ${O} 55%, transparent 80%)`;
  {
    const u = s ? A(a.primary, 0.11) : se(a.primary, 0.85), S = s ? A(a.secondary, 0.09) : se(a.secondary, 0.7);
    return `radial-gradient(ellipse calc(${b} * var(--beam-spike-${o}) * var(--beam-spike-mul, 1)) calc(${m} * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 8% calc(100% - 2px), ${c}, ${u} 30%, transparent 88%),
       radial-gradient(ellipse calc(10px * var(--beam-spike2-${o}) * var(--beam-spike-mul, 1)) calc(35px * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 22% calc(100% - 4px), ${l}, ${S} 50%, transparent 95%),
       radial-gradient(ellipse calc(${g} * (2 - var(--beam-spike-${o})) * var(--beam-spike-mul, 1)) calc(${z} * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 36% calc(100% - 3px), ${n[0].color1}, ${n[0].color2} 40%, transparent 90%),
       radial-gradient(ellipse calc(14px * var(--beam-spike2-${o}) * var(--beam-spike-mul, 1)) calc(28px * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 50% calc(100% - 2px), ${n[1].color1}, ${n[1].color2} 55%, transparent 96%),
       radial-gradient(ellipse calc(${v} * (2 - var(--beam-spike2-${o})) * var(--beam-spike-mul, 1)) calc(${X} * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 64% calc(100% - 4px), ${n[2].color1}, ${n[2].color2} 35%, transparent 89%),
       radial-gradient(ellipse calc(7px * var(--beam-spike-${o}) * var(--beam-spike-mul, 1)) calc(45px * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 78% calc(100% - 2px), ${n[3].color1}, ${n[3].color2} 48%, transparent 94%),
       radial-gradient(ellipse calc(${W} * (2 - var(--beam-spike-${o})) * var(--beam-spike-mul, 1)) calc(${Y} * var(--beam-h-${o}) * var(--beam-spike-mul, 1)) at 92% calc(100% - 3px), ${n[4].color1}, ${n[4].color2} 42%, transparent 91%),
       radial-gradient(ellipse calc(50px * var(--beam-w-${o})) calc(32px * var(--beam-h-${o})) at calc(var(--beam-x-${o}) * 100%) calc(100%), rgba(0, 0, 0, 0.5) 0%, rgba(0, 0, 0, 0.18) 30%, rgba(0, 0, 0, 0.03) 60%, transparent 85%)`;
  }
}
const _e = [
  { region: 1, quad: "tl" },
  { region: 2, quad: "tl" },
  { region: 3, quad: "bl" },
  { region: 1, quad: "bl" },
  { region: 2, quad: "br" },
  { region: 3, quad: "br" },
  { region: 1, quad: "tr" },
  { region: 2, quad: "tr" },
  { region: 3, quad: "tr" }
], go = [
  [65, 35],
  [55, 30],
  [35, 65],
  [15, 30],
  [173, 28],
  [80, 22],
  [69, 28],
  [22, 38],
  [47, 44]
], mo = [
  { ci: 0, region: 1, quad: "tl", w: 84, h: 48 },
  { ci: 1, region: 2, quad: "tl", w: 72, h: 42 },
  { ci: 2, region: 3, quad: "bl", w: 48, h: 84 },
  { ci: 4, region: 2, quad: "br", w: 216, h: 38 },
  { ci: 5, region: 3, quad: "br", w: 102, h: 31 },
  { ci: 6, region: 1, quad: "tr", w: 89, h: 38 },
  { ci: 8, region: 3, quad: "tr", w: 62, h: 58 }
], Le = [
  { ci: 0, region: 1, quad: "tl", w: 80, h: 19, x: "27%", y: "0%" },
  { ci: 6, region: 2, quad: "tr", w: 74, h: 11, x: "73%", y: "-1%" },
  { ci: 7, region: 3, quad: "tr", w: 15, h: 44, x: "100%", y: "33%" },
  { ci: 8, region: 1, quad: "br", w: 19, h: 38, x: "101%", y: "72%" },
  { ci: 4, region: 2, quad: "br", w: 84, h: 13, x: "67%", y: "100%" },
  { ci: 1, region: 3, quad: "bl", w: 60, h: 21, x: "24%", y: "101%" },
  { ci: 2, region: 1, quad: "bl", w: 17, h: 40, x: "0%", y: "60%" },
  { ci: 3, region: 2, quad: "tl", w: 13, h: 32, x: "-1%", y: "28%" }
], xo = [
  { ci: 0, region: 1, quad: "tl", w: 110, h: 30, x: "27%", y: "3%" },
  { ci: 6, region: 2, quad: "tr", w: 100, h: 20, x: "73%", y: "1%" },
  { ci: 7, region: 3, quad: "tr", w: 26, h: 62, x: "100%", y: "33%" },
  { ci: 8, region: 1, quad: "br", w: 30, h: 56, x: "101%", y: "72%" },
  { ci: 4, region: 2, quad: "br", w: 120, h: 22, x: "67%", y: "99%" },
  { ci: 1, region: 3, quad: "bl", w: 88, h: 32, x: "24%", y: "99%" },
  { ci: 2, region: 1, quad: "bl", w: 28, h: 58, x: "0%", y: "60%" }
];
function uo(r, e, o) {
  const a = r.match(/^rgb\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)$/);
  return `rgba(${a ? `${a[1]}, ${a[2]}, ${a[3]}` : "255, 255, 255"}, var(--bop-${e}-${o}))`;
}
function he(r, e, o, a, t, s, i, c) {
  return `radial-gradient(ellipse calc(${e}px * var(--bw${a}-${c}) * var(--pulse-glow-sx, 1) * var(--pulse-glow-boost, 1)) calc(${o}px * var(--bh${a}-${c}) * var(--bgh-${c}) * var(--pulse-glow-sy, 1) * var(--pulse-glow-boost, 1)) at calc(${s} + var(--bx${a}-${c})) calc(${i} + var(--by${a}-${c})), ${uo(r, t, c)}, transparent)`;
}
function $o(r, e) {
  return B[r].border.map((o, a) => {
    const { region: t, quad: s } = _e[a], [i, c] = o.pos.split(" "), [f, l] = o.size.split(" ").map(parseFloat);
    return he(o.color, f, l, t, s, i, c, e);
  }).join(`,
    `);
}
function zo(r, e, o) {
  const t = B[r].border.map((l, d) => {
    const { region: n, quad: b } = _e[d], [g, v] = l.pos.split(" "), [y, m] = go[d];
    return he(l.color, y, m, n, b, g, v, e);
  }), s = o ? "255, 255, 255" : "0, 0, 0", i = o ? 0.18 : 0.08, f = [
    ["0%", "0%", "tl"],
    ["100%", "0%", "tr"],
    ["0%", "100%", "bl"],
    ["100%", "100%", "br"]
  ].map(
    ([l, d, n]) => `radial-gradient(ellipse 60px 60px at ${l} ${d}, rgba(${s}, calc(${i} * var(--bop-${n}-${e}))), transparent 70%)`
  );
  return [...t, ...f].join(`,
    `);
}
function Pe(r, e, o) {
  const a = B[e].border;
  return r.map((t) => {
    const s = a[t.ci], [i, c] = s.pos.split(" ");
    return he(s.color, t.w, t.h, t.region, t.quad, t.x ?? i, t.y ?? c, o);
  }).join(`,
    `);
}
function Te(r, e, o) {
  const a = B[e].border, t = +o.toFixed(3);
  return r.map((s) => {
    const i = a[s.ci], [c, f] = i.pos.split(" "), l = s.x ?? c, d = s.y ?? f, n = i.color.match(/^rgb\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)$/), b = n ? `${n[1]}, ${n[2]}, ${n[3]}` : "255, 255, 255";
    return `radial-gradient(ellipse calc(${s.w}px * var(--pulse-glow-sx, 1) * var(--pulse-glow-boost, 1)) calc(${s.h}px * var(--pulse-glow-sy, 1) * var(--pulse-glow-boost, 1)) at ${l} ${d}, rgba(${b}, ${t}), transparent)`;
  }).join(`,
    `);
}
function Z(r) {
  return `
[data-beam="${r}"][data-paused],
[data-beam="${r}"][data-paused]::after,
[data-beam="${r}"][data-paused]::before,
[data-beam="${r}"][data-paused] [data-beam-bloom] {
  animation-play-state: paused !important;
}`;
}
function je(r) {
  const e = ["bw1", "bh1", "bw2", "bh2", "bw3", "bh3", "bgh", "bop-tl", "bop-tr", "bop-bl", "bop-br"], o = ["bx1", "by1", "bx2", "by2", "bx3", "by3"], a = e.map(
    (s) => `@property --${s}-${r} {
  syntax: "<number>";
  initial-value: 1;
  inherits: true;
}`
  ).join(`

`), t = o.map(
    (s) => `@property --${s}-${r} {
  syntax: "<length>";
  initial-value: 0px;
  inherits: true;
}`
  ).join(`

`);
  return `${a}

${t}

@property --beam-opacity-${r} {
  syntax: "<number>";
  initial-value: 0;
  inherits: true;
}

@property --beam-hue-${r} {
  syntax: "<angle>";
  initial-value: 0deg;
  inherits: true;
}`;
}
function ye(r, e, o) {
  const a = e === "dark", t = o / 2.3;
  return r === "pulse-inner" ? {
    sp: 0.28,
    dr: a ? 33 : 40,
    op: a ? 0.48 : 0.45,
    gh: a ? 0.34 : 0.22,
    bs: (a ? 1.9 : 2.6) * t,
    ss: (a ? 2.6 : 4.6) * t,
    ghs: (a ? 2.4 : 5.5) * t,
    // Full hue revolution period (seconds) — colors continuously cycle.
    huePeriod: 16
  } : {
    sp: a ? 0.28 : 0.36,
    dr: a ? 14 : 19,
    op: a ? 0.46 : 0,
    gh: a ? 0.16 : 0.58,
    bs: (a ? 2.3 : 3.7) * t,
    ss: (a ? 6.4 : 4.6) * t,
    ghs: (a ? 2.4 : 3.8) * t,
    // Full hue revolution period (seconds) — colors continuously cycle.
    huePeriod: 14
  };
}
function ho(r, e) {
  const { sp: o, dr: a, op: t, gh: s, bs: i, ss: c, ghs: f } = e;
  return [
    { prop: `--bw1-${r}`, a: 1 - o, b: 1 + o * 1.1, period: c * 0.9, delay: 0, unit: "" },
    { prop: `--bh1-${r}`, a: 1 + o * 0.9, b: 1 - o * 0.85, period: c * 1.26, delay: 0, unit: "" },
    { prop: `--bx1-${r}`, a: -a, b: a * 0.9, period: i * 1.6, delay: 0, unit: "px" },
    { prop: `--by1-${r}`, a: a * 0.55, b: -a * 0.7, period: i * 1.6, delay: 0, unit: "px" },
    { prop: `--bw2-${r}`, a: 1 + o, b: 1 - o * 0.85, period: c * 1.1, delay: 0, unit: "" },
    { prop: `--bh2-${r}`, a: 1 - o * 0.8, b: 1 + o * 1.05, period: c * 0.81, delay: 0, unit: "" },
    { prop: `--bx2-${r}`, a: a * 0.8, b: -a * 0.9, period: i * 1.88, delay: 0, unit: "px" },
    { prop: `--by2-${r}`, a: -a, b: a * 0.65, period: i * 1.88, delay: 0, unit: "px" },
    { prop: `--bw3-${r}`, a: 1 - o * 0.6, b: 1 + o * 1.15, period: c * 0.98, delay: 0, unit: "" },
    { prop: `--bh3-${r}`, a: 1 + o * 0.75, b: 1 - o, period: c * 1.4, delay: 0, unit: "" },
    { prop: `--bx3-${r}`, a: -a * 0.6, b: a, period: i * 1.45, delay: 0, unit: "px" },
    { prop: `--by3-${r}`, a: -a * 0.85, b: a * 0.45, period: i * 1.45, delay: 0, unit: "px" },
    { prop: `--bgh-${r}`, a: 1 - s, b: 1 + s, period: f, delay: 0, unit: "" },
    { prop: `--bop-tl-${r}`, a: 1 - t, b: 1, period: i, delay: 0, unit: "" },
    { prop: `--bop-tr-${r}`, a: 1 - t, b: 1, period: i * 1.32, delay: i * 0.28, unit: "" },
    { prop: `--bop-bl-${r}`, a: 1 - t, b: 1, period: i * 0.84, delay: i * 0.55, unit: "" },
    { prop: `--bop-br-${r}`, a: 1 - t, b: 1, period: i * 1.58, delay: i * 0.83, unit: "" }
  ];
}
function yo(r, e, o, a, t, s) {
  if (r !== "pulse-inner" && r !== "pulse-outside") return null;
  const i = ye(r, e, o);
  return {
    oscillators: ho(s, i),
    // Pulse colors continuously rotate a full hue circle so the palette is never
    // pinned to fixed edges (no more "always red top-right / green left").
    hue: t ? null : { prop: `--beam-hue-${s}`, range: 360, period: i.huePeriod, continuous: !0 }
  };
}
function ie(r, e, o) {
  return `  animation: ${e}-${r} ${o}s ease forwards;`;
}
function L(r, e = 1) {
  return Math.max(0.5, Math.round(r * e * 100) / 100);
}
function ko(r) {
  const { size: e } = r;
  return e === "line" ? Xo(r) : e === "sm" ? vo(r) : e === "pulse-inner" ? Wo(r) : e === "pulse-outside" ? Ho(r) : wo(r);
}
function vo(r) {
  const {
    id: e,
    borderRadius: o,
    borderWidth: a,
    duration: t,
    strokeOpacity: s,
    innerOpacity: i,
    bloomOpacity: c,
    innerShadow: f,
    colorVariant: l,
    staticColors: d,
    brightness: n,
    saturation: b,
    hueRange: g,
    theme: v,
    glowSize: y = 1
  } = r, m = Math.max(0, o - a), z = l === "mono" ? 0.5 : 1, X = s * z, Y = i * z, W = c * z, x = d ? "" : `animation: beam-hue-shift-${e} 12s ease-in-out infinite;`, $ = d ? "" : `
@keyframes beam-hue-shift-${e} {
  0% { filter: hue-rotate(calc(var(--beam-hue-base, 0deg) - ${g}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
  50% { filter: hue-rotate(calc(var(--beam-hue-base, 0deg) + ${g}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
  100% { filter: hue-rotate(calc(var(--beam-hue-base, 0deg) - ${g}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
}`, h = v === "dark", H = h ? `conic-gradient(
        from var(--beam-angle-${e}),
        transparent 0%, transparent 54%,
        rgba(255, 255, 255, 0.1) 57%,
        rgba(255, 255, 255, 0.3) 60%,
        rgba(255, 255, 255, 0.6) 63%,
        rgba(255, 255, 255, 0.75) 66%,
        rgba(255, 255, 255, 0.6) 69%,
        rgba(255, 255, 255, 0.3) 72%,
        rgba(255, 255, 255, 0.1) 75%,
        transparent 78%, transparent 100%
      )` : `conic-gradient(
        from var(--beam-angle-${e}),
        transparent 0%, transparent 54%,
        rgba(0, 0, 0, 0.08) 57%,
        rgba(0, 0, 0, 0.2) 60%,
        rgba(0, 0, 0, 0.4) 63%,
        rgba(0, 0, 0, 0.55) 66%,
        rgba(0, 0, 0, 0.4) 69%,
        rgba(0, 0, 0, 0.2) 72%,
        rgba(0, 0, 0, 0.08) 75%,
        transparent 78%, transparent 100%
      )`, k = ro(l), O = ao(l), u = h ? `conic-gradient(
        from var(--beam-angle-${e}),
        transparent 0%, transparent 58%,
        rgba(255, 255, 255, 0.03) 62%,
        rgba(255, 255, 255, 0.08) 65%,
        rgba(255, 255, 255, 0.2) 67%,
        rgba(255, 255, 255, 0.45) 69%,
        rgba(255, 255, 255, 0.85) 70%,
        rgba(255, 255, 255, 0.85) 70.5%,
        rgba(255, 255, 255, 0.45) 71.5%,
        rgba(255, 255, 255, 0.2) 73%,
        rgba(255, 255, 255, 0.08) 75%,
        rgba(255, 255, 255, 0.03) 78%,
        transparent 82%
      )` : `conic-gradient(
        from var(--beam-angle-${e}),
        transparent 0%, transparent 58%,
        rgba(0, 0, 0, 0.02) 62%,
        rgba(0, 0, 0, 0.08) 65%,
        rgba(0, 0, 0, 0.2) 67%,
        rgba(0, 0, 0, 0.4) 69%,
        rgba(0, 0, 0, 0.6) 70%,
        rgba(0, 0, 0, 0.6) 70.5%,
        rgba(0, 0, 0, 0.4) 71.5%,
        rgba(0, 0, 0, 0.2) 73%,
        rgba(0, 0, 0, 0.08) 75%,
        rgba(0, 0, 0, 0.02) 78%,
        transparent 82%
      )`, S = `conic-gradient(
    from var(--beam-angle-${e}),
    transparent 0%, transparent 22%,
    rgba(255, 255, 255, 0.12) 28%, rgba(255, 255, 255, 0.4) 36%,
    white 46%, white 82%,
    rgba(255, 255, 255, 0.4) 88%, rgba(255, 255, 255, 0.12) 94%,
    transparent 97%, transparent 100%
  )`;
  return `
@property --beam-angle-${e} {
  syntax: "<angle>";
  initial-value: 0deg;
  inherits: true;
}

@property --beam-opacity-${e} {
  syntax: "<number>";
  initial-value: 0;
  inherits: true;
}

[data-beam="${e}"] {
  position: relative;
  border-radius: ${o}px;
  overflow: hidden;
}

[data-beam="${e}"][data-active] {
  animation:
    beam-spin-${e} ${t}s linear infinite,
    beam-fade-in-${e} 0.6s ease forwards;
}

[data-beam="${e}"][data-fading] {
  animation:
    beam-spin-${e} ${t}s linear infinite,
    beam-fade-out-${e} 0.5s ease forwards;
}

[data-beam="${e}"][data-active]::after,
[data-beam="${e}"][data-fading]::after {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: ${m}px;
  padding: ${a}px;
  clip-path: inset(0 round ${o}px);
  background: ${H},${k};
  -webkit-mask:
    conic-gradient(
      from var(--beam-angle-${e}),
      transparent 0%, transparent 30%,
      rgba(255, 255, 255, 0.1) 36%, rgba(255, 255, 255, 0.35) 44%,
      white 52%, white 80%,
      rgba(255, 255, 255, 0.35) 86%, rgba(255, 255, 255, 0.1) 92%,
      transparent 95%, transparent 100%
    ),
    linear-gradient(#fff 0 0) content-box,
    linear-gradient(#fff 0 0);
  -webkit-mask-composite: source-in, xor;
  mask:
    conic-gradient(
      from var(--beam-angle-${e}),
      transparent 0%, transparent 30%,
      rgba(255, 255, 255, 0.1) 36%, rgba(255, 255, 255, 0.35) 44%,
      white 52%, white 80%,
      rgba(255, 255, 255, 0.35) 86%, rgba(255, 255, 255, 0.1) 92%,
      transparent 95%, transparent 100%
    ),
    linear-gradient(#fff 0 0) content-box,
    linear-gradient(#fff 0 0);
  mask-composite: intersect, exclude;
  pointer-events: none;
  z-index: 2;
  opacity: calc(var(--beam-opacity-${e}) * ${X.toFixed(2)} * var(--beam-stroke-opacity, 1) * var(--beam-strength, 1));
  ${x}
}

[data-beam="${e}"][data-active]::before,
[data-beam="${e}"][data-fading]::before {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: ${o}px;
  clip-path: inset(0 round ${o}px);
  background: ${O};
  box-shadow: inset 0 0 5px 1px ${f};
  -webkit-mask-image: ${S};
  -webkit-mask-composite: source-over;
  mask-image: ${S};
  mask-composite: add;
  pointer-events: none;
  z-index: 1;
  opacity: calc(var(--beam-opacity-${e}) * ${Y.toFixed(2)} * var(--beam-inner-opacity, 1) * var(--beam-strength, 1));
  ${x}
}

[data-beam="${e}"] [data-beam-bloom] {
  display: none;
  position: absolute;
  inset: 0;
  border-radius: ${m}px;
  clip-path: inset(0 round ${o}px);
  background: ${u};
  -webkit-mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  -webkit-mask-composite: xor;
  mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  mask-composite: exclude;
  padding: ${a}px;
  filter: blur(${L(8, y)}px) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)});
  pointer-events: none;
  z-index: 3;
  opacity: 0;
}

[data-beam="${e}"][data-active] [data-beam-bloom],
[data-beam="${e}"][data-fading] [data-beam-bloom] {
  display: block;
  opacity: calc(var(--beam-opacity-${e}) * ${W.toFixed(2)} * var(--beam-bloom-opacity, 1) * var(--beam-strength, 1));
}

@keyframes beam-spin-${e} {
  to { --beam-angle-${e}: 360deg; }
}

@keyframes beam-fade-in-${e} {
  to { --beam-opacity-${e}: 1; }
}

@keyframes beam-fade-out-${e} {
  from { --beam-opacity-${e}: 1; }
  to { --beam-opacity-${e}: 0; }
}
${$}
${Z(e)}
`;
}
function wo(r) {
  const {
    id: e,
    borderRadius: o,
    borderWidth: a,
    duration: t,
    strokeOpacity: s,
    innerOpacity: i,
    bloomOpacity: c,
    innerShadow: f,
    colorVariant: l,
    staticColors: d,
    brightness: n,
    saturation: b,
    hueRange: g,
    theme: v,
    glowSize: y = 1
  } = r, m = Math.max(0, o - a), z = l === "mono" ? 0.5 : 1, X = s * z, Y = i * z, W = c * z, x = d ? "" : `animation: beam-hue-shift-${e} 12s ease-in-out infinite;`, $ = d ? "" : `
@keyframes beam-hue-shift-${e} {
  0% { filter: hue-rotate(calc(var(--beam-hue-base, 0deg) - ${g}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
  50% { filter: hue-rotate(calc(var(--beam-hue-base, 0deg) + ${g}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
  100% { filter: hue-rotate(calc(var(--beam-hue-base, 0deg) - ${g}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
}`, h = v === "dark", H = h ? `conic-gradient(
        from var(--beam-angle-${e}),
        transparent 0%, transparent 54%,
        rgba(255, 255, 255, 0.1) 57%,
        rgba(255, 255, 255, 0.3) 60%,
        rgba(255, 255, 255, 0.6) 63%,
        rgba(255, 255, 255, 0.75) 66%,
        rgba(255, 255, 255, 0.6) 69%,
        rgba(255, 255, 255, 0.3) 72%,
        rgba(255, 255, 255, 0.1) 75%,
        transparent 78%, transparent 100%
      )` : `conic-gradient(
        from var(--beam-angle-${e}),
        transparent 0%, transparent 54%,
        rgba(0, 0, 0, 0.08) 57%,
        rgba(0, 0, 0, 0.2) 60%,
        rgba(0, 0, 0, 0.4) 63%,
        rgba(0, 0, 0, 0.55) 66%,
        rgba(0, 0, 0, 0.4) 69%,
        rgba(0, 0, 0, 0.2) 72%,
        rgba(0, 0, 0, 0.08) 75%,
        transparent 78%, transparent 100%
      )`, k = to(l), O = so(l), u = h ? `conic-gradient(
        from var(--beam-angle-${e}),
        transparent 0%, transparent 58%,
        rgba(255, 255, 255, 0.03) 62%,
        rgba(255, 255, 255, 0.08) 65%,
        rgba(255, 255, 255, 0.2) 67%,
        rgba(255, 255, 255, 0.45) 69%,
        rgba(255, 255, 255, 0.85) 70%,
        rgba(255, 255, 255, 0.85) 70.5%,
        rgba(255, 255, 255, 0.45) 71.5%,
        rgba(255, 255, 255, 0.2) 73%,
        rgba(255, 255, 255, 0.08) 75%,
        rgba(255, 255, 255, 0.03) 78%,
        transparent 82%
      )` : `conic-gradient(
        from var(--beam-angle-${e}),
        transparent 0%, transparent 58%,
        rgba(0, 0, 0, 0.02) 62%,
        rgba(0, 0, 0, 0.08) 65%,
        rgba(0, 0, 0, 0.2) 67%,
        rgba(0, 0, 0, 0.4) 69%,
        rgba(0, 0, 0, 0.6) 70%,
        rgba(0, 0, 0, 0.6) 70.5%,
        rgba(0, 0, 0, 0.4) 71.5%,
        rgba(0, 0, 0, 0.2) 73%,
        rgba(0, 0, 0, 0.08) 75%,
        rgba(0, 0, 0, 0.02) 78%,
        transparent 82%
      )`;
  return `
@property --beam-angle-${e} {
  syntax: "<angle>";
  initial-value: 0deg;
  inherits: true;
}

@property --beam-opacity-${e} {
  syntax: "<number>";
  initial-value: 0;
  inherits: true;
}

[data-beam="${e}"] {
  position: relative;
  border-radius: ${o}px;
  overflow: hidden;
}

[data-beam="${e}"][data-active] {
  animation:
    beam-spin-${e} ${t}s linear infinite,
    beam-fade-in-${e} 0.6s ease forwards;
}

[data-beam="${e}"][data-fading] {
  animation:
    beam-spin-${e} ${t}s linear infinite,
    beam-fade-out-${e} 0.5s ease forwards;
}

[data-beam="${e}"][data-active]::after,
[data-beam="${e}"][data-fading]::after {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: ${m}px;
  padding: ${a}px;
  clip-path: inset(0 round ${o}px);
  background: ${H},${k};
  -webkit-mask:
    conic-gradient(
      from var(--beam-angle-${e}),
      transparent 0%, transparent 30%,
      rgba(255, 255, 255, 0.1) 36%, rgba(255, 255, 255, 0.35) 44%,
      white 52%, white 80%,
      rgba(255, 255, 255, 0.35) 86%, rgba(255, 255, 255, 0.1) 92%,
      transparent 95%, transparent 100%
    ),
    linear-gradient(#fff 0 0) content-box,
    linear-gradient(#fff 0 0);
  -webkit-mask-composite: source-in, xor;
  mask:
    conic-gradient(
      from var(--beam-angle-${e}),
      transparent 0%, transparent 30%,
      rgba(255, 255, 255, 0.1) 36%, rgba(255, 255, 255, 0.35) 44%,
      white 52%, white 80%,
      rgba(255, 255, 255, 0.35) 86%, rgba(255, 255, 255, 0.1) 92%,
      transparent 95%, transparent 100%
    ),
    linear-gradient(#fff 0 0) content-box,
    linear-gradient(#fff 0 0);
  mask-composite: intersect, exclude;
  pointer-events: none;
  z-index: 2;
  opacity: calc(var(--beam-opacity-${e}) * ${X.toFixed(2)} * var(--beam-stroke-opacity, 1) * var(--beam-strength, 1));
  ${x}
}

[data-beam="${e}"][data-active]::before,
[data-beam="${e}"][data-fading]::before {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: ${o}px;
  background: ${O};
  box-shadow: inset 0 0 9px 1px ${f};
  -webkit-mask-image:
    conic-gradient(
      from var(--beam-angle-${e}),
      transparent 0%, transparent 30%,
      rgba(255, 255, 255, 0.1) 36%, rgba(255, 255, 255, 0.35) 44%,
      white 52%, white 80%,
      rgba(255, 255, 255, 0.35) 86%, rgba(255, 255, 255, 0.1) 92%,
      transparent 95%, transparent 100%
    ),
    linear-gradient(white, transparent 28px, transparent calc(100% - 28px), white),
    linear-gradient(to right, white, transparent 28px, transparent calc(100% - 28px), white);
  -webkit-mask-composite: source-in, source-over;
  mask-image:
    conic-gradient(
      from var(--beam-angle-${e}),
      transparent 0%, transparent 30%,
      rgba(255, 255, 255, 0.1) 36%, rgba(255, 255, 255, 0.35) 44%,
      white 52%, white 80%,
      rgba(255, 255, 255, 0.35) 86%, rgba(255, 255, 255, 0.1) 92%,
      transparent 95%, transparent 100%
    ),
    linear-gradient(white, transparent 28px, transparent calc(100% - 28px), white),
    linear-gradient(to right, white, transparent 28px, transparent calc(100% - 28px), white);
  mask-composite: intersect, add;
  pointer-events: none;
  z-index: 1;
  opacity: calc(var(--beam-opacity-${e}) * ${Y.toFixed(2)} * var(--beam-inner-opacity, 1) * var(--beam-strength, 1));
  clip-path: inset(0 round ${o}px);
  ${x}
}

[data-beam="${e}"] [data-beam-bloom] {
  display: none;
  position: absolute;
  inset: 0;
  border-radius: ${m}px;
  clip-path: inset(0 round ${o}px);
  background: ${u};
  -webkit-mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  -webkit-mask-composite: xor;
  mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  mask-composite: exclude;
  padding: ${a}px;
  filter: blur(${L(8, y)}px) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)});
  pointer-events: none;
  z-index: 3;
  opacity: 0;
}

[data-beam="${e}"][data-active] [data-beam-bloom],
[data-beam="${e}"][data-fading] [data-beam-bloom] {
  display: block;
  opacity: calc(var(--beam-opacity-${e}) * ${W.toFixed(2)} * var(--beam-bloom-opacity, 1) * var(--beam-strength, 1));
}

@keyframes beam-spin-${e} {
  to { --beam-angle-${e}: 360deg; }
}

@keyframes beam-fade-in-${e} {
  to { --beam-opacity-${e}: 1; }
}

@keyframes beam-fade-out-${e} {
  from { --beam-opacity-${e}: 1; }
  to { --beam-opacity-${e}: 0; }
}
${$}
${Z(e)}
`;
}
function Wo(r) {
  const {
    id: e,
    borderRadius: o,
    borderWidth: a,
    duration: t,
    strokeOpacity: s,
    innerOpacity: i,
    bloomOpacity: c,
    colorVariant: f,
    staticColors: l,
    brightness: d,
    saturation: n,
    hueRange: b,
    theme: g,
    glowSize: v = 1
  } = r, y = g === "dark", m = f === "mono" ? 0.5 : 1, z = (s * m).toFixed(2), X = (i * m).toFixed(2), Y = (c * m).toFixed(2), { op: W } = ye("pulse-inner", g, t), x = L(8, v), $ = d.toFixed(2), h = n.toFixed(2), H = l ? `filter: brightness(${$}) saturate(${h});` : `filter: hue-rotate(calc(var(--beam-hue-base, 0deg) + var(--beam-hue-${e}))) brightness(${$}) saturate(${h});`, k = l ? `filter: blur(${x}px) brightness(${$}) saturate(${h});` : `filter: blur(${x}px) hue-rotate(calc(var(--beam-hue-base, 0deg) + var(--beam-hue-${e}))) brightness(${$}) saturate(${h});`, O = $o(f, e), u = zo(f, e, y), S = Te(mo, f, 1 - W * 0.5);
  return `
${je(e)}

[data-beam="${e}"] {
  position: relative;
  border-radius: ${o}px;
  overflow: hidden;
  isolation: isolate;
}

[data-beam="${e}"][data-active] {
${ie(e, "beam-fade-in", 0.6)}
}

[data-beam="${e}"][data-fading] {
${ie(e, "beam-fade-out", 0.5)}
}

[data-beam="${e}"][data-active]::after,
[data-beam="${e}"][data-fading]::after {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: ${o}px;
  padding: ${a}px;
  clip-path: inset(0 round ${o}px);
  background: ${O};
  -webkit-mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  -webkit-mask-composite: xor;
  mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  mask-composite: exclude;
  pointer-events: none;
  z-index: 2;
  will-change: opacity, filter;
  opacity: calc(var(--beam-opacity-${e}) * ${z} * var(--beam-stroke-opacity, 1) * var(--beam-strength, 1));
  ${H}
}

[data-beam="${e}"][data-active]::before,
[data-beam="${e}"][data-fading]::before {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: ${o}px;
  clip-path: inset(0 round ${o}px);
  background: ${u};
  -webkit-mask-image:
    linear-gradient(white, transparent 28px, transparent calc(100% - 28px), white),
    linear-gradient(to right, white, transparent 28px, transparent calc(100% - 28px), white);
  -webkit-mask-composite: source-over;
  mask-image:
    linear-gradient(white, transparent 28px, transparent calc(100% - 28px), white),
    linear-gradient(to right, white, transparent 28px, transparent calc(100% - 28px), white);
  mask-composite: add;
  pointer-events: none;
  z-index: 1;
  will-change: opacity, filter;
  opacity: calc(var(--beam-opacity-${e}) * ${X} * var(--beam-inner-opacity, 1) * var(--beam-strength, 1));
  ${H}
}

[data-beam="${e}"] [data-beam-bloom] {
  display: none;
  position: absolute;
  inset: 0;
  border-radius: ${o}px;
  clip-path: inset(0 round ${o}px);
  background: ${S};
  -webkit-mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  -webkit-mask-composite: xor;
  mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  mask-composite: exclude;
  padding: ${a}px;
  pointer-events: none;
  z-index: 3;
  will-change: opacity;
  opacity: 0;
}

[data-beam="${e}"][data-active] [data-beam-bloom],
[data-beam="${e}"][data-fading] [data-beam-bloom] {
  display: block;
  opacity: calc(var(--beam-opacity-${e}) * ${Y} * var(--beam-bloom-opacity, 1) * var(--beam-strength, 1));
  ${k}
}

@keyframes beam-fade-in-${e} { to { --beam-opacity-${e}: 1; } }
@keyframes beam-fade-out-${e} { from { --beam-opacity-${e}: 1; } to { --beam-opacity-${e}: 0; } }
${Z(e)}

@media (prefers-reduced-motion: reduce) {
  [data-beam="${e}"][data-active],
  [data-beam="${e}"][data-fading],
  [data-beam="${e}"][data-active]::after,
  [data-beam="${e}"][data-fading]::after,
  [data-beam="${e}"][data-active]::before,
  [data-beam="${e}"][data-fading]::before,
  [data-beam="${e}"][data-active] [data-beam-bloom],
  [data-beam="${e}"][data-fading] [data-beam-bloom] {
    animation: none !important;
  }
}
`;
}
function Ho(r) {
  const {
    id: e,
    borderRadius: o,
    duration: a,
    strokeOpacity: t,
    innerOpacity: s,
    bloomOpacity: i,
    colorVariant: c,
    staticColors: f,
    brightness: l,
    saturation: d,
    hueRange: n,
    theme: b,
    hairlineOpacity: g = 0,
    glowSize: v = 1
  } = r, y = b === "dark", m = c === "mono" ? 0.5 : 1, z = (t * m).toFixed(2), X = (s * m).toFixed(2), Y = (i * m).toFixed(2), W = y ? "70, 70, 70" : "0, 0, 0", x = g.toFixed(2), $ = `linear-gradient(rgba(${W}, ${x}), rgba(${W}, ${x}))`, { op: h } = ye("pulse-outside", b, a), H = 0.95, k = 0.9, O = L(y ? 3 : 6, v), u = L(y ? 22.5 : 15, v), S = l.toFixed(2), I = d.toFixed(2), _ = f ? `filter: brightness(${S}) saturate(${I});` : `filter: hue-rotate(calc(var(--beam-hue-base, 0deg) + var(--beam-hue-${e}))) brightness(${S}) saturate(${I});`, F = `brightness(var(--beam-glow-brightness, ${S})) saturate(var(--beam-glow-saturate, ${I}))`, U = f ? `filter: blur(var(--beam-core-blur, ${O}px)) ${F};` : `filter: blur(var(--beam-core-blur, ${O}px)) hue-rotate(calc(var(--beam-hue-base, 0deg) + var(--beam-hue-${e}))) ${F};`, R = f ? `filter: blur(var(--beam-bloom-blur, ${u}px)) ${F};` : `filter: blur(var(--beam-bloom-blur, ${u}px)) hue-rotate(calc(var(--beam-hue-base, 0deg) + var(--beam-hue-${e}))) ${F};`, T = Pe(Le, c, e), V = Pe(Le, c, e), ce = Te(xo, c, 1 - h * 0.5), le = g > 0 ? `${T},
    ${$}` : T;
  return `
${je(e)}

[data-beam="${e}"] {
  position: relative;
  border-radius: ${o}px;
  overflow: visible;
  isolation: isolate;
}

[data-beam="${e}"][data-active] {
${ie(e, "beam-fade-in", 0.6)}
}

[data-beam="${e}"][data-fading] {
${ie(e, "beam-fade-out", 0.5)}
}
${g > 0 ? `
/* Idle hairline — painted above the (opaque) child in the inner 1px edge ring so
   it overlaps a standard inset component border exactly. */
[data-beam="${e}"]::after {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: ${o}px;
  padding: 1px;
  clip-path: inset(0 round ${o}px);
  background: ${$};
  -webkit-mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  -webkit-mask-composite: xor;
  mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  mask-composite: exclude;
  pointer-events: none;
  z-index: 2;
}
` : ""}
[data-beam="${e}"][data-active]::after,
[data-beam="${e}"][data-fading]::after {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: ${o}px;
  padding: 1px;
  clip-path: inset(0 round ${o}px);
  background: ${le};
  -webkit-mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  -webkit-mask-composite: xor;
  mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  mask-composite: exclude;
  pointer-events: none;
  z-index: 2;
  will-change: opacity, filter;
  opacity: calc(var(--beam-opacity-${e}) * ${z} * var(--beam-stroke-opacity, 1) * var(--beam-strength, 1));
  ${_}
}

[data-beam="${e}"][data-active]::before,
[data-beam="${e}"][data-fading]::before {
  content: "";
  position: absolute;
  inset: -10px;
  z-index: -1;
  border-radius: ${o + 10}px;
  background: ${V};
  transform: scale(${H}, ${k});
  pointer-events: none;
  will-change: opacity, filter;
  opacity: calc(var(--beam-opacity-${e}) * ${X} * var(--beam-inner-opacity, 1) * var(--beam-strength, 1));
  ${U}
}

[data-beam="${e}"] [data-beam-bloom] {
  display: none;
  position: absolute;
  inset: -30px;
  z-index: -1;
  border-radius: ${o + 30}px;
  background: ${ce};
  transform: scale(${H}, ${k});
  pointer-events: none;
  will-change: transform;
  opacity: 0;
}

[data-beam="${e}"][data-active] [data-beam-bloom],
[data-beam="${e}"][data-fading] [data-beam-bloom] {
  display: block;
  opacity: calc(var(--beam-opacity-${e}) * ${Y} * var(--beam-bloom-opacity, 1) * var(--beam-strength, 1));
  ${R}
}

@keyframes beam-fade-in-${e} { to { --beam-opacity-${e}: 1; } }
@keyframes beam-fade-out-${e} { from { --beam-opacity-${e}: 1; } to { --beam-opacity-${e}: 0; } }
${Z(e)}

@media (prefers-reduced-motion: reduce) {
  [data-beam="${e}"][data-active],
  [data-beam="${e}"][data-fading],
  [data-beam="${e}"][data-active]::after,
  [data-beam="${e}"][data-fading]::after,
  [data-beam="${e}"][data-active]::before,
  [data-beam="${e}"][data-fading]::before,
  [data-beam="${e}"][data-active] [data-beam-bloom],
  [data-beam="${e}"][data-fading] [data-beam-bloom] {
    animation: none !important;
  }
}
`;
}
function Xo(r) {
  const {
    id: e,
    borderRadius: o,
    borderWidth: a,
    duration: t,
    strokeOpacity: s,
    innerOpacity: i,
    bloomOpacity: c,
    innerShadow: f,
    colorVariant: l,
    staticColors: d,
    brightness: n,
    saturation: b,
    hueRange: g,
    theme: v,
    glowSize: y = 1
  } = r, m = Math.max(0, o - a), z = v === "dark", X = s, Y = i, W = c, x = d ? "" : `animation: beam-hue-shift-${e} 12s ease-in-out infinite;`, $ = d ? "" : `animation: beam-hue-shift-bloom-${e} 8s ease-in-out infinite;`, h = d ? "" : `
@keyframes beam-hue-shift-${e} {
  0% { filter: hue-rotate(calc(var(--beam-hue-base, 0deg) - ${g}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
  50% { filter: hue-rotate(calc(var(--beam-hue-base, 0deg) + ${g}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
  100% { filter: hue-rotate(calc(var(--beam-hue-base, 0deg) - ${g}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
}

@keyframes beam-hue-shift-bloom-${e} {
  0% { filter: blur(${L(8, y)}px) hue-rotate(calc(var(--beam-hue-base, 0deg) - ${g + 10}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
  50% { filter: blur(${L(8, y)}px) hue-rotate(calc(var(--beam-hue-base, 0deg) + ${g + 10}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
  100% { filter: blur(${L(8, y)}px) hue-rotate(calc(var(--beam-hue-base, 0deg) - ${g + 10}deg)) brightness(${n.toFixed(2)}) saturate(${b.toFixed(2)}); }
}`, H = z ? `radial-gradient(
        ellipse calc(24px * var(--beam-w-${e})) calc(28px * var(--beam-h-${e})) at calc(var(--beam-x-${e}) * 100%) calc(100% + 2px),
        rgba(255, 255, 255, 0.38) 0%,
        rgba(255, 255, 255, 0.12) 30%,
        transparent 65%
      )` : `radial-gradient(
        ellipse calc(35px * var(--beam-w-${e})) calc(28px * var(--beam-h-${e})) at calc(var(--beam-x-${e}) * 100%) calc(100% + 2px),
        rgba(0, 0, 0, 0.6) 0%,
        rgba(0, 0, 0, 0.25) 35%,
        transparent 70%
      )`, k = co(l, z, e), O = bo(l, e), u = fo(l, z, e), S = l === "mono" ? "filter: blur(6px);" : "";
  return `
@property --beam-x-${e} {
  syntax: "<number>";
  initial-value: 0;
  inherits: true;
}

@property --beam-w-${e} {
  syntax: "<number>";
  initial-value: 1;
  inherits: true;
}

@property --beam-h-${e} {
  syntax: "<number>";
  initial-value: 1;
  inherits: true;
}

@property --beam-spike-${e} {
  syntax: "<number>";
  initial-value: 1;
  inherits: true;
}

@property --beam-spike2-${e} {
  syntax: "<number>";
  initial-value: 1;
  inherits: true;
}

@property --beam-edge-${e} {
  syntax: "<number>";
  initial-value: 1;
  inherits: true;
}

@property --beam-opacity-${e} {
  syntax: "<number>";
  initial-value: 0;
  inherits: true;
}

[data-beam="${e}"] {
  position: relative;
  border-radius: ${o}px;
  overflow: hidden;
}

[data-beam="${e}"][data-active] {
  animation:
    beam-travel-${e} ${t}s linear infinite,
    beam-edge-fade-${e} ${t}s linear infinite,
    beam-breathe-${e} ${(t * 1.3).toFixed(1)}s ease-in-out infinite,
    beam-spike-${e} ${(t * 1.33).toFixed(1)}s ease-in-out infinite,
    beam-spike2-${e} ${(t * 1.7).toFixed(1)}s ease-in-out infinite,
    beam-fade-in-${e} 0.6s ease forwards;
}

[data-beam="${e}"][data-fading] {
  animation:
    beam-travel-${e} ${t}s linear infinite,
    beam-edge-fade-${e} ${t}s linear infinite,
    beam-breathe-${e} ${(t * 1.3).toFixed(1)}s ease-in-out infinite,
    beam-spike-${e} ${(t * 1.33).toFixed(1)}s ease-in-out infinite,
    beam-spike2-${e} ${(t * 1.7).toFixed(1)}s ease-in-out infinite,
    beam-fade-out-${e} 0.5s ease forwards;
}

[data-beam="${e}"][data-active]::after,
[data-beam="${e}"][data-fading]::after {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: ${m}px;
  padding: ${a}px;
  clip-path: inset(0 round ${o}px);
  background: ${H}, ${k};
  -webkit-mask:
    radial-gradient(
      ellipse calc(78px * var(--beam-w-${e})) calc(60px * var(--beam-h-${e})) at calc(var(--beam-x-${e}) * 100%) 100%,
      white 0%, rgba(255, 255, 255, 0.5) 45%, transparent 100%
    ),
    linear-gradient(#fff 0 0) content-box,
    linear-gradient(#fff 0 0);
  -webkit-mask-composite: source-in, xor;
  mask:
    radial-gradient(
      ellipse calc(78px * var(--beam-w-${e})) calc(60px * var(--beam-h-${e})) at calc(var(--beam-x-${e}) * 100%) 100%,
      white 0%, rgba(255, 255, 255, 0.5) 45%, transparent 100%
    ),
    linear-gradient(#fff 0 0) content-box,
    linear-gradient(#fff 0 0);
  mask-composite: intersect, exclude;
  pointer-events: none;
  z-index: 2;
  opacity: calc(var(--beam-opacity-${e}) * var(--beam-edge-${e}) * ${X.toFixed(2)} * var(--beam-stroke-opacity, 1) * var(--beam-strength, 1));
  ${x}
}

[data-beam="${e}"][data-active]::before,
[data-beam="${e}"][data-fading]::before {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: ${o}px;
  background: ${O};
  box-shadow: inset 0 0 9px 1px ${f};
  -webkit-mask-image:
    radial-gradient(
      ellipse calc(78px * var(--beam-w-${e})) calc(60px * var(--beam-h-${e})) at calc(var(--beam-x-${e}) * 100%) 100%,
      white 0%, rgba(255, 255, 255, 0.5) 45%, transparent 100%
    ),
    linear-gradient(white, transparent 28px, transparent calc(100% - 28px), white),
    linear-gradient(to right, white, transparent 28px, transparent calc(100% - 28px), white);
  -webkit-mask-composite: source-in, source-over;
  mask-image:
    radial-gradient(
      ellipse calc(78px * var(--beam-w-${e})) calc(60px * var(--beam-h-${e})) at calc(var(--beam-x-${e}) * 100%) 100%,
      white 0%, rgba(255, 255, 255, 0.5) 45%, transparent 100%
    ),
    linear-gradient(white, transparent 28px, transparent calc(100% - 28px), white),
    linear-gradient(to right, white, transparent 28px, transparent calc(100% - 28px), white);
  mask-composite: intersect, add;
  pointer-events: none;
  z-index: 1;
  opacity: calc(var(--beam-opacity-${e}) * var(--beam-edge-${e}) * ${Y.toFixed(2)} * var(--beam-inner-opacity, 1) * var(--beam-strength, 1));
  clip-path: inset(0 round ${o}px);
  ${x}
}

[data-beam="${e}"] [data-beam-bloom] {
  display: none;
  position: absolute;
  inset: 0;
  border-radius: ${m}px;
  clip-path: inset(0 round ${o}px);
  padding: 0;
  -webkit-mask: radial-gradient(
    ellipse calc(84px * var(--beam-w-${e})) calc(110px * var(--beam-h-${e})) at calc(var(--beam-x-${e}) * 100%) 100%,
    white 0%, rgba(255, 255, 255, 0.5) 35%, transparent 100%
  );
  -webkit-mask-composite: source-over;
  mask: radial-gradient(
    ellipse calc(84px * var(--beam-w-${e})) calc(110px * var(--beam-h-${e})) at calc(var(--beam-x-${e}) * 100%) 100%,
    white 0%, rgba(255, 255, 255, 0.5) 35%, transparent 100%
  );
  mask-composite: add;
  background: ${u};
  ${S}
  pointer-events: none;
  z-index: 3;
  opacity: 0;
}

[data-beam="${e}"][data-active] [data-beam-bloom],
[data-beam="${e}"][data-fading] [data-beam-bloom] {
  display: block;
  opacity: calc(var(--beam-opacity-${e}) * var(--beam-edge-${e}) * ${W.toFixed(2)} * var(--beam-bloom-opacity, 1) * var(--beam-strength, 1));
  ${$}
}

@keyframes beam-travel-${e} {
  0%   { --beam-x-${e}: 0.06;  --beam-w-${e}: 0.5; }
  10%  { --beam-x-${e}: 0.15;  --beam-w-${e}: 0.8; }
  20%  { --beam-x-${e}: 0.25;  --beam-w-${e}: 1.1; }
  30%  { --beam-x-${e}: 0.35;  --beam-w-${e}: 1.3; }
  40%  { --beam-x-${e}: 0.44;  --beam-w-${e}: 1.45; }
  50%  { --beam-x-${e}: 0.5;   --beam-w-${e}: 1.5; }
  60%  { --beam-x-${e}: 0.56;  --beam-w-${e}: 1.45; }
  70%  { --beam-x-${e}: 0.65;  --beam-w-${e}: 1.3; }
  80%  { --beam-x-${e}: 0.75;  --beam-w-${e}: 1.1; }
  90%  { --beam-x-${e}: 0.85;  --beam-w-${e}: 0.8; }
  100% { --beam-x-${e}: 0.94;  --beam-w-${e}: 0.5; }
}

@keyframes beam-edge-fade-${e} {
  0%    { --beam-edge-${e}: 0; }
  12.5% { --beam-edge-${e}: 0; }
  32.5% { --beam-edge-${e}: 1; }
  67.5% { --beam-edge-${e}: 1; }
  87.5% { --beam-edge-${e}: 0; }
  100%  { --beam-edge-${e}: 0; }
}

@keyframes beam-breathe-${e} {
  0%, 100% { --beam-h-${e}: 0.8; }
  25%      { --beam-h-${e}: 1.25; }
  55%      { --beam-h-${e}: 0.85; }
  80%      { --beam-h-${e}: 1.3; }
}

@keyframes beam-spike-${e} {
  0%   { --beam-spike-${e}: 0.8; }
  25%  { --beam-spike-${e}: 1.3; }
  50%  { --beam-spike-${e}: 0.9; }
  75%  { --beam-spike-${e}: 1.4; }
  100% { --beam-spike-${e}: 0.8; }
}

@keyframes beam-spike2-${e} {
  0%   { --beam-spike2-${e}: 1.2; }
  25%  { --beam-spike2-${e}: 0.7; }
  50%  { --beam-spike2-${e}: 1.4; }
  75%  { --beam-spike2-${e}: 0.8; }
  100% { --beam-spike2-${e}: 1.2; }
}

@keyframes beam-fade-in-${e} {
  to { --beam-opacity-${e}: 1; }
}

@keyframes beam-fade-out-${e} {
  from { --beam-opacity-${e}: 1; }
  to { --beam-opacity-${e}: 0; }
}
${h}
${Z(e)}
`;
}
const ne = /* @__PURE__ */ new Set();
let D = null, $e = 0;
const Yo = 1e3 / 30 - 2, So = Math.PI * 2;
function Ae(r) {
  return (1 - Math.cos(So * r)) / 2;
}
function Ne(r) {
  if (D = requestAnimationFrame(Ne), r - $e < Yo) return;
  $e = r;
  const e = r / 1e3;
  ne.forEach(({ el: o, config: a }) => {
    for (const t of a.oscillators) {
      const s = (e - t.delay) / t.period, i = t.a + (t.b - t.a) * Ae(s);
      o.style.setProperty(
        t.prop,
        t.unit === "px" ? `${i.toFixed(2)}px` : i.toFixed(4)
      );
    }
    if (a.hue) {
      const { prop: t, range: s, period: i, continuous: c } = a.hue, f = c ? e / i % 1 * s : -s + 2 * s * Ae(e / i);
      o.style.setProperty(t, `${f.toFixed(2)}deg`);
    }
  });
}
function Oo() {
  D == null && ($e = 0, D = requestAnimationFrame(Ne));
}
function Fo() {
  ne.size === 0 && D != null && (cancelAnimationFrame(D), D = null);
}
function Ro(r, e) {
  const o = { el: r, config: e };
  return ne.add(o), Oo(), () => {
    ne.delete(o), Fo();
  };
}
function qo(r) {
  const e = r && typeof r == "object" ? r.mood : r, o = r && typeof r == "object" && typeof r.reaction == "number" ? r.reaction : 1, a = Math.max(0, Math.min(1, o));
  return e === "frustrated" ? { confused: 0, frustrated: a } : e === "confused" || e === "lost" ? { confused: a, frustrated: 0 } : { confused: 0, frustrated: 0 };
}
function Mo() {
  const [r, e] = N(() => typeof window > "u" || window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
  return C(() => {
    if (typeof window > "u") return;
    const o = window.matchMedia("(prefers-color-scheme: dark)"), a = (t) => {
      e(t.matches ? "dark" : "light");
    };
    return o.addEventListener("change", a), () => o.removeEventListener("change", a);
  }, []), r;
}
function Io(r, e) {
  return r === "auto" ? e : r;
}
const To = Je(
  function({
    children: e,
    size: o = "md",
    look: a = "glow",
    mood: t,
    done: s = !1,
    success: i,
    colorVariant: c = "colorful",
    theme: f = "dark",
    staticColors: l = !1,
    duration: d,
    active: n = !0,
    borderRadius: b,
    brightness: g,
    saturation: v,
    hueRange: y = 30,
    glowSize: m = 1,
    strength: z = 1,
    className: X,
    style: Y,
    css: W,
    onActivate: x,
    onDeactivate: $,
    onAnimationEnd: h,
    ...H
  }, k) {
    const u = eo().replace(/:/g, "-"), S = Mo(), I = te(null), _ = n && (a === "dither" || !s), [F, U] = N(_), [R, T] = N(!1), [V, ce] = N(!0), [le, Ue] = N(null), [ke, ve] = N({ x: 1, y: 1 });
    C(() => {
      if (b != null) return;
      const p = I.current;
      if (!p) return;
      const w = () => {
        const M = p.firstElementChild;
        if (!M) return;
        const me = getComputedStyle(M), j = parseFloat(me.borderTopLeftRadius);
        !isNaN(j) && j > 0 && Ue(j);
      };
      w();
      const E = new MutationObserver(w);
      return E.observe(p, { childList: !0, subtree: !1 }), () => E.disconnect();
    }, [b, e]), C(() => {
      _ && !F && !R ? U(!0) : !_ && F && !R && T(!0);
    }, [_, F, R]), C(() => {
      const p = I.current;
      if (!p || typeof IntersectionObserver > "u") return;
      const w = new IntersectionObserver(
        (E) => {
          for (const M of E) ce(M.isIntersecting);
        },
        // Start animating slightly before the element scrolls into view.
        { rootMargin: "256px" }
      );
      return w.observe(p), () => w.disconnect();
    }, []), C(() => {
      if (o !== "pulse-outside") {
        ve({ x: 1, y: 1 });
        return;
      }
      const p = I.current;
      if (!p) return;
      const w = 350, E = 140, M = 0.35, me = 4, j = (re) => Math.max(M, Math.min(me, re)), Oe = () => {
        const re = p.firstElementChild;
        if (!re) return;
        const ae = re.getBoundingClientRect();
        if (!ae.width || !ae.height) return;
        const qe = +j(ae.width / w).toFixed(3), Me = +j(ae.height / E).toFixed(3);
        ve((xe) => xe.x === qe && xe.y === Me ? xe : { x: qe, y: Me });
      };
      if (Oe(), typeof ResizeObserver > "u") return;
      const Fe = p.firstElementChild;
      if (!Fe) return;
      const Re = new ResizeObserver(Oe);
      return Re.observe(Fe), () => Re.disconnect();
    }, [o, e]);
    const Ve = Ge(
      (p) => {
        const w = p.animationName;
        w.includes("fade-out") ? (U(!1), T(!1), $ == null || $()) : w.includes("fade-in") && (x == null || x()), h == null || h(p);
      },
      [x, $, h]
    ), P = Io(f, S), q = ue[o][P], be = oo[o], pe = o === "pulse-inner" || o === "pulse-outside", G = a === "dither", fe = b ?? le ?? be.borderRadius, J = d ?? (o === "line" ? 3.1 : pe ? 2.3 : 1.96), we = v ?? q.saturation, We = g ?? q.brightness ?? 1.3, ee = o === "line" ? Math.min(y, 13) : y, oe = c === "mono" ? !0 : l, He = Ee(
      () => (
        // The dither draws on canvases of its own: the wrapper only holds
        // them, under the element outside and over its face inside. A
        // success moment draws past the element, so nothing is cut then.
        G ? `[data-beam="${u}"] {
  position: relative;
  border-radius: ${fe}px;
  isolation: isolate;
  overflow: ${o === "pulse-outside" || i ? "visible" : "hidden"};
}` : ko({
          id: u,
          borderRadius: fe,
          borderWidth: be.borderWidth,
          duration: J,
          strokeOpacity: q.strokeOpacity,
          innerOpacity: q.innerOpacity,
          bloomOpacity: q.bloomOpacity,
          innerShadow: q.innerShadow,
          size: o,
          colorVariant: c,
          staticColors: oe,
          brightness: We,
          saturation: we,
          hueRange: ee,
          theme: P,
          hairlineOpacity: q.hairlineOpacity,
          glowSize: m
        })
      ),
      [
        G,
        !!i,
        u,
        fe,
        be.borderWidth,
        J,
        q.strokeOpacity,
        q.innerOpacity,
        q.bloomOpacity,
        q.innerShadow,
        q.hairlineOpacity,
        o,
        c,
        oe,
        We,
        we,
        ee,
        m,
        P
      ]
    ), ge = Ee(
      () => pe && !G ? yo(o, P, J, ee, oe, u) : null,
      [pe, G, o, P, J, ee, oe, u]
    ), K = te(null), de = {
      size: o,
      theme: P,
      colorVariant: c,
      strength: z,
      duration: d,
      done: s,
      success: i ?? null
    }, Xe = te(de);
    Xe.current = de;
    const Q = qo(t), Ye = te(Q);
    Ye.current = Q;
    const Se = G && F && !R;
    C(() => {
      if (!Se) return;
      const p = I.current;
      if (!p) return;
      let w = !1, E = 0;
      return import("./index-J30hguD-.js").then(({ createDither: M }) => {
        w || (K.current = M(p, Xe.current, Ye.current), E = window.setTimeout(() => x == null ? void 0 : x(), 600));
      }), () => {
        var M;
        w = !0, clearTimeout(E), (M = K.current) == null || M.destroy(), K.current = null;
      };
    }, [Se]), C(() => {
      var p;
      (p = K.current) == null || p.update(de);
    }, [o, P, c, z, d, s, i]), C(() => {
      var p;
      (p = K.current) == null || p.setMood(Q);
    }, [Q.confused, Q.frustrated]), C(() => {
      !G || !R || (U(!1), T(!1), $ == null || $());
    }, [G, R]), C(() => {
      var w;
      if (!ge || !(F || R) || !V) return;
      const p = I.current;
      if (p && !(typeof window < "u" && ((w = window.matchMedia) != null && w.call(window, "(prefers-reduced-motion: reduce)").matches)))
        return Ro(p, ge);
    }, [ge, F, R, V]);
    const Ke = Ge(
      (p) => {
        I.current = p, typeof k == "function" ? k(p) : k && (k.current = p);
      },
      [k]
    ), Qe = {
      ...Y ?? {},
      "--beam-strength": Math.max(0, Math.min(1, z)),
      ...o === "pulse-outside" ? { "--pulse-glow-sx": ke.x, "--pulse-glow-sy": ke.y } : {}
    };
    return /* @__PURE__ */ Ie(Ze, { children: [
      /* @__PURE__ */ Ce("style", { children: W ? `${He}
${W.split("{id}").join(u)}` : He }),
      /* @__PURE__ */ Ie(
        "div",
        {
          ...H,
          ref: Ke,
          "data-beam": u,
          "data-look": G ? "dither" : void 0,
          "data-active": F && !R ? "" : void 0,
          "data-fading": R ? "" : void 0,
          "data-paused": F && !R && !V ? "" : void 0,
          className: X,
          style: Qe,
          onAnimationEnd: Ve,
          children: [
            e,
            !G && /* @__PURE__ */ Ce("div", { "data-beam-bloom": !0 })
          ]
        }
      )
    ] });
  }
), Co = {
  calm: {
    strength: 1.9,
    magnet: 0,
    type: "rotate",
    region: "inner",
    pixelSize: 1,
    fill: 0.53,
    duration: 1.4,
    speed: 0.55,
    depth: 16,
    stroke: 1.15,
    wash: 0.65,
    edgeWidth: 1.15,
    head: 0.55,
    lean: 0.59,
    arc: 0.46,
    unequal: 0.35,
    track: 2,
    halo: 1,
    dust: 0.6,
    doneFade: 0.35,
    brightness: 1.35,
    saturation: 1.95
  },
  moods: {
    confused: {
      strength: 0.85,
      density: 0.7,
      speed: 0.385,
      head: 0.44,
      swing: 0.7,
      wander: 0.7,
      unequal: 0.561,
      halo: 0.85,
      dust: 0.88,
      dustAmount: 0.6
    },
    frustrated: {
      strength: 0.7,
      density: 0.45,
      whiten: 0.4,
      head: 0.275,
      swing: 0.4,
      wander: 0.4,
      unequal: 0.396,
      halo: 0.6,
      dust: 0.66,
      dustAmount: 0.35,
      brightness: 1.08,
      saturation: 0.3
    }
  }
}, Go = {
  calm: {
    magnet: 0.6,
    type: "rotate",
    region: "inner",
    pixelSize: 0.7,
    whiten: 1.3,
    duration: 2.8,
    depth: 71,
    stroke: 1.15,
    wash: 0.35,
    edgeWidth: 1.8,
    lean: 0.51,
    arc: 0.58,
    unequal: 1,
    track: 1,
    ghost: "all",
    ghostAlpha: 0,
    halo: 0.8,
    dust: 1.45,
    doneFade: 0.35,
    brightness: 1.45
  },
  moods: {
    confused: {},
    frustrated: { strength: 0.65, opacity: 0.9, speed: 0.8, levels: 5, edgeWidth: 0.4, saturation: 0.65 }
  }
}, Eo = {
  calm: {
    strength: 1.5,
    opacity: 0.86,
    magnetReach: 1.25,
    type: "line",
    region: "inner",
    pixelSize: 0.9,
    fill: 0.53,
    duration: 3.1,
    depth: 69,
    stroke: 0.9,
    wash: 0.65,
    edgeWidth: 1.3,
    arc: 0.46,
    headSize: 0.65,
    glowHeight: 0.3,
    rayHeight: 0.6,
    bloom: 1.05,
    halo: 1,
    dust: 0.85,
    dustSize: 0.7,
    brightness: 1.35
  },
  moods: {
    confused: {
      strength: 1.275,
      magnet: 0.42,
      density: 0.7,
      speed: 0.7,
      head: 0.72,
      rayHeight: 0.51,
      bloom: 0.84,
      halo: 0.85,
      dust: 0.68,
      dustAmount: 0.6
    },
    frustrated: {
      strength: 1.05,
      magnet: 0,
      density: 0.45,
      whiten: 0.4,
      speed: 0.45,
      head: 0.45,
      glowHeight: 0.255,
      rayHeight: 0.42,
      bloom: 0.525,
      halo: 0.6,
      dust: 0.51,
      dustAmount: 0.35,
      brightness: 1.08,
      saturation: 0.66
    }
  }
}, De = {
  strength: 1.6,
  offset: 3,
  gap: 4,
  type: "pulse",
  region: "outer",
  pixelSize: 1.22,
  fill: 0.4,
  whiten: 0.45,
  duration: 2.6,
  speed: 0.9,
  depth: 18,
  stroke: 1.05,
  wash: 1.35,
  edgeWidth: 0.75,
  falloff: 3.4,
  head: 1.05,
  headSize: 1.6,
  spread: 2,
  blobSoftness: 1.05,
  swing: 1.2,
  wander: 1.3,
  hide: 0.2,
  unequal: 1,
  ghostSize: 0.23,
  halo: 0.95,
  dust: 4,
  dustDrift: 22,
  dustAmount: 4,
  dustScatter: 1.4,
  dustRadial: 1,
  quake: 2.2,
  quakeEvery: 3.4,
  quakeSpeed: 38,
  quakeWidth: 9,
  hueRange: 4,
  brightness: 1.65,
  saturation: 1.1,
  pad: 33
}, ze = {
  confused: {
    strength: 0.7,
    opacity: 0.73,
    magnet: 0.42,
    density: 0.7,
    speed: 0.63,
    head: 0.84,
    swing: 0.84,
    wander: 0.91,
    unequal: 0.85,
    halo: 0.807,
    dust: 3.2,
    dustAmount: 2.4,
    quake: 1.1
  },
  frustrated: {
    strength: 1.12,
    opacity: 0.7,
    magnet: 0,
    density: 1.1,
    whiten: 0.18,
    speed: 0.405,
    head: 0.525,
    swing: 0.48,
    wander: 0.52,
    unequal: 0.6,
    halo: 0.57,
    dust: 2.4,
    dustDrift: 11,
    dustAmount: 1.4,
    brightness: 1.32,
    saturation: 0.6,
    quake: 0.6
  }
}, Lo = { calm: De, moods: ze }, Po = {
  calm: {
    ...De,
    region: "inner",
    offset: 0,
    gap: 0,
    strength: 1,
    pixelSize: 1,
    fill: 0.5,
    depth: 20,
    falloff: 2.6,
    stroke: 0.9,
    wash: 0.8,
    dust: 2,
    dustDrift: -10,
    dustAmount: 2,
    dustRadial: 0,
    quake: 0
  },
  moods: {
    confused: { ...ze.confused, strength: 0.9, dust: 1.6, dustAmount: 1.2, quake: 0 },
    frustrated: { ...ze.frustrated, strength: 0.8, density: 0.8, dust: 1.2, dustDrift: -6, dustAmount: 0.7, quake: 0 }
  }
}, jo = {
  sm: Co,
  md: Go,
  line: Eo,
  "pulse-outside": Lo,
  "pulse-inner": Po
};
export {
  To as BorderBeam,
  To as default,
  jo as ditherPresets,
  oo as sizePresets,
  ue as sizeThemePresets,
  _o as themeColors
};
