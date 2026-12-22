/** Canvas drawings behind Tamurt's gestures: colour that spreads in diamond tiles, and a sunrise over the logo's mountains. */

const smooth = (v: number) => { const t = v < 0 ? 0 : v > 1 ? 1 : v; return t * t * (3 - 2 * t); };
/** A fixed "random" number per tile, so tiles never flicker between frames. */
const hash = (a: number, b: number) => { const s = Math.sin(a * 127.1 + b * 311.7) * 43758.5453; return s - Math.floor(s); };

/** Sizes the canvas for the screen's pixel density and clears it. */
export function prepare(cv: HTMLCanvasElement, w: number, h: number) {
  const dpr = Math.min(window.devicePixelRatio || 1, 2.5);
  const W = Math.max(1, Math.round(w * dpr)), H = Math.max(1, Math.round(h * dpr));
  if (cv.width !== W || cv.height !== H) { cv.width = W; cv.height = H; }
  const g = cv.getContext("2d")!;
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.globalCompositeOperation = "source-over";
  g.clearRect(0, 0, w, h);
  return g;
}

function diamond(p: Path2D, cx: number, cy: number, r: number) {
  p.moveTo(cx, cy - r); p.lineTo(cx + r, cy); p.lineTo(cx, cy + r); p.lineTo(cx - r, cy); p.closePath();
}

const TILE = 8;

/**
 * Colour filling a strip from one side up to `reveal` pixels. Its front breaks into diamonds
 * that grow until they close the gaps. `from` is the side the colour comes from.
 */
export function tileSweep(cv: HTMLCanvasElement, w: number, h: number, reveal: number, from: "left" | "right", colors: string[]) {
  const g = prepare(cv, w, h);
  if (reveal <= 0) return;
  const edge = Math.min(96, 16 + reveal * 0.5);
  const solid = Math.max(0, reveal - edge);
  const p = new Path2D();
  p.rect(0, 0, solid, h);
  for (let i = Math.floor(solid / TILE); i * TILE < reveal + TILE; i++) {
    for (let j = 0; j * TILE < h + TILE; j++) {
      const x = (i + 0.5) * TILE, y = (j + 0.5) * TILE;
      const k = (reveal - x) / edge;
      const s = smooth(k * 1.9 - hash(i, j) * 0.85);
      if (s > 0.04) diamond(p, x, y, TILE * s);
    }
  }
  const grad = g.createLinearGradient(0, 0, w, 0);
  colors.forEach((c, i) => grad.addColorStop(i / Math.max(1, colors.length - 1), c));
  g.save();
  if (from === "right") { g.translate(w, 0); g.scale(-1, 1); }
  g.fillStyle = grad;
  g.fill(p);
  g.restore();
}

// the ridge, snow and dunes of brand/tamurt-logo.svg, in its own 464 x 340 box
const RIDGE = "M0 136 L110 36 L176 94 L290 22 L432 136 V330 H0 Z";
const SNOW = "M0 136 L110 36 L176 94 L290 22 L432 136 L432 150 L332 66 L312 76 L290 54 L260 78 L242 68 L176 108 L142 82 L126 92 L110 72 L94 88 L80 78 L0 150 Z";
let ridge: Path2D | null = null, snow: Path2D | null = null;

export interface SceneState { pull: number; ready: number; busy: boolean; time: number; done: number; dark: boolean }

/** Sunrise over the mountains: the sun climbs with `ready` (0..1), shines while `busy`, bursts at `done`. */
export function sunrise(cv: HTMLCanvasElement, w: number, h: number, s: SceneState) {
  const g = prepare(cv, w, h);
  if (h < 2) return;
  ridge ||= new Path2D(RIDGE); snow ||= new Path2D(SNOW);
  const up = smooth(s.ready), t = s.time / 1000;
  // sky: night to dawn as you pull
  const sky = g.createLinearGradient(0, 0, w, h * 0.9);
  const mix = (a: number[], b: number[]) => `rgb(${a.map((v, i) => Math.round(v + (b[i] - v) * up)).join(",")})`;
  if (s.dark) { sky.addColorStop(0, mix([10, 28, 38], [16, 92, 84])); sky.addColorStop(0.55, mix([18, 34, 58], [74, 96, 150])); sky.addColorStop(1, mix([34, 26, 56], [226, 118, 74])); }
  else { sky.addColorStop(0, mix([176, 214, 210], [126, 208, 196])); sky.addColorStop(0.55, mix([190, 204, 226], [168, 196, 240])); sky.addColorStop(1, mix([214, 206, 224], [255, 186, 128])); }
  g.fillStyle = sky; g.fillRect(0, 0, w, h);
  // stars fade out as the sun comes
  if (s.dark) {
    g.fillStyle = "#fff";
    for (let i = 0; i < 34; i++) {
      const tw = 0.5 + 0.5 * Math.sin(t * (1.4 + hash(i, 3) * 2) + i);
      g.globalAlpha = (1 - up * 0.85) * (0.25 + tw * 0.6);
      const r = 0.6 + hash(i, 9) * 0.9;
      g.beginPath(); g.arc(hash(i, 1) * w, hash(i, 2) * 74, r, 0, 7); g.fill();
    }
    g.globalAlpha = 1;
  }
  const cx = w / 2, base = h - 14;
  const size = 0.3, mw = 432 * size, mx = cx - mw / 2, my = base - 34;
  // sun
  const lift = up * 46 + (s.busy ? Math.sin(t * 2.4) * 2 : 0) + s.done * 10;
  const sx = cx + 6, sy = my + 34 - lift, sr = 13 + s.done * 3;
  const glow = g.createRadialGradient(sx, sy, 2, sx, sy, 62 + s.done * 60);
  glow.addColorStop(0, `rgba(255,214,140,${0.75 * up})`); glow.addColorStop(1, "rgba(255,170,80,0)");
  g.fillStyle = glow; g.fillRect(0, 0, w, h);
  const rays = Math.max(0, s.ready - 0.75) * 4;
  if (rays > 0) {
    g.save(); g.translate(sx, sy); g.rotate(s.busy ? t * 1.5 : s.ready * 1.4);
    g.strokeStyle = "#FFD88A"; g.lineWidth = 2.4; g.lineCap = "round";
    for (let i = 0; i < 12; i++) {
      const long = (i % 2 ? 4 : 7) * Math.min(1, rays) + (s.busy ? Math.sin(t * 6 + i * 1.7) * 1.6 : 0) + s.done * 16;
      g.rotate(Math.PI / 6); g.globalAlpha = Math.min(1, rays) * (1 - s.done * 0.7);
      g.beginPath(); g.moveTo(0, sr + 5 + s.done * 10); g.lineTo(0, sr + 5 + s.done * 10 + Math.max(0.5, long)); g.stroke();
    }
    g.restore(); g.globalAlpha = 1;
  }
  g.fillStyle = "#F9B04E"; g.beginPath(); g.arc(sx, sy, sr, 0, 7); g.fill();
  g.fillStyle = "#FFD27A"; g.beginPath(); g.arc(sx - 2, sy - 2, sr * 0.72, 0, 7); g.fill();
  // far ridges drift a little with the pull: depth
  const range = (off: number, y: number, k: number, fill: string) => {
    g.fillStyle = fill; g.beginPath(); g.moveTo(-10, h);
    for (let i = 0; i <= 14; i++) {
      const x = ((i / 14) * 1.2 - 0.1) * w + off;
      g.lineTo(x, y - (i % 2 ? 1 : 0.35) * (14 + hash(i, k) * 20));
    }
    g.lineTo(w + 40, h); g.closePath(); g.fill();
  };
  range((1 - up) * 26 - 8, base + 6, 5, s.dark ? "rgba(26,66,78,.9)" : "rgba(120,170,176,.75)");
  range((up - 1) * 18 + 4, base + 14, 11, s.dark ? "rgba(18,52,58,.95)" : "rgba(86,146,146,.85)");
  // the logo's mountains
  g.save(); g.translate(mx, my + (1 - up) * 12); g.scale(size, size);
  g.fillStyle = "#0F3D38"; g.fill(ridge); g.fillStyle = "#F7EDDA"; g.fill(snow); g.restore();
  // dunes
  const dune = (y: number, amp: number, ph: number, c: string) => {
    g.fillStyle = c; g.beginPath(); g.moveTo(0, h);
    for (let x = 0; x <= w + 8; x += 8) g.lineTo(x, y + Math.sin(x / w * Math.PI * 2 + ph) * amp);
    g.lineTo(w, h); g.closePath(); g.fill();
  };
  dune(base + 1, 5, 0.6 + up * 0.6, "#E07A2A");
  dune(base + 6, 4, 3.4 - up * 0.5, "#F4A043");
  // the lower edge crumbles into the list in diamonds
  const cut = new Path2D(), zone = 26;
  cut.rect(0, 0, w, Math.max(0, h - zone));
  for (let j = Math.floor(Math.max(0, h - zone) / TILE); j * TILE < h; j++) {
    for (let i = 0; i * TILE < w + TILE; i++) {
      const y = (j + 0.5) * TILE, k = (h - y) / zone;
      const sz = smooth(k * 1.6 - hash(i, j + 40) * 0.75);
      if (sz > 0.04) diamond(cut, (i + 0.5) * TILE, y, TILE * sz);
    }
  }
  g.globalCompositeOperation = "destination-in"; g.fillStyle = "#000"; g.fill(cut);
  g.globalCompositeOperation = "source-over";
}
