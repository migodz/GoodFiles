// Grows trees, shrubs and grass, then rasterises them into impostor cards seen from the front.
// Every card has two RGBA8 layers. a: light arriving from left, right, top and front. b: light from behind, bark, leaf random, coverage.
'use strict';
const { rng, hash2 } = require('./terrain.cjs');
const W = 640, H = 1024, SS = 2, G = 56; // card size, supersampling, light grid

class Card {
  constructor(aspect) { this.a = aspect; this.tri = []; } // world space: x in +-aspect/2, y 0..1, z towards the viewer
  tri3(ax, ay, az, bx, by, bz, cx, cy, cz, bark, r) { this.tri.push(ax, ay, az, bx, by, bz, cx, cy, cz, bark, r); }
  leaf(p, d, s, len, wid, r) { // rhombus along d with side vector s
    const m = [p[0] + d[0] * len * 0.45, p[1] + d[1] * len * 0.45, p[2] + d[2] * len * 0.45], e = [p[0] + d[0] * len, p[1] + d[1] * len, p[2] + d[2] * len], w = wid / 2;
    this.tri3(...p, m[0] + s[0] * w, m[1] + s[1] * w, m[2] + s[2] * w, ...e, 0, r); this.tri3(...p, ...e, m[0] - s[0] * w, m[1] - s[1] * w, m[2] - s[2] * w, 0, r);
  }
  limb(p, q, r0, r1) { // branch segment as a camera facing strip of three shaded facets
    const dx = q[0] - p[0], dy = q[1] - p[1], l = Math.hypot(dx, dy) || 1e-6, nx = -dy / l, ny = dx / l, x = 0.35 * r1 / l; q = [q[0] + dx * x, q[1] + dy * x, q[2]]; p = [p[0] - dx * x, p[1] - dy * x, p[2]]; // overlap the joints
    for (const [a, b, za, zb] of [[-1, -0.35, 0, 0.9], [-0.35, 0.35, 0.95, 0.95], [0.35, 1, 0.9, 0]]) {
      const A = [p[0] + nx * r0 * a, p[1] + ny * r0 * a, p[2] + r0 * za], B = [p[0] + nx * r0 * b, p[1] + ny * r0 * b, p[2] + r0 * zb], C = [q[0] + nx * r1 * b, q[1] + ny * r1 * b, q[2] + r1 * zb], D = [q[0] + nx * r1 * a, q[1] + ny * r1 * a, q[2] + r1 * za];
      this.tri3(...A, ...B, ...C, 1, 0.5); this.tri3(...A, ...C, ...D, 1, 0.5);
    }
  }
  raster(opacity) {
    const t = this.tri, n = t.length / 11, w = W * SS, h = H * SS, gx = G, gy = Math.round(G * 1.5), gz = G, A = this.a;
    // leaf area per grid cell, then optical depth towards five directions
    const den = new Float32Array(gx * gy * gz), at = (x, y, z) => { const i = Math.min(gx - 1, Math.max(0, Math.floor((x / A + 0.5) * gx))), j = Math.min(gy - 1, Math.max(0, Math.floor(y * gy))), k = Math.min(gz - 1, Math.max(0, Math.floor((z / A + 0.5) * gz))); return (k * gy + j) * gx + i; };
    const nor = new Float32Array(n * 3);
    for (let i = 0; i < n; i++) {
      const o = i * 11, ux = t[o + 3] - t[o], uy = t[o + 4] - t[o + 1], uz = t[o + 5] - t[o + 2], vx = t[o + 6] - t[o], vy = t[o + 7] - t[o + 1], vz = t[o + 8] - t[o + 2];
      const x = uy * vz - uz * vy, y = uz * vx - ux * vz, z = ux * vy - uy * vx, l = Math.hypot(x, y, z) || 1e-12; nor[i * 3] = x / l; nor[i * 3 + 1] = y / l; nor[i * 3 + 2] = z / l;
      den[at((t[o] + t[o + 3] + t[o + 6]) / 3, (t[o + 1] + t[o + 4] + t[o + 7]) / 3, (t[o + 2] + t[o + 5] + t[o + 8]) / 3)] += l * 0.5 * (t[o + 9] ? 0.5 : 1);
    }
    const cell = [A / gx, 1 / gy, A / gz], blur = den.slice(), S = [1, gx, gx * gy], D = [gx, gy, gz];
    for (let ax = 0; ax < 3; ax++) { const src = blur.slice(); for (let i = 0; i < src.length; i++) { const c = Math.floor(i / S[ax]) % D[ax]; blur[i] = 0.5 * src[i] + 0.25 * (c ? src[i - S[ax]] : 0) + 0.25 * (c < D[ax] - 1 ? src[i + S[ax]] : 0); } }
    const depth = (ax, sign) => { const out = new Float32Array(blur.length), face = cell[(ax + 1) % 3] * cell[(ax + 2) % 3]; for (let q = 0; q < blur.length; q++) { const i = sign > 0 ? blur.length - 1 - q : q, c = Math.floor(i / S[ax]) % D[ax]; const j = i + sign * S[ax], inside = sign > 0 ? c < D[ax] - 1 : c > 0; out[i] = blur[i] / face * 0.5 + (inside ? out[j] + 0.5 * blur[j] / face : 0); } return out; };
    const dirs = [[0, -1], [0, 1], [1, 1], [2, 1], [2, -1]].map(([a, s]) => ({ a, s, d: depth(a, s) }));
    const zb = new Float32Array(w * h).fill(-1e9), id = new Int32Array(w * h).fill(-1);
    for (let i = 0; i < n; i++) {
      const o = i * 11, sx = v => (v / A + 0.5) * w, sy = v => v * h * 0.985; const x0 = sx(t[o]), y0 = sy(t[o + 1]), z0 = t[o + 2], x1 = sx(t[o + 3]), y1 = sy(t[o + 4]), z1 = t[o + 5], x2 = sx(t[o + 6]), y2 = sy(t[o + 7]), z2 = t[o + 8];
      const ar = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0); if (Math.abs(ar) < 1e-3) continue;
      const X0 = Math.max(0, Math.floor(Math.min(x0, x1, x2))), X1 = Math.min(w - 1, Math.ceil(Math.max(x0, x1, x2))), Y0 = Math.max(0, Math.floor(Math.min(y0, y1, y2))), Y1 = Math.min(h - 1, Math.ceil(Math.max(y0, y1, y2)));
      for (let y = Y0; y <= Y1; y++) for (let x = X0; x <= X1; x++) {
        const px = x + 0.5, py = y + 0.5, a = ((x1 - px) * (y2 - py) - (x2 - px) * (y1 - py)) / ar, b = ((x2 - px) * (y0 - py) - (x0 - px) * (y2 - py)) / ar, c = 1 - a - b; if (a < 0 || b < 0 || c < 0) continue;
        const z = a * z0 + b * z1 + c * z2, k = y * w + x; if (z > zb[k]) { zb[k] = z; id[k] = i; }
      }
    }
    const out = new Float32Array(W * H * 8), L = new Float32Array(n * 5);
    for (let i = 0; i < n; i++) {
      const o = i * 11, c = at((t[o] + t[o + 3] + t[o + 6]) / 3, (t[o + 1] + t[o + 4] + t[o + 7]) / 3, (t[o + 2] + t[o + 5] + t[o + 8]) / 3), bark = t[o + 9], nz = nor[i * 3 + 2] < 0 ? -1 : 1;
      dirs.forEach((d, k) => { const c1 = nor[i * 3 + d.a] * nz * d.s; const lam = bark ? Math.max(0, c1) * 0.9 + 0.1 : c1 > 0 ? 0.25 + 0.75 * c1 : 0.25 + 0.4 * -c1; L[i * 5 + k] = lam * Math.exp(-opacity * Math.max(0, d.d[c] - 0.15)); });
    }
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const i = id[y * w + x]; if (i < 0) continue; const q = ((y / SS | 0) * W + (x / SS | 0)) * 8; for (let k = 0; k < 5; k++) out[q + k] += L[i * 5 + k]; out[q + 5] += t[i * 11 + 9]; out[q + 6] += t[i * 11 + 10]; out[q + 7]++; }
    return out; // sums over sub-samples, last channel is the count
  }
}

const norm = v => { const l = Math.hypot(...v) || 1; return v.map(x => x / l); }, cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]], along = (p, d, t) => [p[0] + d[0] * t, p[1] + d[1] * t, p[2] + d[2] * t];

function spruce(seed, slender, gaps) {
  const r = rng(seed), c = new Card(0.5), top = 0.998, lean = (r() - 0.5) * 0.02, X = y => lean * y * y;
  for (let i = 0; i < 24; i++) c.limb([X(i / 24), i / 24 * top, 0], [X((i + 1) / 24), (i + 1) / 24 * top, 0], 0.011 * (1 - i / 24) + 0.0012, 0.011 * (1 - (i + 1) / 24) + 0.0012);
  for (let y = 0.05; y < 0.975; y += (0.011 + 0.012 * (1 - y)) * (0.8 + 0.5 * r()) * (y > 0.9 ? 1.5 : 1)) {
    const k = 4 + Math.floor(r() * 3), a0 = r() * 6.28;
    for (let b = 0; b < k; b++) {
      if (r() < gaps) continue;
      const az = a0 + b / k * 6.28 + (r() - 0.5) * 0.7, len = slender * (0.004 + 0.25 * Math.pow(1 - y, 0.92)) * (0.65 + 0.5 * r()) * Math.min(1, 0.55 + y * 3), rise = 0.55 * y - 0.30 + (r() - 0.5) * 0.2;
      let p = [X(y), y, 0]; const steps = Math.max(4, Math.round(len / 0.006)), ds = len / steps, out = [Math.cos(az), 0, Math.sin(az)];
      for (let s = 0; s < steps; s++) {
        const f = s / steps, up = rise - 0.35 * Math.sin(f * 3.0) * (1 - y) + 0.45 * f * f, d = norm([out[0], up, out[2]]), q = along(p, d, ds); c.limb(p, q, 0.0018 * (1 - f) + 0.0004, 0.0018 * (1 - f) + 0.0004);
        const side = norm(cross(d, [0, 1, 0]));
        for (const sg of [-1, 1]) { // twigs droop to both sides, longest in the middle of the branch
          const tl = (0.010 + 0.045 * Math.sin(Math.min(1, f * 1.25 + 0.15) * 2.7) * Math.min(1, len / 0.14)) * (0.6 + 0.7 * r()) * Math.min(1, 0.25 + len / 0.05), td = norm([d[0] * 0.75 + side[0] * sg, d[1] * 0.6 - 0.32 - 0.3 * r(), d[2] * 0.75 + side[2] * sg]), m = Math.max(2, Math.round(tl / 0.0042)), rn = r();
          for (let i = 0; i < m; i++) { const b0 = along(p, td, tl * i / m); for (let e = 0; e < 2; e++) { const nd = norm([td[0] + (r() - 0.5) * 1.3, td[1] + (r() - 0.5) * 1.1, td[2] + (r() - 0.5) * 1.3]); c.leaf(b0, nd, norm(cross(nd, [r() - 0.5, r() - 0.5, r() + 0.3])), 0.0105, 0.0030, rn * 0.7 + 0.3 * r()); } }
        }
        p = q;
      }
      for (let i = 0; i < 10; i++) { const nd = norm([out[0] + (r() - 0.5), 0.35 + (r() - 0.5), out[2] + (r() - 0.5)]); c.leaf(p, nd, norm(cross(nd, [0.3, 0.2, 1])), 0.012, 0.003, r()); }
    }
  }
  return c.raster(0.9);
}

// Broadleaf: crown made of blobs; tips connect greedily to the cheapest existing branch node.
function broadleaf(seed, o) {
  const r = rng(seed), c = new Card(o.aspect), R = o.aspect * 0.47, tips = [], blobs = [];
  const base = o.trunk, mid = (base + 1) / 2, hy = (1 - base) / 2;
  for (let i = 0; i < o.blobs; i++) { const a = r() * 6.28, u = Math.pow(r(), 0.4), v = r() * 2 - 1, k = Math.pow(1 - Math.pow(Math.abs(v + 0.15) / 1.15, 2.4), 0.5), s = 0.13 + 0.13 * r(); blobs.push([Math.cos(a) * u * k * (R - s * R * 0.9), mid + v * hy * (1 - s * 0.9) * 0.95, Math.sin(a) * u * k * (R - s * R * 0.9), s * R * 1.25]); }
  while (tips.length < o.tips) { const b = blobs[Math.floor(r() * blobs.length)], d = norm([r() - 0.5, r() - 0.42, r() - 0.5]), q = b[3] * Math.cbrt(0.25 + 0.75 * r()), p = along(b, d, q); if (p[1] > base * 0.8 && p[1] < 0.985 && Math.abs(p[0]) < o.aspect * 0.455) tips.push(p); }
  const node = [], fork = o.trunk * 0.95 + 0.03, stems = o.stems || 1;
  for (let s = 0; s < stems; s++) { let px = stems > 1 ? (r() - 0.5) * 0.08 : 0, pz = 0; for (let i = 0; i <= 10; i++) { node.push({ p: [px, i / 10 * (fork + 0.25 * (1 - fork)), pz], up: i ? node.length - 1 : -1, len: i / 10 * 0.2, a: 0 }); px += (r() - 0.5) * 0.018 + (stems > 1 ? px * 0.2 : 0); pz += (r() - 0.5) * 0.018; } }
  tips.sort((a, b) => Math.hypot(a[0], a[1] - fork, a[2]) - Math.hypot(b[0], b[1] - fork, b[2]));
  for (const t of tips) {
    let best = 1e9, k = 0; for (let i = 0; i < node.length; i++) { const n = node[i], dx = t[0] - n.p[0], dy = t[1] - n.p[1], dz = t[2] - n.p[2], d = Math.sqrt(dx * dx + dy * dy + dz * dz) * (dy < 0 ? 1.5 : 1) + 0.28 * n.len; if (d < best && n.p[1] > base * 0.6) { best = d; k = i; } }
    const a = node[k], d = Math.hypot(t[0] - a.p[0], t[1] - a.p[1], t[2] - a.p[2]), m = Math.max(1, Math.round(d / 0.028)); let up = k;
    for (let i = 1; i <= m; i++) { const f = i / m, sag = Math.sin(f * 3.14) * d * 0.10; node.push({ p: [a.p[0] + (t[0] - a.p[0]) * f + (r() - 0.5) * 0.010, a.p[1] + (t[1] - a.p[1]) * f - sag * (t[1] > a.p[1] ? 0.6 : -0.6) + (r() - 0.5) * 0.008, a.p[2] + (t[2] - a.p[2]) * f + (r() - 0.5) * 0.010], up, len: a.len + d * f, a: 0 }); up = node.length - 1; }
    node[up].a = 1; node[up].tip = 1;
  }
  for (let i = node.length - 1; i > 0; i--) if (node[i].up >= 0) { node[i].a = Math.max(node[i].a, 1); node[node[i].up].a += node[i].a; }
  const rad = a => o.twig * Math.pow(a, 0.40);
  for (const n of node) if (n.up >= 0) { const q = node[n.up]; c.limb(q.p, n.p, Math.min(rad(q.a), rad(n.a) * 1.25), rad(n.a)); }
  for (const n of node) if (n.tip || (o.fine && n.a < 4)) {
    const shade = r();
    if (o.fine) for (let i = 0; i < o.fine; i++) { let p = n.p, d = norm([r() - 0.5 + n.p[0] * 2, r() * 0.9 - 0.2, r() - 0.5 + n.p[2] * 2]); for (let s = 0; s < 3; s++) { const q = along(p, d, 0.012); c.limb(p, q, o.twig * 0.55, o.twig * 0.4); p = q; d = norm([d[0] + (r() - 0.5) * 0.7, d[1] + (r() - 0.4) * 0.6, d[2] + (r() - 0.5) * 0.7]); } }
    for (let i = 0; i < o.leaves; i++) { const g = () => (r() + r() + r() - 1.5) * o.spread, p = [n.p[0] + g(), n.p[1] + g() * 0.8, n.p[2] + g()], d = norm([r() - 0.5, -0.25 + r() * 0.5, r() - 0.5]), s = norm(cross(d, norm([r() - 0.5, 1.2, r() - 0.5]))); c.leaf(p, d, s, o.leaf * (0.7 + 0.6 * r()), o.leaf * (0.5 + 0.3 * r()), shade * 0.6 + 0.4 * r()); }
  }
  return c.raster(o.opacity || 0.75);
}

function grass(seed, blades, heads) {
  const r = rng(seed), c = new Card(1.0);
  for (let i = 0; i < blades; i++) {
    let p = [(r() + r() - 1) * 0.34, -0.02, (r() - 0.5) * 0.4]; const a = r() * 6.28, h = (0.35 + 0.6 * r() * r()) * (heads && i % 7 === 0 ? 1.05 : 0.85), bend = 0.15 + 0.9 * r() * r(), w = 0.0035 + 0.0045 * r(), rn = r(), n = 9; let d = norm([Math.cos(a) * 0.12 + p[0] * 0.5, 1, Math.sin(a) * 0.12]);
    const s = norm([Math.cos(a + 1.57) + 0.4, 0, Math.sin(a + 1.57)]);
    for (let k = 0; k < n; k++) { const q = along(p, d, h / n), w0 = w * (1 - Math.pow(k / n, 2.2)), w1 = w * (1 - Math.pow((k + 1) / n, 2.2)); const A = along(p, s, w0), B = along(p, s, -w0), C = along(q, s, -w1), D = along(q, s, w1); c.tri3(...A, ...B, ...C, 0, rn); c.tri3(...A, ...C, ...D, 0, rn); p = q; const f = (k + 1) / n; d = norm([d[0] + Math.cos(a) * bend * f * 0.35, d[1] - bend * f * 0.22, d[2] + Math.sin(a) * bend * f * 0.35]); }
    if (heads && i % 7 === 0) for (let k = 0; k < 26; k++) { const q = along(p, d, -0.10 * k / 26), e = norm([r() - 0.5 + d[0], d[1] + 0.3, r() - 0.5]); c.leaf(q, e, norm(cross(e, [0, 0, 1])), 0.022, 0.006, 0.95); }
  }
  return c.raster(0.35);
}

// name: [width / height, builder]
const LIST = {
  spruceA: [0.5, () => spruce(101, 0.98, 0.04)], spruceB: [0.5, () => spruce(202, 0.78, 0.14)], spruceC: [0.5, () => spruce(303, 0.62, 0.08)],
  leafA: [0.86, () => broadleaf(11, { aspect: 0.86, trunk: 0.10, blobs: 60, tips: 1700, leaves: 46, leaf: 0.0125, spread: 0.034, twig: 0.00075 })],
  leafB: [0.70, () => broadleaf(22, { aspect: 0.70, trunk: 0.12, blobs: 46, tips: 1400, leaves: 42, leaf: 0.0120, spread: 0.032, twig: 0.00080 })],
  leafC: [1.0, () => broadleaf(33, { aspect: 1.0, trunk: 0.08, blobs: 70, tips: 2000, leaves: 44, leaf: 0.0130, spread: 0.036, twig: 0.00070 })],
  bush: [1.25, () => broadleaf(44, { aspect: 1.25, trunk: 0.02, stems: 6, blobs: 44, tips: 1300, leaves: 40, leaf: 0.0200, spread: 0.046, twig: 0.00085 })],
  bare: [0.86, () => broadleaf(55, { aspect: 0.86, trunk: 0.14, blobs: 60, tips: 1700, leaves: 1, leaf: 0.0100, spread: 0.02, twig: 0.00085, fine: 3 })],
  grassA: [1.0, () => grass(66, 260, true)], grassB: [1.0, () => grass(77, 340, false)],
};
const names = Object.keys(LIST), levels = 8, layers = names.length * 2;

function build() {
  let total = 0; for (let l = 0; l < levels; l++) total += (W >> l) * (H >> l) * 4 * layers;
  const out = new Uint8Array(total), full = SS * SS;
  names.forEach((name, t) => {
    let src = LIST[name][1](), w = W, h = H, off = 0;
    for (let l = 0; l < levels; l++) {
      // where a texel is empty, borrow light values from a blurred neighbourhood so that filtering has no dark fringe
      const s = w * h * 4, cov = full * (1 << (2 * l)); let fill = src;
      if (l < 6) { fill = src.slice(); for (let pass = 0; pass < 3; pass++) { const g = fill.slice(), r = 1 << pass; for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const i = (y * w + x) * 8; if (g[i + 7] > 0) continue; let n = 0; for (const [a, b] of [[r, 0], [-r, 0], [0, r], [0, -r]]) { const xx = x + a, yy = y + b; if (xx < 0 || yy < 0 || xx >= w || yy >= h) continue; const j = (yy * w + xx) * 8; if (g[j + 7] > 0) { n++; for (let k = 0; k < 8; k++) fill[i + k] += g[j + k] / g[j + 7] * 1e-3; } } } } }
      for (let i = 0; i < w * h; i++) { const j = i * 8, n = fill[j + 7] || 1, A = off + t * 2 * s + i * 4, B = A + s, v = k => Math.min(255, 255 * fill[j + k] / n); out[A] = v(0); out[A + 1] = v(1); out[A + 2] = v(2); out[A + 3] = v(3); out[B] = v(4); out[B + 1] = v(5); out[B + 2] = v(6); out[B + 3] = Math.min(255, 255 * src[j + 7] / cov); }
      off += s * layers; const W2 = w >> 1, H2 = h >> 1, d = new Float32Array(W2 * H2 * 8); for (let y = 0; y < H2 * 2; y++) for (let x = 0; x < W2 * 2; x++) { const a = (y * w + x) * 8, b = ((y >> 1) * W2 + (x >> 1)) * 8; for (let k = 0; k < 8; k++) d[b + k] += src[a + k]; } src = d; w = W2; h = H2;
    }
  });
  return out;
}
module.exports = { build, info: { w: W, h: H, layers, levels }, names, aspect: names.map(n => LIST[n][0]) };
