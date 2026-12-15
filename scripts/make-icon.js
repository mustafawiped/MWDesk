// Draws the MWDesk logo: a flat graphite tile with a black island pill near the
// top (a small grey dot at its right end) and a light grey desk below it, in
// the black and grey of Settings. A thin lighter rim keeps the tile apart
// from a black taskbar. Writes
// res/mwdesk.ico (every size Windows asks for, each drawn on its own so the
// small ones stay crisp) and the package logos. Needs only node.
//
//   node scripts/make-icon.js
const fs = require("fs");
const path = require("path");
const zlib = require("zlib");

const ROOT = path.dirname(__dirname);
const ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
const SS = 8; // supersampling per axis

const TILE = [0x2c, 0x2c, 0x2e];
const RIM = [0x48, 0x48, 0x4a];
const PILL = [0x00, 0x00, 0x00];
const DOT = [0x8e, 0x8e, 0x93];
const DESK = [0xc7, 0xc7, 0xcc];

function inRect(x, y, [x0, y0, x1, y1], r) {
  if (x < x0 || x >= x1 || y < y0 || y >= y1) return false;
  const cx = x < x0 + r ? x0 + r : x >= x1 - r ? x1 - r : x;
  const cy = y < y0 + r ? y0 + r : y >= y1 - r ? y1 - r : y;
  return (x - cx) ** 2 + (y - cy) ** 2 <= r * r;
}

// The shapes, in pixels. Small sizes sit on whole pixels so they stay crisp.
function layout(size) {
  const snap = (v) => (size <= 48 ? Math.round(v) : v);
  const pad = size >= 32 ? Math.round(size * 0.04) : 0;
  const w = size - 2 * pad;
  const at = (fx, fy, fw, fh, minH = 0) => {
    const x0 = snap(pad + fx * w), y0 = snap(pad + fy * w);
    return [x0, y0, snap(pad + (fx + fw) * w), y0 + Math.max(snap(fh * w), minH)];
  };
  const pill = at(0.24, 0.27, 0.52, 0.16, 3);
  const ph = pill[3] - pill[1];
  const barY = 0.63, barH = 0.06;
  const bar = at(0.14, barY, 0.72, barH, 1);
  const legW = Math.max(snap(0.05 * w), 1), legH = snap(0.14 * w);
  const legTop = bar[3];
  const inset = 0.1 * w * 0.72; // 10% of the bar, in from each end
  const leg = (x0) => [x0, legTop, x0 + legW, legTop + legH];
  return {
    pad, w, size,
    tile: [pad, pad, pad + w, pad + w], tileR: w * 0.24,
    pill, pillR: ph / 2,
    dot: size >= 20 ? [pill[2] - ph / 2, (pill[1] + pill[3]) / 2, ph * 0.2] : null,
    bar, barR: Math.min((bar[3] - bar[1]) / 2, w * 0.02),
    legs: size >= 20 ? [leg(snap(bar[0] + inset)), leg(snap(bar[2] - inset - legW))] : [],
    legR: 0,
  };
}

function draw(size) {
  const L = layout(size);
  const out = Buffer.alloc(size * size * 4);
  const rim = Math.max(1, L.w * 0.02);
  const inner = [L.tile[0] + rim, L.tile[1] + rim, L.tile[2] - rim, L.tile[3] - rim];
  for (let py = 0; py < size; py++) {
    for (let px = 0; px < size; px++) {
      let r = 0, g = 0, b = 0, a = 0;
      for (let sy = 0; sy < SS; sy++) {
        for (let sx = 0; sx < SS; sx++) {
          const x = px + (sx + 0.5) / SS, y = py + (sy + 0.5) / SS;
          if (!inRect(x, y, L.tile, L.tileR)) continue;
          let c = inRect(x, y, inner, L.tileR - rim) ? TILE : RIM;
          if (inRect(x, y, L.pill, L.pillR)) c = PILL;
          if (L.dot && (x - L.dot[0]) ** 2 + (y - L.dot[1]) ** 2 <= L.dot[2] ** 2) c = DOT;
          if (inRect(x, y, L.bar, L.barR) || L.legs.some((l) => inRect(x, y, l, L.legR))) c = DESK;
          r += c[0]; g += c[1]; b += c[2]; a++;
        }
      }
      const o = (py * size + px) * 4;
      if (a) {
        out[o] = Math.round(r / a); out[o + 1] = Math.round(g / a); out[o + 2] = Math.round(b / a);
        out[o + 3] = Math.round((a * 255) / (SS * SS));
      }
    }
  }
  return out; // straight (not premultiplied) RGBA
}

function crc32(buf) {
  let c = ~0;
  for (const byte of buf) {
    c ^= byte;
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return ~c >>> 0;
}

function png(size, rgba) {
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const len = Buffer.alloc(4), crc = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    crc.writeUInt32BE(crc32(body));
    return Buffer.concat([len, body, crc]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(size, 0);
  head.writeUInt32BE(size, 4);
  head[8] = 8; head[9] = 6; // 8 bits, RGBA
  const rows = Buffer.alloc(size * (size * 4 + 1));
  for (let y = 0; y < size; y++) rgba.copy(rows, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", head), chunk("IDAT", zlib.deflateSync(rows, { level: 9 })), chunk("IEND", Buffer.alloc(0)),
  ]);
}

function ico(frames) {
  const head = Buffer.alloc(6 + 16 * frames.length);
  head.writeUInt16LE(1, 2); // icon
  head.writeUInt16LE(frames.length, 4);
  let offset = head.length;
  frames.forEach(({ size, data }, i) => {
    const e = 6 + 16 * i;
    head[e] = size === 256 ? 0 : size;
    head[e + 1] = size === 256 ? 0 : size;
    head.writeUInt16LE(1, e + 4); // planes
    head.writeUInt16LE(32, e + 6); // bits
    head.writeUInt32LE(data.length, e + 8);
    head.writeUInt32LE(offset, e + 12);
    offset += data.length;
  });
  return Buffer.concat([head, ...frames.map((f) => f.data)]);
}

function main() {
  const frames = ICO_SIZES.map((size) => ({ size, data: png(size, draw(size)) }));
  fs.writeFileSync(path.join(ROOT, "res", "mwdesk.ico"), ico(frames));
  const assets = path.join(ROOT, "package", "content", "Assets");
  fs.writeFileSync(path.join(assets, "logo.png"), png(150, draw(150)));
  fs.writeFileSync(path.join(assets, "logo44.png"), png(256, draw(256)));
  console.log("icon written:", ICO_SIZES.join(" "));
}

main();
