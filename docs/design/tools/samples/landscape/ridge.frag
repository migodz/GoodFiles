// Along a limestone crest with dwarf pine, blue ranges behind, clear summer day.
#define CLOUDS
#define CARDS 2.6
const vec3 SD = normalize(vec3(-0.62, 0.66, -0.25)), SUN = vec3(1.0, 0.95, 0.87) * 1.35, SKY = vec3(0.16, 0.24, 0.38), HAZE = vec3(0.34, 0.47, 0.68);
const vec2 EYE = vec2(-600, -5060);

float relief(vec2 p, vec4 T) { float t = distance(p, EYE), k = smoothstep(3500.0, 300.0, t); return 9.0 * (ridged(p * 0.013, 6) - 0.5) + k * (2.4 * (ridged(p * 0.11, 5) - 0.4) + 0.5 * fbm(p * 0.9, 4, 0.65)); }
float rocky(vec2 p, vec4 T, float slope) { return smoothstep(-0.12, 0.12, 0.95 * (slope - 1.72) + 1.2 * fbm(p * 0.012, 4) + 0.7 * fbm(p * 0.07, 4)); }
float steep(vec2 p, float e) { return length(vec2(terr(p + vec2(e, 0)).x - terr(p - vec2(e, 0)).x, terr(p + vec2(0, e)).x - terr(p - vec2(0, e)).x)) / (2.0 * e); }
vec4 plantAt(vec2 p, vec4 h, vec4 T) {
  float t = distance(p, EYE); if (t > 2600.0 || t < 14.0) return vec4(0); float r = rocky(p, T, steep(p, 6.0)), n = fbm(p * 0.018 + 7.0, 3);
  if (h.z > sat(1.35 - 1.5 * r) * smoothstep(-0.5, -0.1, n)) return vec4(0); return vec4(1.2 + 2.0 * h.w * h.w, BUSH, h.y, 0);
}
float cloudMap(vec3 p, int detail) {
  float h = (p.y - 2100.0) / 1000.0; if (h < 0.0 || h > 1.0) return 0.0; float m = vol(vec3(p.xz / 13000.0 + vec2(0.61, 0.18), 0.6)).x * 0.8 + vol(vec3(p.xz / 4600.0, 0.2)).x * 0.4;
  float c = (m - 0.765) * 4.4 - h * 0.9; if (c < -0.6) return 0.0; c += (vol(p / 2300.0).y - 0.44) * 1.3; if (detail > 0) c += (vol(p / 560.0).y - 0.45) * 0.45 + (vol(p / 180.0).z - 0.45) * 0.18; return sat(c * 3.0) * smoothstep(0.0, 0.08, h) * 0.018;
}
vec3 air(vec3 c, float t, vec3 rd) { vec3 k = exp(-t * vec3(2.4e-5, 3.8e-5, 6.6e-5) * 2.1); return c * k + HAZE * (0.9 + 0.7 * pow(sat(dot(rd, SD)), 3.0)) * (1.0 - k); }
vec3 render(vec2 p) {
  vec3 ro = vec3(EYE.x, 1490.0, EYE.y), rd = camRay(p, ro, ro + vec3(300, -40, 1000), 0.40, 0.0); gEye = ro; gPix = 0.8 / uRes.y;
  Hit h = trace(ro, rd, 6.0, terrExit(ro, rd), 14.0, SD);
  if (h.t < 0.0) { vec2 k2 = skyline(rd, 14000.0, 42000.0, 4, 2300.0, 3.7); if (k2.x > 0.0) return air(srgb(110., 112., 104.) * mix(0.35, 0.8, sat(0.5 + fbm(vec2(atan(rd.x, rd.z) * 60.0, rd.y * 160.0), 4))), k2.x, rd); vec3 c = skyLight(rd, SD, 0.7, 1.0) * vec3(0.80, 0.93, 1.12); float d; vec4 k = cloudMarch(ro, rd, 2100.0, 3100.0, 60000.0, 48, SD, SUN * 1.5, vec3(0.50, 0.57, 0.68), vec3(0.37, 0.42, 0.50), 380.0, d); return mix(c, c * k.a + k.rgb, exp(-d * 2.2e-5)); }
  vec3 q = ro + rd * h.t, b = h.tree ? h.base + vec3(0, 1.0, 0) : q; float sh = terrShadow(b + vec3(0, 7.0, 0), SD, 0.05, 3000.0);
  if (h.tree) { vec3 l = cardLight(h.c, h.l, SUN * 2.0 * sh, SKY * 1.1, vec3(0.04)); return air(l * mix(mix(srgb(62., 84., 36.), srgb(92., 108., 46.), h.tint), srgb(110., 98., 84.), h.c.b.y) * (0.7 + 0.6 * h.c.b.z), h.t, rd); }
  float e = max(5.0, h.t * 0.0012), r0 = relief(q.xz, h.T), e2 = max(0.12, h.t * 0.0010); vec3 N = terrNormal(q.xz, e), n = normalize(N + vec3(r0 - relief(q.xz + vec2(e2, 0), h.T), 0, r0 - relief(q.xz + vec2(0, e2), h.T)) / e2);
  float slope = length(N.xz) / N.y, a = fbm(q.xz * 0.004, 4), b2 = fbm(q.xz * 0.05, 4), near = smoothstep(2600.0, 500.0, h.t), rk = rocky(q.xz, h.T, steep(q.xz, 6.0) + 0.35 * near * (length(n.xz) / n.y - 0.7));
  vec3 grass = mix(srgb(112., 116., 64.), srgb(80., 94., 46.), sat(0.5 + 1.6 * a)) * (0.6 + 0.7 * vn(q.xz * 1.7)) * (0.6 + 0.8 * vn(q.xz * 0.23)); grass = mix(grass, srgb(136., 126., 82.), 0.6 * smoothstep(0.5, 0.8, vn(q.xz * 0.6 + 4.0))); grass = mix(grass, srgb(58., 78., 38.), (1.0 - near) * sat(0.6 + 1.5 * b2 - (q.y - 900.0) / 700.0)); // distant forest
  float st = fbm(vec3(q.x * 0.03, (q.y + 0.5 * q.x + 0.3 * q.z) * 0.07, q.z * 0.03), 5); vec3 rock = mix(srgb(176., 170., 156.), srgb(116., 112., 104.), sat(0.5 + 1.3 * st)) * (0.55 + 0.45 * vn(q * vec3(0.9, 0.5, 0.9)) + 0.4 * vn(q * 3.1)); rock = mix(rock, srgb(98., 94., 86.), 0.7 * sat(1.8 * fbm(q * vec3(0.25, 0.12, 0.25), 4)));
  float ao = h.T.z * sat(0.75 + 0.10 * r0); vec3 alb = mix(grass, rock, rk);
  vec3 c = alb * (SUN * sat(dot(n, SD)) * sh + SKY * ao * (0.4 + 0.6 * n.y) + vec3(0.06, 0.06, 0.045) * ao); return air(c, h.t, rd);
}
