// Draws the original Postwell icon (rounded tile, envelope, seal) and writes PNG + ICO files.
// Usage: node tools/make-icon.mjs <outDir>
import { writeFileSync, mkdirSync } from "node:fs";
import { deflateSync } from "node:zlib";
import { join } from "node:path";

const out = process.argv[2] || "icons";
mkdirSync(out, { recursive: true });

const crcTable = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(td));
  return Buffer.concat([len, td, crc]);
}
function png(size, rgba) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; ihdr[9] = 6; ihdr[10] = 0; ihdr[11] = 0; ihdr[12] = 0;
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) {
    raw[y * (size * 4 + 1)] = 0;
    rgba.copy(raw, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

// signed distance helpers in unit space (0..1)
const sdRoundBox = (px, py, cx, cy, hw, hh, r) => {
  const qx = Math.abs(px - cx) - hw + r, qy = Math.abs(py - cy) - hh + r;
  return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - r;
};
const sdSegment = (px, py, ax, ay, bx, by) => {
  const pax = px - ax, pay = py - ay, bax = bx - ax, bay = by - ay;
  const h = Math.max(0, Math.min(1, (pax * bax + pay * bay) / (bax * bax + bay * bay)));
  return Math.hypot(pax - bax * h, pay - bay * h);
};
const mix = (a, b, t) => a + (b - a) * t;

function shade(x, y) {
  // returns [r,g,b,a] 0..1 by layering
  let col = [0, 0, 0, 0];
  const over = (c, a) => {
    const oa = a + col[3] * (1 - a);
    if (oa <= 0) return;
    for (let i = 0; i < 3; i++) col[i] = (c[i] * a + col[i] * col[3] * (1 - a)) / oa;
    col[3] = oa;
  };
  // tile
  if (sdRoundBox(x, y, 0.5, 0.5, 0.46, 0.46, 0.2) < 0) {
    const t = (x + y) / 2;
    over([mix(0.05, 0.16, t), mix(0.62, 0.23, t), mix(0.6, 0.62, t)], 1);
    // soft highlight
    const hl = Math.max(0, 1 - Math.hypot(x - 0.3, y - 0.2) / 0.55) * 0.22;
    over([1, 1, 1], hl);
  }
  // envelope body
  const env = sdRoundBox(x, y, 0.5, 0.56, 0.28, 0.19, 0.035);
  if (env < 0) over([0.98, 0.98, 1], 1);
  // flap lines
  if (env < 0) {
    const d = Math.min(sdSegment(x, y, 0.24, 0.40, 0.5, 0.6), sdSegment(x, y, 0.76, 0.40, 0.5, 0.6));
    if (d < 0.022) over([0.12, 0.33, 0.6], 1);
  }
  // seal (warm gold circle)
  const seal = Math.hypot(x - 0.5, y - 0.6) - 0.085;
  if (seal < 0) over([0.96, 0.69, 0.2], 1);
  if (Math.hypot(x - 0.5, y - 0.6) - 0.04 < 0) over([0.99, 0.84, 0.45], 1);
  return col;
}

function render(size) {
  const buf = Buffer.alloc(size * size * 4);
  const ss = 4;
  for (let py = 0; py < size; py++) {
    for (let px = 0; px < size; px++) {
      let r = 0, g = 0, b = 0, a = 0;
      for (let sy = 0; sy < ss; sy++) for (let sx = 0; sx < ss; sx++) {
        const c = shade((px + (sx + 0.5) / ss) / size, (py + (sy + 0.5) / ss) / size);
        r += c[0] * c[3]; g += c[1] * c[3]; b += c[2] * c[3]; a += c[3];
      }
      const n = ss * ss;
      const i = (py * size + px) * 4;
      buf[i] = a ? Math.round((r / a) * 255) : 0;
      buf[i + 1] = a ? Math.round((g / a) * 255) : 0;
      buf[i + 2] = a ? Math.round((b / a) * 255) : 0;
      buf[i + 3] = Math.round((a / n) * 255);
    }
  }
  return png(size, buf);
}

const sizes = { "32x32.png": 32, "128x128.png": 128, "128x128@2x.png": 256, "icon.png": 512 };
for (const [name, s] of Object.entries(sizes)) writeFileSync(join(out, name), render(s));

// ICO with embedded PNGs
const icoSizes = [16, 24, 32, 48, 64, 128, 256];
const pngs = icoSizes.map(render);
const header = Buffer.alloc(6 + 16 * pngs.length);
header.writeUInt16LE(0, 0); header.writeUInt16LE(1, 2); header.writeUInt16LE(pngs.length, 4);
let offset = header.length;
pngs.forEach((p, i) => {
  const s = icoSizes[i];
  const e = 6 + i * 16;
  header[e] = s >= 256 ? 0 : s; header[e + 1] = s >= 256 ? 0 : s; header[e + 2] = 0; header[e + 3] = 0;
  header.writeUInt16LE(1, e + 4); header.writeUInt16LE(32, e + 6);
  header.writeUInt32LE(p.length, e + 8); header.writeUInt32LE(offset, e + 12);
  offset += p.length;
});
writeFileSync(join(out, "icon.ico"), Buffer.concat([header, ...pngs]));
console.log("icons written to", out);
