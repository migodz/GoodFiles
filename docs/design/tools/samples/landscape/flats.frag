// Tidal flat at low water: wet sand, ankle-deep pools, scattered dark stones, blue mountains under an even overcast.
const vec3 SKY = vec3(0.50, 0.545, 0.60); const float EYE = 1.35;

vec3 heaven(vec3 rd) {
  float y = max(rd.y, 0.0); vec2 q = rd.xz / (y + 0.16); float w = fbm(q * 0.55 + 3.0, 3), a = fbm(q * vec2(0.75, 1.5) + 0.9 * w + 8.0, 6, 0.52), b = fbm(q * vec2(0.75, 1.5) + 0.9 * w + 7.9, 5, 0.52);
  vec3 c = mix(srgb(188., 198., 208.), srgb(232., 234., 236.), sat(0.55 + 1.5 * a + 1.2 * (a - b))); c = mix(c, srgb(150., 160., 174.), 0.75 * smoothstep(0.05, 0.42, -a - 0.2 * w)); return mix(srgb(222., 224., 224.), c, smoothstep(0.0, 0.16, y));
}
// mountain chain: three ranges, each a warped ridged profile with gullies
vec3 ranges(vec3 rd) {
  float az = atan(rd.x, rd.z), el = rd.y / length(rd.xz); vec3 sky = heaven(rd);
  for (int i = 0; i < 4; i++) {
    float f = float(i), x = az * (3.4 - 0.5 * f) + 5.3 + 11.0 * f, big = 0.55 + 0.6 * fbm(vec2(x * 0.9, 2.0 + f), 2), h = (0.036 + 0.036 * f) * (0.35 + 1.35 * big * ridged(vec2(x * 1.15, f), 7)) * (i == 0 ? smoothstep(-0.05, -0.55, az) + 0.8 * smoothstep(0.30, 0.6, az) + 0.12 : 1.0); if (el > h) continue;
    float k = el / h, g = ridged(vec2(x * 7.0 + 1.6 * k, k * 0.9 + f), 5), cloud = smoothstep(0.128, 0.165, el + 0.012 * fbm(vec2(x * 6.0, el * 60.0), 3)); // tops brush the cloud base
    vec3 c = mix(srgb(58., 88., 110.), srgb(136., 168., 190.), f / 3.4) * (0.82 + 0.34 * g * (0.4 + 0.6 * k)); if (i > 1) c = mix(c, srgb(205., 214., 222.), 0.35 * smoothstep(0.62, 0.8, g) * smoothstep(0.5, 0.9, k));
    c = mix(c, srgb(178., 194., 206.), 0.45 * exp(-k * 3.5)); return mix(c, sky, 0.75 * cloud);
  }
  return sky;
}
float bed(vec2 p) { // sand height relative to the water, metres
  float r = distance(p, vec2(0)); float n = fbm(vec2(p.x * 0.035, p.y * 0.075) + 2.0, 4), m = fbm(p * 0.35 + 9.0, 4); return -0.035 + 0.10 * n + 0.022 * m + 0.05 * smoothstep(130.0, 330.0, p.y) + 0.004 * sin(p.y * 9.0 + 5.0 * vn(p * 0.8)) * smoothstep(40.0, 5.0, r);
}
// stones: one per cell, dense bands and open water between them
const float CELL = 1.9;
bool stoneAt(vec2 c, out vec3 pos, out float s) { vec4 h = hash4(c + 40.0); vec2 q = (c + 0.5 + 0.7 * (h.xy - 0.5)) * CELL; float n = fbm(q * vec2(0.05, 0.10) + 4.0, 3) + 0.0011 * q.y; pos = vec3(q.x, 0, q.y); s = mix(0.10, 0.44, pow(h.z, 3.0)); return h.w < 0.36 + 1.3 * n; }
float stones(vec3 p, bool fine, out float wet) {
  float d = 1e3; vec2 c0 = floor(p.xz / CELL); wet = 0.0;
  for (int j = -1; j <= 1; j++) for (int i = -1; i <= 1; i++) { vec3 o; float s; vec2 c = c0 + vec2(i, j); if (!stoneAt(c, o, s)) continue; vec3 q = (p - o) / s; float r = length(q * vec3(0.75, 1.2, 0.85)) - 1.25; if (r > 0.4) { d = min(d, r * s * 0.8); continue; }
    float id = hash(c + 9.0) * 40.0; q.xz = rot(id) * q.xz; q *= vec3(0.80, 1.75, 1.0); float b = block(q, floor(id), 0.35) - 0.16 * fbm(q * 2.0 + id, fine ? 6 : 3); d = min(d, b * s * 0.55); }
  return d;
}
float castStones(vec3 ro, vec3 rd, float t, float tmax) { float w; for (int i = 0; i < 130; i++) { vec3 p = ro + rd * t; if (t > tmax || (p.y > 0.75 && rd.y > 0.0)) break; if (p.y > 0.6) { t += max((p.y - 0.55) / max(-rd.y, 0.02), 0.05); continue; } float d = stones(p, false, w); if (d < 0.0008 * t) return t; t += min(max(d * 0.8, 0.0012 * t), 0.7); } return -1.0; }
vec3 air(vec3 c, float t) { return mix(c, srgb(170., 186., 198.), 1.0 - exp(-t * 0.0011)); }
vec3 stoneShade(vec3 ro, vec3 rd, float t) {
  vec3 p = ro + rd * t; float w, e = max(0.004, t * 0.0011), d = stones(p, true, w); vec3 n = normalize(vec3(stones(p + vec3(e, 0, 0), true, w), stones(p + vec3(0, e, 0), true, w), stones(p + vec3(0, 0, e), true, w)) - d);
  float a = fbm(p * 5.0, 4), weed = smoothstep(-0.1, 0.25, a + 0.8 * (0.16 - p.y) + 0.2 * n.y); vec3 c = mix(srgb(92., 92., 92.), srgb(52., 52., 40.), weed) * (0.7 + 0.6 * vn(p * 30.0)); float ao = sat(0.3 + 2.2 * p.y + 0.4 * n.y);
  vec3 r = reflect(rd, n); return c * SKY * ao * (0.45 + 0.65 * n.y) * 1.25 + heaven(vec3(r.x, abs(r.y), r.z)) * 0.10 * fresnel(dot(-rd, n), 0.05) * 3.0 * ao;
}
vec3 backdrop(vec3 rd) { return ranges(rd); }
vec3 render(vec2 p) {
  vec3 ro = vec3(0, EYE, 0), rd = camRay(p, ro, vec3(0, EYE - 46.0, 1000), 0.30, 0.0); gEye = ro; gPix = 0.6 / uRes.y;
  // shallow depth of field: focus at 22 m, wide aperture
  vec2 l = gauss2() * 0.0065; float tf = 24.0 / rd.z; vec3 f = ro + rd * tf; ro += vec3(l, 0); rd = normalize(f - ro);
  float tw = rd.y < 0.0 ? -ro.y / rd.y : 1e5, ts = tw < 1e4 ? castStones(ro, rd, 1.0, min(tw + 0.3, 420.0)) : -1.0; if (ts > 0.0 && ts < tw) return air(stoneShade(ro, rd, ts), ts);
  if (rd.y >= 0.0 || tw > 900.0) return backdrop(rd.y < 0.0 ? vec3(rd.x, 0.0005, rd.z) : rd);
  vec3 q = ro + rd * tw; float b = bed(q.xz), dry = smoothstep(-0.004, 0.012, b), w; vec2 s = rippleSlope(q.xz, tw, 0.55, 5) * mix(0.012, 0.0, dry) + gauss2() * mix(0.004, 0.06, dry); float e = 0.05; if (dry > 0.0) s += dry * vec2(bed(q.xz + vec2(e, 0)) - b, bed(q.xz + vec2(0, e)) - b) / e;
  vec3 n = normalize(vec3(-s.x, 1, -s.y)), r = reflect(rd, n); r.y = abs(r.y) + 1e-4; float tr = castStones(q + vec3(0, 0.003, 0), r, 0.01, 9.0); vec3 c = tr > 0.0 ? stoneShade(q, r, tr) : backdrop(r); float F = fresnel(dot(-rd, n), 0.02);
  float ao = sat(0.35 + 3.0 * stones(q + vec3(0, 0.02, 0), false, w)); vec3 sand = mix(srgb(116., 108., 96.), srgb(84., 80., 74.), vn(q.xz * 3.0)) * (0.85 + 0.3 * vn(q.xz * 22.0)) * SKY * ao; sand *= mix(vec3(0.45, 0.52, 0.55), vec3(0.62), dry);
  return air(sand * (1.0 - F) + c * F * mix(1.0, 0.55, dry) * mix(0.6, 1.0, ao), tw);
}
