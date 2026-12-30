// Summer farmland: pale track, hedges and copses, wooded hills, one big fair-weather cumulus.
#define CLOUDS
#define CARDS 4.2
#define STEPS 1500
const vec3 SD = normalize(vec3(-0.62, 0.68, -0.30)), SUN = vec3(1.0, 0.95, 0.86) * 1.35, SKY = vec3(0.17, 0.25, 0.38), HAZE = vec3(0.38, 0.48, 0.60);
const vec2 EYE = vec2(0, -2800);

float relief(vec2 p, vec4 T) { return 0.0; }
float track(vec2 p) { float d = p.y - EYE.y; return p.x - (2.6 + 0.055 * d + 9.0 * sin(d * 0.030 + 0.2) * smoothstep(8.0, 90.0, d) - 46.0 * smoothstep(120.0, 330.0, d)); } // signed distance across the track
vec4 parcel(vec2 p) { vec2 q = rot(0.35) * p / vec2(300.0, 170.0) + 0.10 * vec2(fbm(p * 0.004, 2), fbm(p * 0.004 + 5.0, 2)); vec4 c = cells(q); return vec4((c.y - c.x) * 90.0, hash2(c.zw), hash(c.zw + 71.0)); } // distance to the border, random values
float copse(vec2 p) { float d = p.y - EYE.y; return fbm(p * vec2(0.0042, 0.0058) + 6.2, 4) + 0.52 * smoothstep(1300.0, 2900.0, d) - 0.30 * smoothstep(420.0, 120.0, d); }
vec4 plantAt(vec2 p, vec4 h, vec4 T) {
  float d = p.y - EYE.y; if (d < 62.0 || abs(track(p)) < 3.4) return vec4(0); float w = copse(p), g = fract(h.x * 5.3 + h.z * 3.1); vec4 c = parcel(p); bool wood = w > 0.24, hedge = c.x < 4.6 && c.w > 0.25 && d > 90.0;
  if (wood && h.z < 0.75) { bool con = h.y > 0.80 - 0.3 * smoothstep(1500.0, 2800.0, d); return vec4((con ? 13.0 : 9.0) + 7.0 * g, con ? float(SPRUCE) + floor(h.w * 2.99) : float(LEAF) + floor(h.w * 2.99), g + (con ? 2.0 : 0.0), 0); }
  if (hedge && h.z < 0.85) return h.w > 0.80 ? vec4(6.0 + 6.0 * g, float(LEAF) + floor(h.y * 2.99), g, 0) : vec4(2.0 + 2.2 * g, BUSH, g, 0);
  if (h.z > 0.9985) return vec4(8.0 + 6.0 * g, float(LEAF) + floor(h.y * 2.99), g, 0); return vec4(0);
}
float cloudMap(vec3 p, int detail) {
  float h = (p.y - 1250.0) / 2300.0; if (h < 0.0 || h > 1.0) return 0.0; vec3 a = (p - vec3(-350, 1250, 6700)) / vec3(1250, 2350, 1300), a2 = (p - vec3(-1750, 1250, 6300)) / vec3(1350, 1250, 1200), a3 = (p - vec3(1150, 1250, 7000)) / vec3(1500, 900, 1300), b = (p - vec3(5600, 1250, 9800)) / vec3(1500, 800, 1500), e = (p - vec3(-8200, 1250, 12500)) / vec3(2300, 900, 1800);
  float m = max(max(max(1.0 - length(a), 0.95 - length(a2)), 0.95 - length(a3)), max(0.85 - length(b), 0.85 - length(e))); float far = (vol(vec3(p.xz / 14000.0 + 0.37, 0.5)).x * 0.8 + vol(vec3(p.xz / 5000.0, 0.2)).x * 0.4 - 0.70) * 1.6 - 2.6 * smoothstep(17000.0, 9000.0, p.z) - h * 1.1; m = max(m, far); if (m < -0.30) return 0.0;
  float d = m * 2.3 - 0.50 + (vol(p / 3000.0 + 0.13).y - 0.45) * 1.9; if (detail > 0) d += smoothstep(-0.6, 0.3, d) * ((vol(p / 1150.0).y - 0.45) * 0.95 + (vol(p / 330.0).z - 0.45) * 0.30); return sat(d * 2.0) * smoothstep(-0.30, -0.05, m) * smoothstep(0.0, 0.035, h) * 0.024;
}
vec3 air(vec3 c, float t, vec3 rd) { vec3 k = exp(-t * vec3(4.5e-5, 6.5e-5, 1.05e-4) * 1.3); return c * k + HAZE * (1.0 - k); }
vec3 leafy(Card c, vec3 l, vec2 uv, float sh, float tint, vec3 a) { vec3 k = cardLight(c, l, SUN * 1.9 * sh * mix(0.55, 1.0, uv.y), SKY * 1.1 * mix(0.6, 1.0, uv.y), vec3(0.05, 0.06, 0.03) * sh); return k * mix(a, srgb(112., 100., 88.), c.b.y) * (0.7 + 0.6 * c.b.z); }
vec3 render(vec2 p) {
  vec3 ro = vec3(EYE.x, terr(EYE).x + 4.4, EYE.y), rd = camRay(p, ro, ro + vec3(0, 82, 1000), 0.36, 0.0); gEye = ro; gPix = 0.72 / uRes.y;
  // foreground grass, nearest row first
  if (rd.y < 0.0) for (int k = 0; k < 84; k++) {
    float z = 6.5 * pow(1.034, float(k)), t = z / rd.z; vec3 q = ro + rd * t; float sz = 0.17 + 0.0055 * z, g = terr(q.xz).x; if (q.y > g + 1.1) continue; if (q.y < g - 0.4) break; Plant b; b.t = -1.0; float c0 = floor(q.x / sz);
    for (int i = -1; i <= 1; i++) { vec2 c = vec2(c0 + float(i), float(k) + 500.0); vec4 h = hash4(c); vec2 s = vec2((c.x + 0.2 + 0.6 * h.x) * sz, q.z + 0.05 * z * (h.z - 0.5)); float e = abs(track(s)); if (e < 1.55 + 0.5 * h.y) continue; float tall = (0.34 + 0.40 * h.z * h.z) * mix(0.35, 1.0, smoothstep(1.5, 4.0, e + 1.4 * (h.x - 0.5))) * (0.7 + 0.9 * vn(s * 0.13)) * (0.62 + 0.004 * z) * smoothstep(110.0, 50.0, z); if (tall < 0.05) continue; vec3 base = vec3(s.x, terr(s).x - 0.03, s.y); plant(ro, rd, base, tall * 1.5, h.w < 0.6 ? GRASS + 1 : GRASS, h.y < 0.5 ? 1.0 : -1.0, SD, b); if (b.t > 0.0) { float v = vn(s * 0.21); vec3 a = mix(srgb(100., 118., 50.), srgb(146., 142., 80.), sat(v * 0.9 + 0.35 * h.x - 0.1)); if (b.c.b.z > 0.90) a = srgb(176., 158., 104.); vec3 l = cardLight(b.c, b.l, SUN * 1.7, SKY, vec3(0.05)); return l * a * mix(0.55, 1.25, sat(b.uv.y * 1.6)) * (0.8 + 0.4 * h.w); } }
  }
  Hit h = trace(ro, rd, 3.0, terrExit(ro, rd), 21.0, SD);
  if (h.t < 0.0) { vec2 s = skyline(rd, 7000.0, 16000.0, 2, 420.0, 5.1); vec3 c = skyLight(rd, SD, 0.75, 1.0) * vec3(0.66, 0.83, 1.14); if (s.x > 0.0) return air(srgb(58., 72., 52.), s.x, rd); float d; vec4 k = cloudMarch(ro, rd, 1250.0, 3550.0, 50000.0, 72, SD, SUN * 1.8, vec3(0.44, 0.51, 0.62), vec3(0.24, 0.28, 0.35), 650.0, d); return mix(c, c * k.a + k.rgb, exp(-d * 1.6e-5)); }
  vec3 q = ro + rd * h.t; vec2 cs = q.xz + SD.xz / SD.y * 1500.0; float cloud = mix(0.30, 1.0, smoothstep(0.56, 0.47, vol(vec3(cs / 5200.0 + 0.2, 0.41)).x + 0.06 * smoothstep(500.0, 100.0, h.t) * -1.0));
  if (h.tree) { float g = fract(h.tint); vec3 a = h.tint >= 2.0 ? mix(srgb(48., 68., 36.), srgb(66., 84., 42.), g) : mix(srgb(66., 92., 36.), srgb(104., 120., 50.), g); return air(leafy(h.c, h.l, h.uv, cloud, h.tint, a), h.t, rd); }
  vec4 c = parcel(q.xz); float d = q.z - EYE.y, e = abs(track(q.xz)), n1 = fbm(q.xz * 0.02, 4), n2 = vn(q.xz * vec2(1.1, 0.35)); vec3 N = terrNormal(q.xz, 6.0);
  vec3 a = c.y < 0.34 ? mix(srgb(120., 146., 54.), srgb(98., 128., 48.), c.z) : c.y < 0.60 ? mix(srgb(150., 158., 66.), srgb(172., 164., 84.), c.z) : c.y < 0.76 ? srgb(196., 176., 104.) : c.y < 0.84 ? srgb(148., 120., 84.) : mix(srgb(86., 118., 46.), srgb(118., 138., 60.), c.z);
  if (d < 150.0) a = mix(srgb(104., 116., 50.) * (0.6 + 0.6 * vn(q.xz * vec2(3.0, 1.0))), a, smoothstep(90.0, 150.0, d)); float dir = c.w * 3.14, rows = sin(dot(q.xz, vec2(cos(dir), sin(dir))) * 1.5) * exp(-h.t * 0.0022); a *= (0.82 + 0.30 * n2) * (1.0 + 0.5 * n1) * (1.0 + 0.10 * rows); a = mix(a, srgb(74., 92., 40.), 0.75 * smoothstep(0.19, 0.25, copse(q.xz)));
  float rut = smoothstep(0.42, 0.18, abs(e - 0.82)), tr = smoothstep(1.75, 1.35, e + 0.25 * fbm(q.xz * 1.3, 3)); vec3 grit = mix(srgb(186., 168., 138.), srgb(150., 132., 106.), vn(q.xz * 7.0)) * (0.80 + 0.22 * rut + 0.2 * vn(q.xz * 1.7) - 0.22 * smoothstep(0.62, 0.8, vn(q.xz * 9.0))); float fine = exp(-h.t * 0.05); grit *= 1.0 + fine * (0.55 * (vn(q.xz * 24.0) - 0.5) + 0.60 * (vn(q.xz * 61.0) - 0.5)); vec4 peb = cells(q.xz * 11.0); grit = mix(grit, srgb(206., 196., 176.) * (0.6 + 0.6 * hash(peb.zw)), fine * 0.8 * smoothstep(0.30, 0.18, peb.x) * step(0.72, hash(peb.zw + 9.0))); grit = mix(srgb(122., 122., 72.), grit, smoothstep(0.10, 0.60, e + 0.5 * vn(q.xz * vec2(3.0, 1.2)))); a = mix(a, grit, tr);
  float sh = cloud; if (h.t < 2200.0) { Hit s = trace(q, SD, 0.3, 60.0, 18.0, SD); if (s.tree) sh *= 0.18; }
  return air(a * (SUN * sat(dot(N, SD)) * sh + SKY * 0.95 + vec3(0.03, 0.035, 0.015)), h.t, rd);
}
