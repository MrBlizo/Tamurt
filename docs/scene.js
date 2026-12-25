/* The landscape of Tamurt's logo, drawn at any hour of the day. Used by the hero, the playable inbox and the footer. */
(() => {
  const clamp = (v, a = 0, b = 1) => (v < a ? a : v > b ? b : v);
  const ease = (v) => { const t = clamp(v); return t * t * (3 - 2 * t); };
  const hash = (a, b) => { const s = Math.sin(a * 127.1 + b * 311.7) * 43758.5453; return s - Math.floor(s); };
  const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
  const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
  const css = (c, a = 1) => `rgba(${c.map(Math.round).join(",")},${a})`;

  // hour, sky top, sky middle, sky low, colour cast on the land, how strong, night 0..1
  const DAY = [
    [4.5, "#06161f", "#0c2b38", "#1d4a50", "#0a2430", 0.68, 1],
    [6.4, "#143a4c", "#7d5a72", "#f4a660", "#a2563c", 0.34, 0.35],
    [8.6, "#0f5c5e", "#4d9c94", "#e6e2bd", "#f2c27a", 0.12, 0],
    [13, "#0d6466", "#54a8a1", "#d3ebdc", "#e9f3e6", 0.06, 0],
    [16.8, "#125a60", "#6da596", "#f7d698", "#f2b061", 0.16, 0],
    [18.7, "#1b3050", "#a04f63", "#f78a3a", "#b04a2a", 0.36, 0.3],
    [20.2, "#0a1f31", "#1d3a52", "#4a5a70", "#0f2a3a", 0.6, 0.85],
    [23.5, "#06161f", "#0c2b38", "#1d4a50", "#0a2430", 0.68, 1],
  ].map((k) => k.map((v) => (typeof v === "string" ? rgb(v) : v)));
  const wrap = (h) => ((h % 24) + 24) % 24;
  function at(hour) {
    const h = clamp(wrap(hour), DAY[0][0], DAY[DAY.length - 1][0]);
    let i = 0;
    while (i < DAY.length - 2 && DAY[i + 1][0] < h) i++;
    const a = DAY[i], b = DAY[i + 1], t = (h - a[0]) / (b[0] - a[0]);
    return a.slice(1).map((v, k) => (Array.isArray(v) ? mix(v, b[k + 1], t) : v + (b[k + 1] - v) * t));
  }
  const SET = 19.2, RISE = 5;

  /* The sun and the moon sit across from each other on one dial that turns once a day: half a turn from sunrise to
     sunset, half a turn back. Turn 0: the sun comes up on the left; a quarter: it is at the top. */
  const turn = (hour) => { const u = wrap(hour - RISE), day = SET - RISE; return Math.PI * (u < day ? u / day : 1 + (u - day) / (24 - day)); };
  const hourAt = (t) => { const u = (((t / Math.PI) % 2) + 2) % 2, day = SET - RISE; return wrap(RISE + (u < 1 ? u * day : day + (u - 1) * (24 - day))); };
  /** A place on the dial. `box` is the part of the sky it uses; the lower half dips behind the land. */
  const onDial = (t, box) => { const up = Math.sin(t); return { x: box.x + (box.w / 2) * (1 - Math.cos(t)), y: box.base + 26 - up * (up > 0 ? box.h + 26 : box.h * 1.5 + 60), up }; };

  // valleys and peaks of the ridge, left to right: x and height as parts of the scene
  const RIDGE = [[-0.08, 0.2], [0.06, 0.5], [0.17, 0.27], [0.27, 0.42], [0.39, 0.22], [0.53, 0.58], [0.63, 0.38], [0.79, 1], [0.93, 0.4], [1.03, 0.68], [1.14, 0.3]];

  function peak(g, L, P, R, base, sunX, c) {
    const lit = clamp(0.5 + (sunX - P[0]) / 900, 0.06, 0.94); // 1: the sun is on the right
    const dark = rgb("#0b322f"), high = rgb("#2f8375"), snowLit = rgb("#fbf6ea"), snowDim = rgb("#a9c4c0");
    const paint = (col) => css(mix(col, c.cast, c.amount));
    const foot = [P[0] + (R[0] - L[0]) * 0.06, base];
    const kink = [P[0] - (R[0] - L[0]) * 0.035, P[1] + (base - P[1]) * 0.34];
    const poly = (pts, fill) => { g.fillStyle = fill; g.beginPath(); pts.forEach((p, i) => (i ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1]))); g.closePath(); g.fill(); };
    poly([[L[0], base], L, P, kink, foot], paint(mix(high, dark, lit)));
    poly([P, R, [R[0], base], foot, kink], paint(mix(dark, high, lit)));
    // a smaller face, as on the logo
    const mid = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    poly([mid(P, R, 0.3), mid(P, R, 0.75), [mid(P, R, 0.52)[0], base], mid(kink, foot, 0.45)], paint(mix(dark, high, lit * 0.62)));
    // snow, with a torn lower edge
    const tall = base - P[1], cap = clamp(tall / 420, 0.3, 0.52);
    const side = (to, col) => {
      const end = mid(P, to, cap), pts = [P, end];
      for (let i = 1; i <= 4; i++) { const t = 1 - i / 5; const on = mid(P, to, cap * t); const in_ = mid(P, kink, 0.55 * cap * 2); const q = mid(on, in_, 0.3 + 0.35 * (i / 4)); pts.push([q[0], q[1] + (i % 2 ? 1 : -0.15) * tall * 0.07]); }
      pts.push(mid(P, kink, 0.62));
      poly(pts, paint(col));
    };
    side(L, mix(snowLit, snowDim, lit)); side(R, mix(snowDim, snowLit, lit));
  }

  function land(g, w, h, hour, o) {
    const [top, middle, low, cast, amount, night] = at(hour), c = { cast, amount };
    const base = o.base, size = o.size;
    const sky = g.createLinearGradient(0, 0, 0, base);
    sky.addColorStop(0, css(top)); sky.addColorStop(o.calm, css(mix(top, middle, 0.16))); sky.addColorStop(o.calm + (1 - o.calm) * 0.5, css(middle)); sky.addColorStop(1, css(low));
    g.fillStyle = sky; g.fillRect(0, 0, w, h);
    if (night > 0.02) {
      g.fillStyle = "#fdf6e4";
      const n = Math.round((w * base) / 9000);
      for (let i = 0; i < n; i++) { g.globalAlpha = night * (0.25 + hash(i, 5) * 0.7); const r = 0.5 + hash(i, 9) * 1.1; g.beginPath(); g.arc(hash(i, 1) * w, hash(i, 2) * base * 0.86, r, 0, 7); g.fill(); }
      g.globalAlpha = 1;
    }
    const t = turn(hour), sun = onDial(t, o.sky), moon = onDial(t + Math.PI, o.sky), r = o.sun;
    const seen = (s) => clamp((s.up + 0.3) / 0.2); // gone by the time it is well below the land
    const shine = (s, far, inner, outer) => {
      const a = clamp((s.up + 0.4) / 0.55); if (!a) return;
      const glow = g.createRadialGradient(s.x, s.y, r * 0.4, s.x, s.y, r * far); glow.addColorStop(0, inner); glow.addColorStop(1, outer);
      g.globalAlpha = a; g.fillStyle = glow; g.fillRect(0, 0, w, h); g.globalAlpha = 1;
    };
    shine(moon, 5, "rgba(214,232,232,.34)", "rgba(214,232,232,0)"); shine(sun, 9, "rgba(255,206,128,.62)", "rgba(255,176,90,0)");
    { const s = moon; g.globalAlpha = seen(s); g.fillStyle = "#eef0e4"; g.beginPath(); g.arc(s.x, s.y, r * 0.82, 0, 7); g.fill(); g.fillStyle = "rgba(160,182,182,.45)"; [[-0.28, -0.2, 0.2], [0.24, 0.12, 0.27], [-0.1, 0.4, 0.13]].forEach(([x, y, k]) => { g.beginPath(); g.arc(s.x + x * r, s.y + y * r, k * r, 0, 7); g.fill(); }); }
    { const s = sun; g.globalAlpha = seen(s); g.fillStyle = "#f9b04e"; g.beginPath(); g.arc(s.x, s.y, r, 0, 7); g.fill(); g.fillStyle = "#ffd98c"; g.beginPath(); g.arc(s.x - r * 0.1, s.y - r * 0.1, r * 0.76, 0, 7); g.fill(); }
    g.globalAlpha = 1;
    // far ridges melt into the low sky
    [[0.62, 0.55, 3, 11], [0.42, 0.42, 7, 9]].forEach(([fade, tall, seed, n]) => {
      g.fillStyle = css(mix(mix(rgb("#1c5a55"), cast, amount), low, fade)); g.beginPath(); g.moveTo(-20, base);
      for (let i = 0; i <= n * 2; i++) g.lineTo((i / (n * 2)) * (w + 80) - 40, base - size * tall * (i % 2 ? 0.62 + hash(i, seed) * 0.5 : 0.3 + hash(i, seed) * 0.22));
      g.lineTo(w + 20, base); g.closePath(); g.fill();
    });
    const pts = RIDGE.map(([x, y]) => [x * w, base - y * size]);
    const order = [1, 3, 5, 9, 7], from = moon.x + (sun.x - moon.x) * ease(0.5 + sun.up / 0.7); // the side the light comes from
    order.forEach((i) => peak(g, pts[i - 1], pts[i], pts[i + 1], base + 2, from, c));
    // the logo's dunes: lit sand on one side, ember on the other
    const tint = (hex) => css(mix(rgb(hex), cast, amount * 0.92));
    const dune = (pts2, a, b, x0, x1) => { const f = g.createLinearGradient(x0, 0, x1, 0); f.addColorStop(0, tint(a)); f.addColorStop(1, tint(b)); g.fillStyle = f; g.beginPath(); g.moveTo(pts2[0], pts2[1]); for (let i = 2; i < pts2.length; i += 6) g.bezierCurveTo(...pts2.slice(i, i + 6)); g.lineTo(w + 40, h + 40); g.lineTo(-40, h + 40); g.closePath(); g.fill(); };
    const D = o.dune;
    dune([-40, base - D * 0.1, w * 0.2, base - D * 0.62, w * 0.34, base + D * 0.1, w * 0.55, base - D * 0.05, w * 0.74, base - D * 0.22, w * 0.86, base - D * 0.8, w + 40, base - D * 0.86], "#f4a043", "#e06e1e", 0, w);
    dune([-40, base + D * 0.8, w * 0.3, base + D * 0.9, w * 0.52, base + D * 0.62, w * 0.62, base + D * 0.16, w * 0.72, base - D * 0.3, w * 0.86, base - D * 0.5, w + 40, base - D * 0.46], "#cc5a1c", "#8a300f", w * 0.4, w);
    dune([-40, base + D * 0.22, w * 0.2, base - D * 0.18, w * 0.42, base + D * 0.16, w * 0.62, base + D * 0.52, w * 0.78, base + D * 0.82, w * 0.92, base + D * 0.9, w + 40, base + D * 0.72], "#f3d9a8", "#e2b877", 0, w);
    return { sun, moon };
  }

  /** A letter that flies like a bird: the open flap is its wings. */
  function letter(g, x, y, s, flap, tilt, alpha) {
    g.save(); g.translate(x, y); g.rotate(tilt); g.scale(s, s); g.globalAlpha = alpha;
    const up = Math.sin(flap) * 9;
    g.fillStyle = "#e3cfa4"; g.beginPath(); g.moveTo(0, -1); g.lineTo(-22, -7 - up); g.lineTo(-8, 5); g.closePath(); g.fill();
    g.beginPath(); g.moveTo(0, -1); g.lineTo(22, -7 - up); g.lineTo(8, 5); g.closePath(); g.fill();
    g.fillStyle = "#fdf8ec"; g.fillRect(-9, -5, 18, 12);
    g.strokeStyle = "#d9742a"; g.lineWidth = 1.4; g.lineJoin = "round"; g.beginPath(); g.moveTo(-9, -5); g.lineTo(0, 2.4); g.lineTo(9, -5); g.stroke();
    g.restore();
  }

  function sized(cv) {
    const w = cv.clientWidth, h = cv.clientHeight, d = Math.min(window.devicePixelRatio || 1, 2);
    if (cv.width !== Math.round(w * d) || cv.height !== Math.round(h * d)) { cv.width = Math.round(w * d); cv.height = Math.round(h * d); }
    const g = cv.getContext("2d"); g.setTransform(d, 0, 0, d, 0, 0);
    return { g, w, h, d };
  }

  const TILE = 9;
  /** Diamonds growing from the left until `k` (0..1) of the area is covered; the pattern of the app's own swipes. */
  function tiles(w, h, k, size = TILE) {
    const p = new Path2D(), edge = Math.max(120, w * 0.4), front = k * (w + edge);
    p.rect(0, 0, Math.max(0, front - edge), h);
    for (let i = Math.max(0, Math.floor((front - edge) / size)); i * size < Math.min(w + size, front); i++)
      for (let j = 0; j * size < h + size; j++) {
        const x = (i + 0.5) * size, y = (j + 0.5) * size, r = size * ease(((front - x) / edge) * 1.8 - hash(i, j) * 0.8);
        if (r > 0.4) { p.moveTo(x, y - r); p.lineTo(x + r, y); p.lineTo(x, y + r); p.lineTo(x - r, y); p.closePath(); }
      }
    return p;
  }

  window.Scene = { land, letter, sized, tiles, clamp, ease, hash, turn, hourAt, wrap, RISE };
})();
