// Terrain synthesis: stream-power river erosion with slope failure on a multigrid.
// Everything is deterministic. The result is a Float32Array of RGBA texels:
//   R height in metres, G log2 of the drained area in cells, B sky visibility 0..1, A free channel (scene mask)
'use strict';

// ---- noise -------------------------------------------------------------------------------------
function hash2(x, y, s) {
  let h = Math.imul(x | 0, 0x27d4eb2d) ^ Math.imul(y | 0, 0x165667b1) ^ Math.imul(s | 0, 0x9e3779b1);
  h = Math.imul(h ^ (h >>> 15), 0x85ebca6b); h = Math.imul(h ^ (h >>> 13), 0xc2b2ae35);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}
const fade = t => t * t * t * (t * (t * 6 - 15) + 10);
function grad2(x, y, s) { // gradient noise, about -1..1
  const ix = Math.floor(x), iy = Math.floor(y), fx = x - ix, fy = y - iy, u = fade(fx), v = fade(fy);
  const g = (cx, cy, dx, dy) => { const a = hash2(cx, cy, s) * 6.2831853; return Math.cos(a) * dx + Math.sin(a) * dy; };
  const a = g(ix, iy, fx, fy), b = g(ix + 1, iy, fx - 1, fy), c = g(ix, iy + 1, fx, fy - 1), d = g(ix + 1, iy + 1, fx - 1, fy - 1);
  return 1.5 * (a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v);
}
function fbm2(x, y, oct, s, gain = 0.5) {
  let a = 1, r = 0, n = 0;
  for (let i = 0; i < oct; i++) { r += a * grad2(x, y, s + i * 17); n += a; a *= gain; const t = x * 1.62 - y * 1.21 + 3.7; y = x * 1.21 + y * 1.62 + 9.2; x = t; }
  return r / n;
}
function ridged2(x, y, oct, s, gain = 0.5) {
  let a = 1, r = 0, n = 0;
  for (let i = 0; i < oct; i++) { const q = 1 - Math.abs(grad2(x, y, s + i * 17)) * 1.4; r += a * q * q; n += a; a *= gain; const t = x * 1.62 - y * 1.21 + 3.7; y = x * 1.21 + y * 1.62 + 9.2; x = t; }
  return r / n;
}
function rng(seed) { let a = seed | 0; return () => { a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
const clamp = (x, a = 0, b = 1) => x < a ? a : x > b ? b : x;
const smooth = (a, b, x) => { const t = clamp((x - a) / (b - a)); return t * t * (3 - 2 * t); };
const mix = (a, b, t) => a + (b - a) * t;

// ---- grid helpers --------------------------------------------------------------------------------
function resample(src, n, m) { // cubic B-spline-free Catmull-Rom upsampling, cell centres aligned
  const out = new Float32Array(m * m), k = n / m, tmp = new Float32Array(m * n);
  const w = f => [((-0.5 * f + 1) * f - 0.5) * f, (1.5 * f - 2.5) * f * f + 1, ((-1.5 * f + 2) * f + 0.5) * f, (0.5 * f - 0.5) * f * f];
  const cl = i => i < 0 ? 0 : i >= n ? n - 1 : i;
  for (let x = 0; x < m; x++) {
    const p = (x + 0.5) * k - 0.5, i = Math.floor(p), [a, b, c, d] = w(p - i), i0 = cl(i - 1), i1 = cl(i), i2 = cl(i + 1), i3 = cl(i + 2);
    for (let y = 0; y < n; y++) { const r = y * n; tmp[y * m + x] = a * src[r + i0] + b * src[r + i1] + c * src[r + i2] + d * src[r + i3]; }
  }
  for (let y = 0; y < m; y++) {
    const p = (y + 0.5) * k - 0.5, i = Math.floor(p), [a, b, c, d] = w(p - i), i0 = cl(i - 1) * m, i1 = cl(i) * m, i2 = cl(i + 1) * m, i3 = cl(i + 2) * m, r = y * m;
    for (let x = 0; x < m; x++) out[r + x] = a * tmp[i0 + x] + b * tmp[i1 + x] + c * tmp[i2 + x] + d * tmp[i3 + x];
  }
  return out;
}

// Priority flood: visits every cell from the outlets upwards. Writes the visiting order and a filled surface.
function flood(h, fixed, n, order, fill) {
  const N = n * n, heap = new Int32Array(N + 1), done = new Uint8Array(N); let hs = 0, cnt = 0;
  const push = i => { let c = ++hs; const k = fill[i]; while (c > 1) { const p = c >> 1; if (fill[heap[p]] <= k) break; heap[c] = heap[p]; c = p; } heap[c] = i; };
  const pop = () => { const top = heap[1], last = heap[hs--], k = fill[last]; let c = 1; for (;;) { let d = c * 2; if (d > hs) break; if (d < hs && fill[heap[d + 1]] < fill[heap[d]]) d++; if (fill[heap[d]] >= k) break; heap[c] = heap[d]; c = d; } heap[c] = last; return top; };
  for (let i = 0; i < N; i++) { const x = i % n, y = (i / n) | 0; if (fixed[i] || x === 0 || y === 0 || x === n - 1 || y === n - 1) { fill[i] = h[i]; done[i] = 1; push(i); } }
  while (hs) {
    const i = pop(); order[cnt++] = i; const x = i % n, y = (i / n) | 0, f = fill[i];
    for (let dy = -1; dy <= 1; dy++) { const yy = y + dy; if (yy < 0 || yy >= n) continue; for (let dx = -1; dx <= 1; dx++) { const xx = x + dx; if (xx < 0 || xx >= n) continue; const j = yy * n + xx; if (done[j]) continue; done[j] = 1; fill[j] = h[j] > f + 1e-3 ? h[j] : f + 1e-3; push(j); } }
  }
  return cnt;
}

function erodeLevel(h, n, L, o, steps, seed, level) {
  const lv = x => Array.isArray(x) ? x[level] : x; // a parameter may be given per grid level
  const N = n * n, dx = L / n, order = new Int32Array(N), fill = new Float32Array(N), rec = new Int32Array(N), rl = new Float32Array(N), area = new Float32Array(N);
  const fixed = new Uint8Array(N), up = new Float32Array(N), sc = new Float32Array(N), er = new Float32Array(N);
  for (let i = 0; i < N; i++) { const u = (i % n + 0.5) / n, v = (((i / n) | 0) + 0.5) / n; const b = o.base ? o.base(u, v) : NaN; if (b === b) { fixed[i] = 1; h[i] = b; } up[i] = o.uplift ? o.uplift(u, v) : 0; sc[i] = o.slope ? o.slope(u, v) : 1.0; er[i] = o.erod ? o.erod(u, v) : 1; }
  const off = [-n - 1, -n, -n + 1, -1, 1, n - 1, n, n + 1], D = [Math.SQRT2, 1, Math.SQRT2, 1, 1, Math.SQRT2, 1, Math.SQRT2].map(d => d * dx);
  const cell = dx * dx, K = o.K, m = o.m ?? 0.45, dt = o.dt, Ac = lv(o.Ac ?? 2e4); // Ac: drained area (m2) below which slopes fail instead of being cut by water
  for (let s = 0; s < steps; s++) {
    flood(h, fixed, n, order, fill);
    for (let q = 0; q < N; q++) { // steepest descent on the filled surface, slightly randomised against grid bias
      const i = order[q], x = i % n, y = (i / n) | 0; area[i] = cell; rec[i] = i; rl[i] = dx;
      if (fixed[i] || x === 0 || y === 0 || x === n - 1 || y === n - 1) continue;
      let best = 0; const f = fill[i];
      for (let k = 0; k < 8; k++) { const j = i + off[k]; const g = (f - fill[j]) / D[k] * (0.7 + 0.6 * hash2(i, k, seed + (s >> 2))); if (g > best) { best = g; rec[i] = j; rl[i] = D[k]; } }
    }
    for (let q = N - 1; q >= 0; q--) { const i = order[q]; if (rec[i] !== i) area[rec[i]] += area[i]; }
    for (let q = 0; q < N; q++) { // implicit update from the outlets upwards, then slope failure
      const i = order[q], r = rec[i]; if (r === i) { continue; }
      const A = area[i], f = K * er[i] * dt * Math.pow(A, m) * A / (A + Ac) / rl[i]; let z = (h[i] + dt * up[i] + f * h[r]) / (1 + f);
      if (h[i] < h[r]) z = Math.min(h[r] + 1e-3, h[i] + (o.deposit ?? 0.5) * (h[r] - h[i]) + dt * up[i]); // sediment fills pits
      const a = Math.min(h[i - 1], h[i + 1]), b = Math.min(h[i - n], h[i + n]), t = sc[i] * dx, e = a - b; // isotropic slope limit (eikonal update)
      const lim = Math.abs(e) >= t ? Math.min(a, b) + t : 0.5 * (a + b + Math.sqrt(2 * t * t - e * e)); if (z > lim) z = mix(z, Math.max(lim, h[r]), o.fail ?? 0.6);
      h[i] = z;
    }
    if (o.diff) { // hillslope creep
      const a = Math.min(0.2, o.diff * dt / cell), t = fill; t.set(h);
      for (let y = 1; y < n - 1; y++) for (let x = 1; x < n - 1; x++) { const i = y * n + x; if (!fixed[i]) h[i] = t[i] + a * (t[i - 1] + t[i + 1] + t[i - n] + t[i + n] - 4 * t[i]); }
    }
  }
  return { area, dx };
}

function skyVisibility(h, n, L) { // horizon based, computed on a coarser grid
  const m = Math.min(n, 512), k = n / m, g = new Float32Array(m * m), dx = L / m;
  for (let y = 0; y < m; y++) for (let x = 0; x < m; x++) { let s = 0; for (let j = 0; j < k; j++) for (let i = 0; i < k; i++) s += h[(y * k + j) * n + x * k + i]; g[y * m + x] = s / (k * k); }
  const out = new Float32Array(m * m), R = [1, 2, 3, 5, 8, 12, 18, 27, 40, 60, 90];
  for (let y = 0; y < m; y++) for (let x = 0; x < m; x++) {
    let v = 0; const h0 = g[y * m + x];
    for (let a = 0; a < 12; a++) { const c = Math.cos(a * Math.PI / 6 + 0.2), s = Math.sin(a * Math.PI / 6 + 0.2); let t = 0; for (const r of R) { const xx = Math.round(x + c * r), yy = Math.round(y + s * r); if (xx < 0 || yy < 0 || xx >= m || yy >= m) break; const q = (g[yy * m + xx] - h0) / (r * dx); if (q > t) t = q; } v += 1 - t / Math.sqrt(1 + t * t); }
    out[y * m + x] = v / 12;
  }
  return resample(out, m, n);
}

// o: { n:[..grid sizes], steps:[..], size: metres, init(u,v), uplift(u,v), base(u,v), slope(u,v), K, m, dt, diff, rough:[noise added per level], finish(h,u,v,area), mask(...) }
function build(o) {
  const L = o.size; let n = o.n[0], h = new Float32Array(n * n), info;
  for (let i = 0; i < n * n; i++) h[i] = o.init((i % n + 0.5) / n, (((i / n) | 0) + 0.5) / n);
  o.n.forEach((m, l) => {
    if (l) { h = resample(h, n, m); n = m; }
    const r = o.rough ? o.rough[l] : 0, f = n / 6;
    if (r) for (let i = 0; i < n * n; i++) h[i] += r * fbm2((i % n) / n * f, ((i / n) | 0) / n * f, 3, 901 + l * 7);
    info = erodeLevel(h, n, L, o, o.steps[l], 11 + l * 101, l);
  });
  const cell = info.dx * info.dx, out = new Float32Array(n * n * 4);
  if (o.finish) for (let i = 0; i < n * n; i++) h[i] = o.finish(h[i], (i % n + 0.5) / n, (((i / n) | 0) + 0.5) / n, info.area[i] / cell);
  const sky = skyVisibility(h, n, L);
  // flow map is blurred a little so that it can be used as a soft material mask
  const fl = new Float32Array(n * n); for (let i = 0; i < n * n; i++) fl[i] = Math.log2(Math.max(1, info.area[i] / cell));
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) {
    const i = y * n + x; let s = 0, w = 0;
    for (let b = -1; b <= 1; b++) for (let a = -1; a <= 1; a++) { const xx = x + a, yy = y + b; if (xx < 0 || yy < 0 || xx >= n || yy >= n) continue; const q = a && b ? 1 : a || b ? 2 : 4; s += q * fl[yy * n + xx]; w += q; }
    out[i * 4] = h[i]; out[i * 4 + 1] = s / w; out[i * 4 + 2] = clamp(sky[i]); out[i * 4 + 3] = o.mask ? o.mask(h[i], (x + 0.5) / n, (y + 0.5) / n) : 0;
  }
  return { n, size: L, data: out };
}
module.exports = { build, grad2, fbm2, ridged2, hash2, rng, clamp, smooth, mix };
