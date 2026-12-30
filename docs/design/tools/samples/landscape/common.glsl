// Shared GLSL for the sample landscapes. Prepended to every <key>.frag; each scene defines vec3 render(vec2 p),
// p.x in -aspect..aspect, p.y in -1..1, and returns linear scene light (1.0 is about a sunlit white card).
#define PI 3.14159265
uniform vec2 uRes; uniform int uFrame, uSpp;
uniform sampler2D uTerr; uniform float uTerrSize, uTerrN; // eroded terrain: height, log2 flow, sky visibility, mask
uniform sampler3D uVol;                                   // tileable noise: billows, cells x2, cells x4, fine gradient noise
uniform sampler2DArray uPlants;                           // plant impostors, two layers each (see plants.cjs)
out vec4 outColor;
vec3 render(vec2 p);
vec3 gEye; float gPix; // camera position and size of one pixel at distance 1, set by the scene

// ---- random numbers and noise -------------------------------------------------------------------
uint gSeed;
uint mixu(uint h) { h ^= h >> 15; h *= 0x85ebca6bu; h ^= h >> 13; h *= 0xc2b2ae35u; return h ^ (h >> 16); }
float unit(uint h) { return float(h >> 8) * (1.0 / 16777216.0); }
float rnd() { gSeed = gSeed * 747796405u + 2891336453u; return unit(mixu(gSeed)); }
vec2 rnd2() { return vec2(rnd(), rnd()); }
vec2 gauss2() { vec2 u = rnd2(); float r = sqrt(-2.0 * log(max(u.x, 1e-6))); return r * vec2(cos(2.0 * PI * u.y), sin(2.0 * PI * u.y)); }
uint hcell(ivec2 c) { return mixu(uint(c.x) * 0x27d4eb2du ^ uint(c.y) * 0x165667b1u); }
uint hcell(ivec3 c) { return mixu(uint(c.x) * 0x27d4eb2du ^ uint(c.y) * 0x165667b1u ^ uint(c.z) * 0x9e3779b1u); }
float hash(vec2 c) { return unit(hcell(ivec2(c))); }
vec2 hash2(vec2 c) { uint h = hcell(ivec2(c)); return vec2(unit(h), unit(mixu(h + 77u))); }
vec4 hash4(vec2 c) { uint h = hcell(ivec2(c)); return vec4(unit(h), unit(mixu(h + 77u)), unit(mixu(h + 154u)), unit(mixu(h + 231u))); }
vec3 hash3(vec3 c) { uint h = hcell(ivec3(c)); return vec3(unit(h), unit(mixu(h + 77u)), unit(mixu(h + 154u))); }

float vn(vec2 p) { // value noise 0..1
  vec2 i = floor(p), f = p - i; f = f * f * (3.0 - 2.0 * f); ivec2 c = ivec2(i);
  return mix(mix(unit(hcell(c)), unit(hcell(c + ivec2(1, 0))), f.x), mix(unit(hcell(c + ivec2(0, 1))), unit(hcell(c + ivec2(1, 1))), f.x), f.y);
}
float vn(vec3 p) {
  vec3 i = floor(p), f = p - i; f = f * f * (3.0 - 2.0 * f); ivec3 c = ivec3(i); ivec2 e = ivec2(1, 0);
  return mix(mix(mix(unit(hcell(c)), unit(hcell(c + e.xyy)), f.x), mix(unit(hcell(c + e.yxy)), unit(hcell(c + e.xxy)), f.x), f.y),
             mix(mix(unit(hcell(c + e.yyx)), unit(hcell(c + e.xyx)), f.x), mix(unit(hcell(c + e.yxx)), unit(hcell(c + e.xxx)), f.x), f.y), f.z);
}
float gcorner(ivec2 c, vec2 d) { uint h = hcell(c); vec2 g = vec2(float(h & 1023u), float((h >> 10) & 1023u)) * (2.0 / 1023.0) - 1.0; return dot(g, d); }
float gn(vec2 p) { // gradient noise, about -1..1
  vec2 i = floor(p), f = p - i, u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0); ivec2 c = ivec2(i);
  return 1.4 * mix(mix(gcorner(c, f), gcorner(c + ivec2(1, 0), f - vec2(1, 0)), u.x), mix(gcorner(c + ivec2(0, 1), f - vec2(0, 1)), gcorner(c + ivec2(1, 1), f - vec2(1, 1)), u.x), u.y);
}
const mat2 M2 = mat2(1.62, 1.21, -1.21, 1.62);
const mat3 M3 = mat3(0.0, 1.62, 1.22, -1.62, 0.72, -0.97, -1.22, -0.97, 1.30);
float fbm(vec2 p, int o) { float a = 0.5, s = 0.0; for (int i = 0; i < o; i++) { s += a * gn(p); p = M2 * p + 7.3; a *= 0.5; } return s; }
float fbm(vec2 p, int o, float g) { float a = 0.5, s = 0.0; for (int i = 0; i < o; i++) { s += a * gn(p); p = M2 * p + 7.3; a *= g; } return s; }
float fbm(vec3 p, int o) { float a = 0.5, s = 0.0; for (int i = 0; i < o; i++) { s += a * (vn(p) * 2.0 - 1.0); p = M3 * p + 7.3; a *= 0.5; } return s; }
float ridged(vec2 p, int o) { float a = 0.5, s = 0.0, w = 1.0; for (int i = 0; i < o; i++) { float n = 1.0 - abs(gn(p)); n *= n; s += a * n * w; w = clamp(n * 1.6, 0.0, 1.0); p = M2 * p + 7.3; a *= 0.5; } return s; }
vec4 cells(vec2 p) { // nearest feature point: distance, second distance, cell id
  vec2 i = floor(p), f = p - i, id = i; float a = 9.0, b = 9.0;
  for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) { vec2 g = vec2(x, y); float d = length(g + hash2(i + g) - f); if (d < a) { b = a; a = d; id = i + g; } else if (d < b) b = d; }
  return vec4(a, b, id);
}
vec3 cells(vec3 p) { // distance, second distance, random value of the cell
  vec3 i = floor(p), f = p - i; float a = 9.0, b = 9.0, r = 0.0;
  for (int z = -1; z <= 1; z++) for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) { vec3 g = vec3(x, y, z), h = hash3(i + g); float d = length(g + h - f); if (d < a) { b = a; a = d; r = h.x; } else if (d < b) b = d; }
  return vec3(a, b, r);
}
float sat(float x) { return clamp(x, 0.0, 1.0); }
vec3 sat(vec3 x) { return clamp(x, 0.0, 1.0); }
vec3 srgb(float r, float g, float b) { vec3 c = vec3(r, g, b) / 255.0; return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(0.04045, c)); } // 0..255 display value to linear

mat2 rot(float a) { float c = cos(a), s = sin(a); return mat2(c, s, -s, c); }

// ---- camera -------------------------------------------------------------------------------------
vec3 camRay(vec2 p, vec3 ro, vec3 ta, float tanHalfV, float roll) {
  vec3 w = normalize(ta - ro), u = normalize(cross(vec3(sin(roll), cos(roll), 0.0), w)), v = cross(w, u); // x right, y up, z ahead
  return normalize(w + tanHalfV * (p.x * u + p.y * v));
}

// ---- sky: single scattering with ozone, plus a flat term for multiple scattering ------------------
const float RE = 6371e3, RA = 6451e3;
const vec3 BR = vec3(5.8e-6, 13.6e-6, 33.1e-6), BO = vec3(0.65e-6, 1.88e-6, 0.085e-6);
float sphereExit(vec3 o, vec3 d, float r) { float b = dot(o, d), c = dot(o, o) - r * r; return -b + sqrt(max(b * b - c, 0.0)); }
vec3 skyDensity(float h) { return vec3(exp(-h / 8000.0), exp(-h / 1300.0), max(0.0, 1.0 - abs(h - 25000.0) / 15000.0)); }
vec3 sunThrough(vec3 p, vec3 sd, float haze) { // light left after crossing the atmosphere towards the sun
  float t = sphereExit(p, sd, RA) / 8.0; vec3 od = vec3(0);
  for (int j = 0; j < 8; j++) { float h = length(p + sd * t * (float(j) + 0.5)) - RE; if (h < -4000.0) return vec3(0); od += skyDensity(max(h, 0.0)) * t; }
  return exp(-(BR * od.x + haze * 4.4e-6 * od.y + BO * od.z));
}
vec3 skyLight(vec3 rd, vec3 sd, float haze, float ms) {
  vec3 o = vec3(0, RE + 300.0, 0); rd.y = max(rd.y, 0.004); rd = normalize(rd);
  float T = sphereExit(o, rd, RA), mu = dot(rd, sd), pr = 0.0597 * (1.0 + mu * mu), g = 0.78, pm = 0.1194 * (1.0 - g * g) * (1.0 + mu * mu) / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * mu, 1.5));
  vec3 od = vec3(0), s = vec3(0); float t0 = 0.0;
  for (int i = 0; i < 20; i++) {
    float t1 = T * pow(float(i + 1) / 20.0, 2.2), dt = t1 - t0; vec3 p = o + rd * (t0 + 0.5 * dt); t0 = t1;
    vec3 d = skyDensity(length(p) - RE) * dt; od += d;
    vec3 tr = exp(-(BR * od.x + haze * 4.4e-6 * od.y + BO * od.z)), l = sunThrough(p, sd, haze);
    s += tr * (l * (BR * d.x * pr + haze * 4.0e-6 * d.y * pm) + (l + 0.02) * (BR * d.x + haze * 4.0e-6 * d.y) * ms * 0.08);
  }
  return s * 20.0;
}

// ---- eroded terrain -----------------------------------------------------------------------------
vec4 terr(vec2 p) { return textureLod(uTerr, p / uTerrSize + 0.5, 0.0); }
vec3 terrNormal(vec2 p, float e) { return normalize(vec3(terr(p - vec2(e, 0)).x - terr(p + vec2(e, 0)).x, 2.0 * e, terr(p - vec2(0, e)).x - terr(p + vec2(0, e)).x)); }
float terrShadow(vec3 p, vec3 sd, float soft, float tmax) { // penumbra estimate from the closest approach
  float r = 1.0, t = uTerrSize / uTerrN * (1.5 + rnd());
  for (int i = 0; i < 48; i++) { vec3 q = p + sd * t; float d = q.y - terr(q.xz).x; r = min(r, 0.5 + 0.5 * d / (soft * t)); if (r < 0.0 || t > tmax) break; t += max(d * 0.6, 6.0 + t * 0.02); }
  r = sat(r); return r * r * (3.0 - 2.0 * r);
}

float terrExit(vec3 ro, vec3 rd) { vec2 a = (0.495 * uTerrSize * sign(rd.xz) - ro.xz) / rd.xz; return min(a.x, a.y); }
// Skyline of ranges beyond the simulated area. x: distance of the range in the given direction or -1, y: height above its foot 0..1
vec2 skyline(vec3 rd, float near, float far, int n, float tall, float seed) {
  float az = atan(rd.x, rd.z), el = rd.y / length(rd.xz);
  for (int i = 0; i < n; i++) { float d = mix(near, far, float(i) / max(float(n - 1), 1.0)), x = az * d / 5200.0 + seed + 13.7 * float(i), h = tall * (0.25 + 0.95 * ridged(vec2(x, seed), 7) * (0.6 + 0.8 * vn(vec2(x * 0.35, 5.0)))) - d * d / 1.3e7, e = (h - gEye.y) / d; if (el < e) return vec2(d, sat((el * d + gEye.y) / h)); }
  return vec2(-1);
}

// ---- volume noise and clouds ----------------------------------------------------------------------
vec4 vol(vec3 p) { return textureLod(uVol, p, 0.0); }
float hg(float mu, float g) { float k = 1.0 + g * g - 2.0 * g * mu; return 0.0796 * (1.0 - g * g) / (k * sqrt(k)); }

#ifdef CLOUDS // the scene defines the optical density (per metre) of its cloud layer
float cloudMap(vec3 p, int detail);
// Marches a slab of cloud. rgb: scattered light (premultiplied), a: transmittance, dist: mean distance of the visible cloud.
vec4 cloudMarch(vec3 ro, vec3 rd, float y0, float y1, float tmax, int n, vec3 sd, vec3 sun, vec3 skyTop, vec3 skyLow, float reach, out float dist) {
  dist = tmax; float a = (y0 - ro.y) / rd.y, b = (y1 - ro.y) / rd.y, t0 = max(min(a, b), 0.0), t1 = min(max(a, b), tmax); if (t1 <= t0) return vec4(0, 0, 0, 1);
  float mu = dot(rd, sd), dt = (t1 - t0) / float(n), t = t0 + dt * rnd(), T = 1.0, w = 0.0, m = 0.0; vec3 c = vec3(0);
  vec3 ph = vec3(0.75 * hg(mu, 0.7) + 0.25 * hg(mu, -0.2), 0.7 * hg(mu, 0.4) + 0.3 * hg(mu, -0.1), hg(mu, 0.1)) * 12.57;
  for (int i = 0; i < n; i++, t += dt) {
    vec3 p = ro + rd * t; float d = cloudMap(p, 1); if (d <= 0.0) continue;
    float od = 0.0, s = reach * 0.04, q = s * rnd(); for (int k = 0; k < 6; k++) { od += cloudMap(p + sd * q, k < 3 ? 1 : 0) * s; q += s; s *= 1.9; }
    vec3 ms = vec3(exp(-od), 0.55 * exp(-od * 0.3), 0.33 * exp(-od * 0.08)); float h = sat((p.y - y0) / (y1 - y0));
    vec3 l = sun * dot(ms, ph) * 0.6 * (1.0 - 0.6 * exp(-d * reach * 0.25)) + mix(skyLow, skyTop, h);
    float k = exp(-d * dt); c += T * (1.0 - k) * l; w += T * (1.0 - k); m += T * (1.0 - k) * t; T *= k; if (T < 0.01) { T = 0.0; break; }
  }
  if (w > 0.0) dist = m / w; return vec4(c, T);
}
#endif

// ---- water --------------------------------------------------------------------------------------
float fresnel(float c, float f0) { return f0 + (1.0 - f0) * pow(1.0 - sat(c), 5.0); }
vec2 rippleSlope(vec2 p, float t, float cell, int o) { // slope of a sum of noise waves; octaves below the pixel footprint fade out
  vec2 s = vec2(0); float a = 1.0, f = 1.0 / cell;
  for (int i = 0; i < o; i++) { float k = exp(-pow(f * t * 1.3 / uRes.y, 2.0) * 6.0); vec2 q = p * f + float(i) * 17.3; float e = 0.08, n = gn(q); s += a * k * vec2(gn(q + vec2(e, 0)) - n, gn(q + vec2(0, e)) - n) / e; p = mat2(0.8, 0.6, -0.6, 0.8) * p; f *= 1.9; a *= 0.72; }
  return s;
}

// Wind sea as a height field: rounded troughs and pinched crests, short waves ride on long ones. cell: length of the main wave.
float sea(vec2 p, float cell, float high, int o) {
  float h = 0.0, a = 1.0, w = 0.0; vec2 q = p / cell * vec2(0.55, 1.0);
  for (int i = 0; i < o; i++) { float n = gn(q + float(i) * 11.7), c = 1.0 - sqrt(n * n + 0.022) * 1.5; h += a * c * mix(1.0, c, 0.5) * (i > 1 ? 0.6 + 0.5 * h : 1.0); w += a; a *= 0.52; q = rot(0.75 + 0.9 * float(i)) * q * 1.87 * (i == 0 ? vec2(1.25, 0.9) : vec2(1)); }
  return high * (h / w - 0.45);
}
float seaHit(vec3 ro, vec3 rd, float cell, float high, out vec3 n) { // rd points down; n: normal at pixel scale
  float t = max((ro.y - high * 0.6) / -rd.y, 0.0), t1 = (ro.y + high * 0.5) / -rd.y, dt = (t1 - t) / 24.0;
  if (t < 900.0 * high) { for (int i = 0; i < 24; i++) { vec3 p = ro + rd * (t + dt); if (p.y < sea(p.xz, cell, high, 4)) break; t += dt; } float a = t, b = t + dt; for (int i = 0; i < 5; i++) { t = 0.5 * (a + b); vec3 p = ro + rd * t; if (p.y < sea(p.xz, cell, high, 5)) b = t; else a = t; } } else t = ro.y / -rd.y;
  vec2 p = (ro + rd * t).xz; float e = max(0.012 * cell, t * gPix * 1.2), h = sea(p, cell, high, 8); n = normalize(vec3(h - sea(p + vec2(e, 0), cell, high, 8), e, h - sea(p + vec2(0, e), cell, high, 8))); return t;
}

// ---- rocks: blocks cut by random planes, then weathered ----------------------------------------------
float smax(float a, float b, float k) { float h = max(k - abs(a - b), 0.0) / k; return max(a, b) + h * h * k * 0.25; }
float smin(float a, float b, float k) { return -smax(-a, -b, k); }
float block(vec3 p, float seed, float edge) { // roughly unit sized
  float d = -9.0;
  for (int i = 0; i < 11; i++) { vec3 h = hash3(vec3(seed, float(i), 3.0)); float z = 1.0 - 2.0 * (float(i) + 0.5) / 11.0, a = 2.39996 * float(i) + 1.6 * h.x; vec3 n = normalize(vec3(sqrt(1.0 - z * z) * vec2(cos(a), sin(a)), z).xzy + 0.45 * (h - 0.5)); d = smax(d, dot(p, n) - 0.62 - 0.30 * h.y, edge); }
  return d;
}

float weather(vec3 q, vec3 bed, float seed) { // height of weathering in block units: ledges along the bedding, joints and grain
  float n = fbm(q * 2.3 + seed, 4), l = dot(q, bed) * 4.0 + 0.45 * n + 0.25 * sin(dot(q, bed.zxy) * 3.0 + seed), i = floor(l), f = l - i; float a = unit(hcell(ivec2(int(i), int(seed * 7.0)))), b = unit(hcell(ivec2(int(i) + 1, int(seed * 7.0))));
  float joint = smoothstep(0.10, 0.0, min(f, 1.0 - f)) * smoothstep(-0.1, 0.4, vn(q * 1.7 + seed) - 0.2);
  vec3 c = cells(q * 1.5 + seed + 0.25 * n); // a few open joints split the block across the bedding
  return 0.13 * n + 0.08 * mix(a, b, smoothstep(0.80, 1.0, f)) - 0.04 * joint - 0.045 * smoothstep(0.08, 0.0, c.y - c.x) + 0.05 * c.z;
}

float granite(vec3 q, float seed) { // coarse hollows, pitted grain and at most a few open joints
  vec3 w = q + 0.10 * vec3(vn(q * 2.0 + seed), vn(q * 2.0 + seed + 9.0), vn(q * 2.0 + seed + 18.0)); vec3 j = normalize(hash3(vec3(seed, 1.0, 2.0)) - vec3(0.5, 0.1, 0.5)); float c = dot(w, j) * 1.15 + 0.31 * seed, f = abs(fract(c) - 0.5);
  return 0.17 * fbm(q * 1.6 + seed, 5) + 0.05 * (0.5 - abs(vn(q * 5.0 + seed) - 0.5)) - 0.07 * smoothstep(0.045, 0.0, f) * smoothstep(0.35, 0.6, vn(q * 1.1 + seed + 4.0));
}

// ---- plant impostors: cards that carry light transport for six directions ---------------------------
struct Card { vec4 a, b; }; // a: light from left, right, top, front   b: light from behind, bark mask, leaf random, coverage
Card card(vec2 uv, int id, float lod) { Card c; c.a = textureLod(uPlants, vec3(uv, float(id * 2)), lod); c.b = textureLod(uPlants, vec3(uv, float(id * 2 + 1)), lod); return c; }
vec3 cardLight(Card c, vec3 l, vec3 sun, vec3 sky, vec3 bounce) { // l: sun direction in card space (x right, y up, z towards the viewer)
  float s = l.x > 0.0 ? c.a.y : c.a.x; vec3 w = l * l; float k = w.x * s + w.y * c.a.z + w.z * (l.z > 0.0 ? c.a.w : c.b.x);
  return sun * k + sky * (0.55 * c.a.z + 0.25 * c.a.w + 0.1 * (c.a.x + c.a.y)) + bounce * 0.25 * (1.0 - c.a.z);
}

const int SPRUCE = 0, LEAF = 3, BUSH = 6, BARE = 7, GRASS = 8; // first card of each kind
const float WIDE[10] = float[10](0.5, 0.5, 0.5, 0.86, 0.70, 1.0, 1.25, 0.86, 1.0, 1.0); // width / height
struct Plant { float t; Card c; vec3 l; vec2 uv; };
void plant(vec3 ro, vec3 rd, vec3 base, float H, int id, float flip, vec3 sd, inout Plant b) { // keeps the nearest hit
  vec3 n = vec3(gEye.x - base.x, 0, gEye.z - base.z); n = normalize(n); float k = dot(rd, n); if (abs(k) < 1e-4) return;
  float t = dot(base - ro, n) / k; if (t <= 0.0 || (b.t > 0.0 && t > b.t)) return;
  vec3 q = ro + rd * t - base, s = vec3(-n.z, 0, n.x) * flip; vec2 uv = vec2(dot(q, s) / (H * WIDE[id]) + 0.5, q.y / H * 0.985); if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0) return;
  Card c = card(uv, id, log2(max(1024.0 / H * distance(gEye, base) * gPix, 1.0)) - 0.4); if (c.b.w < 0.02 || rnd() > c.b.w * 1.1) return;
  b.t = t; b.c = c; b.l = vec3(dot(sd, s), sd.y, dot(sd, n)); b.uv = uv;
}

// One row of trees standing at distance z: x cell size, y height, z height variation, w share of conifers. foot(x) is given by the caller as base height.
void treeRow(vec3 ro, vec3 rd, float z, float foot, vec4 k, float seed, vec3 sd, inout Plant b) {
  float t = (z - ro.z) / rd.z; if (t <= 0.0) return; float c0 = floor((ro.x + rd.x * t) / k.x), y = ro.y + rd.y * t; if (y > foot + k.y * (1.0 + k.z) + 1.0) return;
  for (int i = -2; i <= 2; i++) { vec2 c = vec2(c0 + float(i), seed); vec4 h = hash4(c); float g = 1.0 + k.z * (0.75 * (h.x - 0.5) * 2.0 + 0.5 * fbm(vec2(c.x * 0.13, seed), 2)); bool con = h.y + 0.7 * fbm(vec2(c.x * 0.09 + 9.0, seed), 2) < k.w; int id = con ? SPRUCE + int(h.z * 2.99) : LEAF + int(h.z * 2.99); plant(ro, rd, vec3((c.x + 0.5 + 0.7 * (h.w - 0.5)) * k.x, foot - 0.12 * k.y, z + 1.5 * h.x), k.y * g * (con ? 1.18 : 0.92), id, h.x < 0.5 ? 1.0 : -1.0, sd, b); }
}

#ifdef GROUND // bare eroded terrain; the scene adds small relief
float relief(vec2 p, vec4 T, float t);
float castLand(vec3 ro, vec3 rd, float t, float tmax, out vec4 T) { // distance to the ground or -1
  float ceil_ = GROUND, pt = t;
  for (int i = 0; i < 420; i++) {
    vec3 p = ro + rd * t; if (t > tmax || (p.y > ceil_ && rd.y > 0.0)) return -1.0;
    T = terr(p.xz); float d = p.y - T.x; if (d < 40.0) d -= relief(p.xz, T, t);
    if (d < 0.0) { float a = pt, b = t; for (int k = 0; k < 5; k++) { float m = 0.5 * (a + b); p = ro + rd * m; T = terr(p.xz); if (p.y - T.x - relief(p.xz, T, m) < 0.0) b = m; else a = m; } return b; }
    pt = t; t += max(d * 0.45, 0.0006 * t + 0.02);
  }
  return t;
}
vec3 groundNormal(vec2 p, vec4 T, float t, float e, float k) { // terrain slope plus relief slope at pixel scale
  vec3 N = terrNormal(p, max(e, t * 0.0009)); float d = max(0.02, t * 0.0008), r = relief(p, T, t); return normalize(N + k * vec3(r - relief(p + vec2(d, 0), T, t), 0, r - relief(p + vec2(0, d), T, t)) / d);
}
#endif

#ifdef CARDS // terrain covered with rows of plant cards; rows run along x, the camera looks roughly along z
#ifndef STEPS
#define STEPS 420
#endif
const float ROW = CARDS;                      // distance between plants in metres
vec4 plantAt(vec2 p, vec4 h, vec4 T);         // scene: plant height (0 = none), first card id, tint, unused
float relief(vec2 p, vec4 T);                 // scene: small ground displacement
struct Hit { float t; vec4 T; bool tree; Card c; vec3 l; vec2 uv; float tint; vec3 base; };
Hit trace(vec3 ro, vec3 rd, float t, float tmax, float tall, vec3 sd) {
  Hit o; o.t = -1.0; o.tree = false; float row = -1e9; Plant b; b.t = -1.0; float dir = rd.z >= 0.0 ? 1.0 : -1.0;
  for (int i = 0; i < STEPS; i++) {
    if (t > tmax) break;
    vec3 p = ro + rd * t; vec4 T = terr(p.xz); float d = p.y - T.x;
    if (b.t > 0.0 && t >= b.t) break;
    if (d > tall) { if (rd.y > 0.0 && p.y > 2600.0) break; t += max((d - tall) * 0.6, 0.5 + 0.002 * t); continue; }
    d -= relief(p.xz, T); if (d < 0.0) { o.t = t; o.T = T; o.tree = false; return o; }
    float r = floor(p.z / ROW);
    if (r != row) { row = r; float cx = floor(p.x / ROW);
      for (int k = -1; k <= 1; k++) { vec2 c = vec2(cx + float(k), r); vec4 h = hash4(c); vec2 q = (c + 0.5 + 0.8 * (h.xy - 0.5)) * ROW; vec4 Q = terr(q), a = plantAt(q, h, Q); if (a.x <= 0.0) continue; float old = b.t; vec3 base = vec3(q.x, Q.x - 0.02 * a.x, q.y); plant(ro, rd, base, a.x, int(a.y), h.w < 0.5 ? 1.0 : -1.0, sd, b); if (b.t != old) { o.T = Q; o.tint = a.z; o.base = base; } }
    }
    float next = (((r + (dir > 0.0 ? 1.0 : 0.0)) * ROW - ro.z) / rd.z) - t; t += min(max(d * 0.5, 0.15 + 0.0006 * t), max(next, 0.0) + 0.02 + 1e-5 * t);
  }
  if (b.t > 0.0 && b.t < tmax) { o.t = b.t; o.tree = true; o.c = b.c; o.l = b.l; o.uv = b.uv; }
  return o;
}
#endif

void main() {
  uvec2 px = uvec2(gl_FragCoord.xy);
  uint h = mixu(px.x * 0x27d4eb2du ^ px.y * 0x165667b1u ^ 0x3c6ef372u);
  gSeed = mixu(h ^ uint(uFrame) * 0x9e3779b1u);
  float n = float(uFrame) + 0.5; // low-discrepancy sub-pixel positions, tent filtered
  vec2 j = fract(vec2(unit(h), unit(mixu(h + 1u))) + n * vec2(0.7548777, 0.5698403));
  j = mix(sqrt(2.0 * j) - 1.0, 1.0 - sqrt(2.0 - 2.0 * j), step(0.5, j));
  vec2 p = (2.0 * (gl_FragCoord.xy + j * 0.85) - uRes) / uRes.y;
  vec3 c = render(p); if (!(c.x + c.y + c.z >= 0.0)) c = vec3(0); // also drops NaN
  outColor = vec4(min(c, vec3(6.0)), 1.0);
}
