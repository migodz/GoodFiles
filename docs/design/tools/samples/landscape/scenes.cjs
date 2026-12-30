'use strict';
// One entry per image: output size, samples per pixel, terrain recipe (see terrain.cjs; `uses` lists helper functions so that the cache notices changes) and development settings.
const { fbm2, ridged2, smooth, clamp, mix } = require('./terrain.cjs');
const bump = (x, r, p = 2) => Math.exp(-Math.pow(Math.abs(x) / r, p));

// Long lake between glacial slopes. Units below are kilometres, the camera stands at z = -7 and looks along +z.
const fjordLake = (x, z) => { const c = 0.1 + 0.75 * smooth(-5, 1, z) + 0.10 * fbm2(z * 0.9, 3, 3, 5), w = mix(1.3, 0.55, smooth(-6, 0, z)) * smooth(3.6, 2.0, z) + 0.12 * fbm2(x * 1.6, z * 1.6, 4, 9); return Math.abs(x - c) - w; };
const fjordRise = (x, z) => {
  const near = 0.62 * bump(Math.hypot((x + 4.0) / 1.5, (z + 4.4) / 1.2), 1.35, 2.4), right = 1.0 * bump(Math.hypot((x - 3.5) / 1.15, (z + 3.4) / 1.5), 1.5, 2.6);
  const main = 1.45 * bump(Math.hypot((x + 2.1) / 1.15, (z + 0.2) / 1.5), 1.75, 3.0), back = 1.45 * bump(Math.hypot((x - 2.6) / 1.4, (z - 5.0) / 1.2), 1.8, 2.4), end = 1.1 * bump(Math.hypot((x + 1.4) / 1.6, (z - 6.2) / 1.0), 1.5, 2.4);
  return Math.max(near, right, main, back, end) + 0.18 * (near + right + main + back + end) * (0.5 + fbm2(x * 0.5, z * 0.5, 3, 21));
};

// Alpine lake: shore at z = -1.35 km, a meadow behind it and then a wall of more than a kilometre. Camera at z = -2.3 km.
const lakeShore = x => -1.36 + 0.05 * Math.sin(x * 3.1 + 1) + 0.05 * fbm2(x * 2.2, 0.5, 4, 7), lakeFoot = x => -1.31 + 0.30 * bump(x - 0.10, 0.30, 2) + 0.24 * bump(x - 0.55, 0.22, 2) + 0.10 * fbm2(x * 3, 9.5, 4, 8);
const lakeRise = (x, z) => { const d = z - lakeFoot(x), side = 0.35 * smooth(0.1, 1.5, -x) * smooth(-0.3, 0.5, d); return d <= 0 ? 0 : Math.min(1.6, 1.0 * d * (1 + 0.35 * fbm2(x * 1.7, z * 1.7, 4, 12)) + side) * (1 - 0.55 * smooth(0.55, 1.5, x) * smooth(0.1, 0.9, d)); };

// A horn with three aretes above a moorland lake. Camera at z = -7 km, summit about 8.5 km away.
const peakLake = (x, z) => { const w = 0.95 + 0.25 * fbm2(z * 1.2, 1.5, 3, 5); return Math.max(Math.abs(x + 0.05) - w - 0.25 * smooth(-7, -8, z), z + 5.35 + 0.10 * fbm2(x * 2, 4, 3, 6)); };
const peakRise = (x, z) => {
  const px = x - 0.55, pz = z - 1.5, d = Math.hypot(px, pz), a = Math.atan2(pz, px); let r = 0;
  for (const [t, w, h, l] of [[-2.85, 0.34, 0.90, 2.6], [-0.35, 0.34, 0.80, 2.2], [1.6, 0.4, 0.9, 2.5], [-1.25, 0.30, 0.66, 1.5]]) { let q = Math.abs(a - t); q = Math.min(q, 6.2832 - q); r = Math.max(r, h * Math.exp(-Math.pow(q * d / (w + 0.12 * d), 2)) * Math.exp(-d / l)); }
  const horn = 1.0 * Math.exp(-Math.pow(d / 1.35, 1.25)), range = 0.62 * bump(z - 3.6 - 0.35 * x, 1.5, 2) * (0.6 + 0.8 * ridged2(x * 0.42 + 3, z * 0.3, 3, 14)) * smooth(0.6, 2.6, Math.abs(px));
  return Math.max(horn, r, range) + 0.045 * smooth(-4.6, -2.0, z);
};

// A grassy crest that swings from the lower left to a summit on the right, higher ranges far behind. Camera at z = -4.4 km.
const ridgeRise = (x, z) => {
  const c = -0.62 + 1.05 * smooth(-4.4, -2.3, z) - 0.75 * smooth(-2.2, -0.6, z) + 0.07 * Math.sin(z * 5.1 + 1), d = Math.abs(x - c);
  const top = 0.98 - 0.13 * bump(z + 3.75, 0.45) + 0.34 * bump(z + 2.25, 0.62) + 0.10 * bump(z + 3.05, 0.22) - 0.45 * smooth(-1.9, 0.2, z) + 0.05 * fbm2(z * 3, 2, 3, 6), main = Math.max(0, top - 0.52 * d - 0.05 * smooth(0, 0.15, d));
  const spur = Math.max(0, 0.80 - 0.5 * Math.abs(x + 1.6 - 0.35 * (z + 1.2)) - 0.16 * Math.abs(z + 0.9)), far = (0.70 + 0.55 * fbm2(x * 0.45, z * 0.6, 3, 77)) * smooth(-0.8, 3.4, z) * (0.75 + 0.5 * smooth(3, 5.5, z));
  return Math.max(main, spur, far, 0.12);
};

// Winding lake deep below the viewer, camera at z = -6.4 km on the left slope.
const valleyLake = (x, z) => { const c = -0.55 + 1.15 * Math.sin(z * 0.55 + 3.4) + 0.12 * fbm2(z * 0.8, 6, 3, 5), w = mix(0.95, 0.5, smooth(-5, 1.5, z)) * smooth(4.6, 3.0, z) + 0.14 * fbm2(x * 1.4, z * 1.4, 4, 19); return Math.abs(x - c) - w; };
const valleyRise = (x, z) => {
  const c = -0.55 + 1.15 * Math.sin(z * 0.55 + 3.4), d = Math.max(0, Math.abs(x - c) - 0.8), wall = smooth(0, 2.4, d) * (1.05 + 0.65 * fbm2(x * 0.42, z * 0.42, 3, 52));
  return Math.max(0.1, wall * (1 - 0.45 * smooth(-3.5, -6.5, z))) + 0.5 * smooth(4.2, 6.5, z) * (0.6 + fbm2(x * 0.5, z * 0.5, 2, 71));
};

// Wooded hills in a sea of fog, 5 km square, camera at z = -2.2 km.
const mistHills = (x, z) => 0.21 * bump(Math.hypot((x + 0.35 + 0.5 * (z + 1.3)) / 1.0, (z + 1.32) / 0.55), 0.50, 2) + 0.17 * bump(Math.hypot((x - 0.75) / 1.3, (z + 0.35) / 0.7), 0.52, 2) + 0.20 * bump(Math.hypot((x + 0.75) / 1.5, (z - 0.45) / 0.6), 0.55, 2)
  + 0.26 * bump(Math.hypot((x - 0.5) / 1.8, (z - 1.5) / 0.5), 0.6, 2) + 0.05 * (0.5 + fbm2(x * 1.6, z * 1.6, 3, 9));

// One isolated massif with a broken summit ridge, 9 km square, camera at z = -4.2 km.
const snowRise = (x, z) => {
  const line = 0.35 * Math.sin(x * 1.3 + 0.6) + 0.12 * fbm2(x * 1.4, 7, 3, 15), d = Math.abs(z - 0.6 - line), top = 1.45 * bump(x + 0.38, 0.62, 1.4) + 1.12 * bump(x - 0.65, 0.85, 2) + 0.80 * bump(x + 1.75, 0.95, 2) + 0.55 * bump(x - 2.2, 1.2, 2);
  const spur = Math.max(0.95 * bump(x + 0.55 + 0.45 * (z + 0.6), 0.34) * smooth(-3.2, -0.2, z) * smooth(0.9, 0.2, z), 0.72 * bump(x - 1.0 - 0.35 * (z + 0.6), 0.36) * smooth(-3.0, -0.2, z) * smooth(0.9, 0.2, z), 0.55 * bump(x + 2.0 + 0.2 * z, 0.4) * smooth(-3.0, 0, z) * smooth(0.9, 0.2, z));
  return Math.max(Math.min(top, 1.55) * Math.exp(-d / 0.95), spur, 0.16);
};

// Rolling farmland, 6 km square, camera at z = -2.8 km. Hills rise and get wooded towards the back.
const fieldLand = (x, z) => { const d = z + 2.8; return 1000 * (0.004 + 0.012 * d * fbm2(x * 1.7 + 0.35, z * 1.9, 3, 5) + 0.006 * fbm2(x * 6, z * 6, 2, 6) * smooth(0.05, 0.4, d) - 0.022 * bump(d - 0.42, 0.26) + 0.030 * smooth(0.7, 1.7, d) * (0.6 + fbm2(x * 1.1, z * 1.1, 3, 8)) + 0.16 * smooth(1.6, 4.4, d) * (0.55 + 1.1 * fbm2(x * 0.62 + 2, z * 0.8, 4, 9))); };

module.exports = {
  fjord: {
    w: 1400, h: 875, spp: 12, volume: true, plants: true, look: { exposure: 1.2, contrast: 1.42, grain: 0.010, saturation: 1.05 },
    terrain: {
      uses: [fjordLake, fjordRise], size: 16000, n: [256, 512, 1024, 2048], steps: [70, 25, 8, 3], K: 0.00012, m: 0.45, Ac: 5e4, dt: 1000, diff: 0.03, rough: [0, 14, 7, 3],
      init: (u, v) => { const x = (u - 0.5) * 16, z = (v - 0.5) * 16; return 700 * fjordRise(x, z) + 90 * fbm2(x, z, 5, 3); },
      uplift: (u, v) => 0.022 * fjordRise((u - 0.5) * 16, (v - 0.5) * 16),
      base: (u, v) => { const d = fjordLake((u - 0.5) * 16, (v - 0.5) * 16); return d < 0 ? Math.max(-40, d * 260 - 3) : NaN; },
      slope: (u, v) => 0.75 + 0.6 * fbm2(u * 22, v * 22, 5, 8, 0.7),
      finish: (h, u, v) => { const x = (u - 0.5) * 16, z = (v - 0.5) * 16; if (fjordLake(x, z) < 0) return h; const e = 1050 * fjordRise(x, z) * (1 + 0.25 * fbm2(x * 1.3, z * 1.3, 4, 31)); return mix(0.70 * h, e, 0.34 * smooth(0, 1.2, fjordLake(x, z))); },
    },
  },
  lake: {
    w: 1400, h: 933, spp: 12, plants: true, look: { exposure: 1.6, contrast: 1.45, grain: 0.012 },
    terrain: {
      uses: [lakeShore, lakeFoot, lakeRise], size: 5000, n: [256, 512, 1024, 2048], steps: [60, 25, 10, 5], K: 0.00022, m: 0.45, Ac: 1.2e4, dt: 400, diff: 0.006, rough: [0, 9, 5, 2.5],
      init: (u, v) => { const x = (u - 0.5) * 5, z = (v - 0.5) * 5; return 1000 * lakeRise(x, z) + 25 * fbm2(x * 4, z * 4, 5, 3) * smooth(0, 0.3, z - lakeFoot(x)); },
      uplift: (u, v) => 0.03 * lakeRise((u - 0.5) * 5, (v - 0.5) * 5),
      base: (u, v) => { const x = (u - 0.5) * 5, z = (v - 0.5) * 5, d = z - lakeShore(x); return d < 0 ? Math.max(-20, d * 300 - 0.5) : z < lakeFoot(x) ? (1 + 95 * d + 260 * d * d) * (1 + 0.35 * fbm2(x * 6, z * 6, 4, 61)) : NaN; },
      slope: (u, v) => 1.0 + 1.5 * fbm2(u * 16, v * 16, 5, 8, 0.7),
      finish: (h, u, v) => { const x = (u - 0.5) * 5, z = (v - 0.5) * 5, d = z - lakeFoot(x); return d <= 0 ? h : mix(h, 950 * lakeRise(x, z), 0.35 * smooth(0, 0.25, d)); },
    },
  },
  peak: {
    w: 1400, h: 933, spp: 12, volume: true, plants: true, look: { exposure: 1.1, contrast: 1.35, grain: 0.012 },
    terrain: {
      uses: [peakLake, peakRise, bump], size: 16000, n: [256, 512, 1024, 2048], steps: [70, 25, 12, 8], K: 0.00011, m: 0.45, Ac: [3e4, 1.5e4, 5e3, 1.5e3], dt: 1000, diff: 0.006, rough: [0, 22, 14, 7],
      erod: (u, v) => Math.exp(0.8 * fbm2(u * 11, v * 11, 4, 57, 0.7)),
      init: (u, v) => { const x = (u - 0.5) * 16, z = (v - 0.5) * 16; return 1300 * peakRise(x, z) + 60 * fbm2(x * 1.2, z * 1.2, 5, 3) * smooth(-5.3, -4, z) + 6; },
      uplift: (u, v) => 0.045 * peakRise((u - 0.5) * 16, (v - 0.5) * 16),
      base: (u, v) => { const d = peakLake((u - 0.5) * 16, (v - 0.5) * 16); return d < 0 ? Math.max(-25, d * 120 - 1) : NaN; },
      finish: (h, u, v) => { const x = (u - 0.5) * 16, z = (v - 0.5) * 16; return peakLake(x, z) < 0 ? h : mix(h, 1750 * peakRise(x, z), 0.35 * smooth(0, 1.5, peakLake(x, z))); },
      slope: (u, v) => { const d = Math.hypot((u - 0.5) * 16 - 0.55, (v - 0.5) * 16 - 1.5); return 0.60 + 0.42 * Math.exp(-d / 1.1) + 0.75 * fbm2(u * 24, v * 24, 5, 8, 0.7); },
    },
  },
  dawn: {
    w: 1400, h: 786, spp: 16, plants: true, look: { exposure: 1.35, contrast: 1.35, shadow: [0.88, 0.96, 1.08], high: [1.03, 1.0, 0.96], grain: 0.012, bloom: 0.10, vignette: 0.2, sharpen: 0.25 },
    terrain: { // a wide field of ranges, camera high at the southern edge
      size: 52000, n: [256, 512, 1024, 2048], steps: [70, 25, 8, 3], K: 0.00006, m: 0.45, Ac: 3e5, dt: 2000, diff: 0.05, rough: [0, 40, 20, 9],
      init: (u, v) => 500 + 500 * fbm2(u * 7, v * 9, 5, 3), uplift: (u, v) => 0.017 * Math.max(0.12, 0.6 + 1.1 * fbm2(u * 4.5, v * 7.5, 3, 44)),
      slope: (u, v) => 0.62 + 0.5 * fbm2(u * 40, v * 40, 5, 8, 0.7),
    },
  },
  ridge: {
    w: 900, h: 600, spp: 16, volume: true, plants: true, look: { exposure: 1.3, contrast: 1.45, grain: 0.012 },
    terrain: {
      uses: [ridgeRise, bump], size: 12000, n: [256, 512, 1024, 2048], steps: [60, 22, 9, 5], K: 0.00013, m: 0.45, Ac: [2e4, 1e4, 5e3, 2e3], dt: 800, diff: 0.004, rough: [0, 16, 9, 4],
      init: (u, v) => { const x = (u - 0.5) * 12, z = (v - 0.5) * 12; return 1250 * ridgeRise(x, z) + 50 * fbm2(x * 1.6, z * 1.6, 5, 3); },
      uplift: (u, v) => 0.034 * ridgeRise((u - 0.5) * 12, (v - 0.5) * 12),
      erod: (u, v) => Math.exp(1.2 * fbm2(u * 11, v * 11, 4, 57, 0.7)),
      slope: (u, v) => 0.62 + 0.8 * fbm2(u * 26, v * 26, 5, 8, 0.7),
      finish: (h, u, v) => mix(h, 1500 * ridgeRise((u - 0.5) * 12, (v - 0.5) * 12), 0.45),
    },
  },
  valley: {
    w: 900, h: 600, spp: 20, volume: true, look: { exposure: 1.05, contrast: 1.35, grain: 0.012, bloom: 0.12, vignette: 0.25, shadow: [0.92, 0.98, 1.12] },
    terrain: {
      uses: [valleyLake, valleyRise], size: 14000, n: [256, 512, 1024], steps: [70, 25, 9], K: 0.00012, m: 0.45, Ac: 4e4, dt: 1000, diff: 0.02, rough: [0, 14, 7],
      init: (u, v) => { const x = (u - 0.5) * 14, z = (v - 0.5) * 14; return 800 * valleyRise(x, z) + 90 * fbm2(x, z, 5, 3); },
      uplift: (u, v) => 0.024 * valleyRise((u - 0.5) * 14, (v - 0.5) * 14),
      base: (u, v) => { const d = valleyLake((u - 0.5) * 14, (v - 0.5) * 14); return d < 0 ? Math.max(-40, d * 260 - 3) : NaN; },
      slope: (u, v) => 0.8 + 0.7 * fbm2(u * 22, v * 22, 5, 8, 0.7),
      finish: (h, u, v) => { const x = (u - 0.5) * 14, z = (v - 0.5) * 14; if (valleyLake(x, z) < 0) return h; return mix(0.75 * h, 1100 * valleyRise(x, z), 0.35 * smooth(0, 1, valleyLake(x, z))); },
    },
  },
  mist: {
    w: 900, h: 600, spp: 20, volume: true, plants: true, look: { exposure: 1.25, contrast: 1.4, grain: 0.012, bloom: 0.10, vignette: 0.1 },
    terrain: {
      uses: [mistHills, bump], size: 5000, n: [256, 512], steps: [40, 12], K: 0.00016, m: 0.45, Ac: 8e3, dt: 400, diff: 0.02, rough: [0, 3],
      init: (u, v) => 1000 * mistHills((u - 0.5) * 5, (v - 0.5) * 5), uplift: (u, v) => 0.004 * mistHills((u - 0.5) * 5, (v - 0.5) * 5) / 0.2,
      slope: () => 0.6, finish: (h, u, v) => mix(h, 1000 * mistHills((u - 0.5) * 5, (v - 0.5) * 5), 0.55),
    },
  },
  flats: {
    w: 900, h: 563, spp: 24, volume: true, look: { exposure: 1.25, contrast: 1.35, grain: 0.012, vignette: 0.2 },
  },
  snow: {
    w: 900, h: 600, spp: 16, volume: true, look: { exposure: 1.25, contrast: 1.5, grain: 0.012, saturation: 0.95, vignette: 0.2 },
    terrain: {
      uses: [snowRise, bump], size: 9000, n: [256, 512, 1024, 2048], steps: [60, 24, 12, 8], K: 0.00013, m: 0.45, Ac: [1e4, 6e3, 2.5e3, 9e2], dt: 800, diff: 0.003, rough: [0, 14, 9, 5],
      erod: (u, v) => Math.exp(0.8 * fbm2(u * 9, v * 9, 4, 57, 0.7)),
      init: (u, v) => { const x = (u - 0.5) * 9, z = (v - 0.5) * 9; return 1100 * snowRise(x, z) + 60 * fbm2(x * 2, z * 2, 5, 3); },
      uplift: (u, v) => 0.036 * snowRise((u - 0.5) * 9, (v - 0.5) * 9),
      slope: (u, v) => { const x = (u - 0.5) * 9, z = (v - 0.5) * 9; return 0.58 + 0.22 * snowRise(x, z) + 0.8 * fbm2(u * 24, v * 24, 5, 8, 0.7); },
      finish: (h, u, v) => mix(h, 1500 * snowRise((u - 0.5) * 9, (v - 0.5) * 9), 0.40),
    },
  },
  island: {
    w: 900, h: 563, spp: 20, look: { exposure: 1.2, contrast: 1.3, grain: 0.010, vignette: 0.08 },
  },
  sea: {
    w: 900, h: 600, spp: 24, volume: true, look: { exposure: 1.4, contrast: 1.4, grain: 0.012, bloom: 0.10, vignette: 0.4, saturation: 0.95 },
  },
  sunset: {
    w: 900, h: 505, spp: 32, plants: true, look: { exposure: 1.05, contrast: 1.4, saturation: 1.08, grain: 0.012, bloom: 0.06, vignette: 0.25 },
  },
  harbor: {
    w: 900, h: 505, spp: 32, plants: true, look: { exposure: 1.25, contrast: 1.35, saturation: 1.08, grain: 0.012, bloom: 0.06, vignette: 0.12 },
  },
  field: {
    w: 900, h: 563, spp: 14, volume: true, plants: true, look: { exposure: 1.1, contrast: 1.4, grain: 0.010, saturation: 0.98 },
    terrain: { uses: [fieldLand], size: 6000, n: [1024], steps: [0], init: (u, v) => fieldLand((u - 0.5) * 6, (v - 0.5) * 6) },
  },
  cave: {
    w: 900, h: 643, spp: 14, look: { exposure: 1.1, contrast: 1.3, grain: 0.012, bloom: 0.14, vignette: 0.25 },
  },
};
