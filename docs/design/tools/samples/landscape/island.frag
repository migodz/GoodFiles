// Red granite islet in a turquoise sea, bright hazy sky.
const vec3 SD = normalize(vec3(-0.58, 0.66, -0.48)), SUN = vec3(1.0, 0.95, 0.88) * 1.05, SKY = vec3(0.30, 0.35, 0.40); const float EYE = 7.5;
const int N = 15;
const vec4 B[N] = vec4[N](vec4(7.4, 2.4, 67.0, 5.4), vec4(11.8, 0.4, 68.0, 4.2), vec4(2.2, 0.0, 65.0, 4.0), vec4(-2.6, -0.4, 66.5, 3.4), vec4(14.6, -0.2, 66.0, 3.4), vec4(4.5, -0.9, 61.5, 3.4), vec4(-7.0, -0.9, 64.0, 2.8), vec4(18.6, -0.9, 67.0, 2.6), vec4(9.5, -1.0, 62.0, 3.0),
  vec4(-17.0, 0.0, 78.0, 3.6), vec4(-20.2, -0.7, 77.0, 2.6), vec4(-13.2, -0.9, 76.0, 2.2), vec4(-0.8, -1.2, 60.0, 2.0), vec4(-10.6, -1.3, 61.0, 1.9), vec4(23.5, -1.2, 70.0, 2.1));

float rocks(vec3 p, int o) {
  float d = 1e3; for (int i = 0; i < N; i++) { vec3 q = (p - B[i].xyz) / B[i].w; float r = length(q * vec3(0.8, 1.0, 0.8)) - 1.3; if (r > 0.6) { d = min(d, (r - 0.1) * B[i].w); continue; } q.xz = rot(float(i) * 1.7) * q.xz; q *= vec3(0.86, 1.18, 1.0); d = smin(d, block(q, float(i) + 21.0, 0.16) * B[i].w * 0.86, 0.15); }
  if (d > 1.6 || o == 0) return d; vec3 q = p / 2.6; d -= 2.6 * weather(q, normalize(vec3(0.42, 0.88, 0.2)), 3.0); if (o > 1) d -= 0.10 * fbm(p * 3.1, 4); return d;
}
float castRocks(vec3 ro, vec3 rd, float t, float tmax) { for (int i = 0; i < 140; i++) { vec3 p = ro + rd * t; if (t > tmax || (rd.y > 0.0 && p.y > 13.0)) break; float d = rocks(p, 1); if (d < 0.0006 * t) return t; t += d * 0.6; } return -1.0; }
vec3 heaven(vec3 rd) { float y = max(rd.y, 0.0); vec2 q = rd.xz / (y + 0.12); float c = fbm(q * vec2(0.3, 0.7) + 5.0, 5); vec3 s = 1.25 * mix(srgb(222., 234., 240.), srgb(164., 202., 230.), smoothstep(0.0, 0.32, y)); return mix(s, 1.2 * srgb(242., 243., 243.), 0.6 * smoothstep(-0.15, 0.4, c)); }
vec3 rockShade(vec3 ro, vec3 rd, float t) {
  vec3 p = ro + rd * t; float e = max(0.02, t * 0.0009), d = rocks(p, 2); vec3 n = normalize(vec3(rocks(p + vec3(e, 0, 0), 2), rocks(p + vec3(0, e, 0), 2), rocks(p + vec3(0, 0, e), 2)) - d);
  float sh = 1.0, q = 0.25; for (int i = 0; i < 22; i++) { float r = rocks(p + n * 0.06 + SD * q, 1); sh = min(sh, 10.0 * r / q); if (sh < 0.0 || q > 14.0) break; q += clamp(r, 0.12, 1.2); } sh = sat(sh);
  float ao = sat(0.25 + 0.55 * rocks(p + n * 1.3, 1)) * sat(0.35 + 2.0 * rocks(p + n * 0.3, 1)), a = fbm(p * 0.5, 5), b = fbm(p * 2.6 + 3.0, 4);
  vec3 c = mix(srgb(172., 104., 74.), srgb(116., 72., 56.), sat(0.5 + 1.7 * a)); c = mix(c, srgb(188., 138., 106.), 0.7 * sat(1.6 * b)); c = mix(c, srgb(84., 62., 54.), 0.6 * smoothstep(0.1, 0.4, fbm(p * vec3(0.9, 0.3, 0.9) + 9.0, 4)));
  float tide = p.y + 0.5 * a + 0.2 * b; c *= mix(vec3(0.34, 0.33, 0.34), vec3(1), smoothstep(0.35, 1.2, tide)); 
  return c * (SUN * 1.25 * sat(dot(n, SD)) * sh + SKY * ao * (0.55 + 0.45 * n.y) + vec3(0.03, 0.07, 0.07) * sat(-n.y + 0.3) * exp(-max(p.y, 0.0) * 0.6));
}
vec3 render(vec2 p) {
  vec3 ro = vec3(0, EYE, 0), rd = camRay(p, ro, vec3(0, EYE - 45.0, 1000), 0.215, 0.0); gEye = ro; gPix = 0.43 / uRes.y;
  vec3 n = vec3(0, 1, 0); float tw = rd.y < -2e-4 ? seaHit(ro, rd, 5.5, 0.62, n) : 1e5, r = castRocks(ro, rd, 45.0, min(tw, 110.0)); vec3 q = ro + rd * min(tw, 3e4);
  if (r > 0.0) return rockShade(ro, rd, r);
  if (rd.y >= -2e-4) return heaven(rd);
  float d = rocks(vec3(q.x, 0.0, q.z), 1), far = smoothstep(60.0, 1200.0, tw); vec2 j = gauss2() * mix(0.03, 0.14, far); n = normalize(n + vec3(j.x, 0, j.y)); vec3 w = reflect(rd, n); w.y = abs(w.y);
  float F = min(fresnel(max(dot(-rd, n), 0.05), 0.02), 0.6); vec3 up = heaven(normalize(w + vec3(0, 0.10, 0))) * vec3(0.80, 0.90, 0.97);
  if (d < 9.0) { float rr = castRocks(q + vec3(0, 0.05, 0), w, 0.1, 30.0); if (rr > 0.0) up = srgb(120., 78., 62.) * (0.35 + 0.4 * SUN); }
  vec2 s = -n.xz / n.y;
  float patches = fbm(q.xz * vec2(0.05, 0.13) + 3.0, 4), reef = smoothstep(0.05, 0.40, patches + 0.45 * smoothstep(11.0, 0.0, d) - 0.24), deep = smoothstep(40.0, 420.0, tw);
  vec3 body = mix(srgb(42., 158., 162.), srgb(16., 112., 134.), deep); body = mix(body, srgb(86., 126., 108.), 0.65 * reef * (1.0 - deep)); body = mix(body, srgb(150., 206., 194.), 0.35 * smoothstep(0.05, 0.4, -patches) * (1.0 - deep)); body *= 0.55 + 0.75 * sat(0.45 + 1.3 * s.y + 0.5 * (q.y + 0.1));
  vec3 c = mix(body, up, F);
  float lace = cells(vec3(q.x * 0.9, q.z * 1.5, 0.7) + 0.9 * vn(vec3(q.xz * 0.8, 3.0))).x, f = fbm(q.xz * vec2(0.5, 0.9), 4); // surf around the rocks and a few whitecaps
  float foam = smoothstep(2.6, 0.0, d + 2.4 * f + 0.5) * (0.45 + 0.55 * smoothstep(0.35, 0.75, lace)) + 0.8 * smoothstep(5.5, 0.8, d + 3.5 * f) * smoothstep(0.62, 0.86, lace);
  float cap = smoothstep(0.52, 0.62, vn(q.xz * vec2(0.16, 0.55)) * 0.6 + 0.4 * vn(q.xz * vec2(0.9, 2.2)) + 0.16 * fbm(q.xz * 0.02, 3) - 0.10) * smoothstep(50.0, 120.0, tw) * exp(-tw * 0.0016); foam = sat(foam + 0.55 * cap);
  c = mix(c, vec3(0.86, 0.90, 0.90) * (0.75 + 0.35 * vn(q.xz * 4.0)), foam); return mix(c, srgb(206., 222., 228.), 1.0 - exp(-tw * 1.3e-4));
}
