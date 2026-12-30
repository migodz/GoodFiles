// A snowy horn behind a still moorland lake, boulders in the shallows, clear polarised sky.
#define CLOUDS
#define GROUND 2500.0
const vec3 SD = normalize(vec3(-0.70, 0.50, -0.42)), SUN = vec3(1.0, 0.94, 0.84) * 1.35, SKY = vec3(0.15, 0.22, 0.35), HAZE = vec3(0.34, 0.46, 0.62);
const vec3 EYE = vec3(150, 2.1, -7000);

float relief(vec2 p, vec4 T, float t) {
  float hi = smoothstep(250.0, 700.0, T.x), r = hi * 40.0 * (ridged(p * 0.0045, 6) - 0.5) + (1.0 - hi) * 1.6 * smoothstep(0.2, 5.0, T.x) * fbm(p * 0.05, 4); return T.x < 0.05 ? 0.0 : r;
}
float cloudMap(vec3 p, int detail) { // a torn banner cloud on the lee side of the summit and a few puffs along the range
  vec3 a = (p - vec3(1500, 1560, 1700)) / vec3(950, 330, 700), b = (p - vec3(-3600, 1050, 4600)) / vec3(2600, 380, 900), c = (p - vec3(5200, 1150, 4300)) / vec3(1900, 420, 900);
  float m = max(max(0.95 - length(a), 0.75 - length(b)), 0.85 - length(c)); if (m < -0.45) return 0.0;
  vec4 v = vol(p / 2300.0 + 0.31); float d = m * 1.3 + (v.y - 0.47) * 1.7; if (detail > 0) d += (vol(p / 640.0).y - 0.45) * 0.75 + (vol(p / 190.0).z - 0.45) * 0.28;
  return sat(d * 2.2) * 0.011;
}
vec3 air(vec3 c, float t, vec3 rd) { vec3 k = exp(-t * vec3(1.6e-5, 2.6e-5, 4.6e-5) * 0.95); return c * k + HAZE * (0.9 + 0.8 * pow(sat(dot(rd, SD)), 4.0)) * (1.0 - k); }

vec3 land(vec3 ro, vec3 rd, float t, vec4 T) {
  vec3 p = ro + rd * t, N = terrNormal(p.xz, 9.0), n = groundNormal(p.xz, T, t, 8.0, 1.25); float slope = length(N.xz) / N.y, ns = length(n.xz) / n.y, a = fbm(p.xz * 0.0035, 4), b = fbm(p.xz * 0.03, 4);
  float sh = terrShadow(p + vec3(0, 8, 0), SD, 0.035, 7000.0);
  vec3 heath = mix(srgb(150., 122., 74.), srgb(108., 92., 56.), sat(0.5 + 1.5 * fbm(p.xz * 0.02, 4))); heath = mix(heath, srgb(98., 98., 56.), sat(0.1 + 1.6 * a)) * (0.6 + 0.8 * vn(p.xz * vec2(0.06, 0.10))); heath = mix(heath, srgb(66., 64., 44.), 0.8 * smoothstep(0.62, 0.75, vn(p.xz * 0.045) + 0.3 * a)); heath = mix(heath, srgb(150., 144., 134.), smoothstep(0.72, 0.8, vn(p.xz * 0.11 + 9.0) + 0.3 * slope));
  float st = fbm(vec3(p.x * 0.003 + 0.004 * p.y, p.y * 0.012, p.z * 0.003), 4); vec3 rock = mix(srgb(140., 134., 120.), srgb(96., 93., 84.), sat(0.5 + 1.1 * st)) * (0.8 + 0.4 * vn(p.xz * 0.08));
  rock = mix(rock, srgb(142., 124., 98.), 0.25 * smoothstep(0.0, 0.5, fbm(p.xz * 0.0016 + 4.0, 3)));
  vec3 alb = mix(heath, rock, smoothstep(0.45, 0.8, slope + 0.5 * b + (p.y - 420.0) / 900.0));
  vec3 W = terrNormal(p.xz, 45.0); float ws = length(W.xz) / W.y; // snow lies on ledges, in couloirs and on the shaded side
  float sn = smoothstep(-0.07, 0.07, 0.13 + (p.y - 760.0) / 800.0 + 0.7 * a + 0.22 * b + 0.10 * (T.y - 4.2) + 0.9 * (1.0 - 0.42 * ws - 0.24 * slope - 0.24 * ns) - 0.12 * dot(W, SD)) * smoothstep(260.0, 420.0, p.y + 200.0 * a); alb = mix(alb, vec3(0.86, 0.88, 0.90), sn);
  float ao = T.z * T.z; vec3 fill = SKY * ao * (0.45 + 0.55 * n.y) + vec3(0.07, 0.07, 0.065) * ao * (1.0 + sn); return alb * (SUN * sat(dot(n, SD)) * sh + fill);
}

// ---- boulders ----
const int NB = 10;
const vec4 STONE[NB] = vec4[NB](vec4(-3.5, 0.10, 11.0, 1.45), vec4(-1.55, -0.12, 11.6, 0.72), vec4(5.4, -0.05, 18.0, 1.05), vec4(7.0, -0.12, 17.6, 0.72), vec4(-6.4, 0.0, 15.0, 1.2), vec4(2.3, -0.10, 11.4, 0.33), vec4(1.55, -0.13, 12.4, 0.26), vec4(-0.35, -0.12, 11.2, 0.22), vec4(4.0, -0.15, 16.5, 0.42), vec4(-9.0, -0.1, 21.0, 1.1));
float rocks(vec3 p, bool fine) {
  float d = 1e3;
  for (int i = 0; i < NB; i++) { vec3 q = (p - STONE[i].xyz) / STONE[i].w; float r = length(q) - 1.35; if (r > 0.25) { d = min(d, r * STONE[i].w); continue; }
    q.xz = rot(float(i) * 2.1 + 0.4) * q.xz; q.y *= 1.35; float s = float(i) + 2.0, b = block(q, s, 0.30); if (b < 0.35) { b -= granite(q, s); if (fine) b -= 0.030 * fbm(q * 11.0, 5); } d = min(d, b * STONE[i].w / 1.35); }
  return d;
}
float castRocks(vec3 ro, vec3 rd, float t, float tmax) { for (int i = 0; i < 170; i++) { float d = rocks(ro + rd * t, false); if (d < 0.0009 * t) return t; t += d * 0.6; if (t > tmax) break; } return -1.0; }
vec3 rockShade(vec3 ro, vec3 rd, float t) {
  vec3 p = ro + rd * t; vec2 e = vec2(max(0.004, t * 0.0009), 0); float d = rocks(p, true); vec3 n = normalize(vec3(rocks(p + e.xyy, true), rocks(p + e.yxy, true), rocks(p + e.yyx, true)) - d);
  float sh = 1.0, q = 0.05; for (int i = 0; i < 24; i++) { float r = rocks(p + n * 0.02 + SD * q, false); sh = min(sh, 9.0 * r / q); if (sh < 0.0 || q > 6.0) break; q += clamp(r, 0.03, 0.4); } sh = sat(sh);
  float ao = sat(0.35 + 1.3 * rocks(p + n * 0.5, false)) * sat(0.4 + rocks(p + n * 0.12, false) * 5.0), a = fbm(p * 1.4, 4), b = fbm(p * 7.0 + 3.0, 4);
  vec3 c = mix(srgb(104., 94., 84.), srgb(66., 61., 58.), sat(0.5 + 1.5 * a)); c = mix(c, srgb(140., 128., 114.), sat(b * 1.5)); c *= 0.62 + 0.40 * vn(p * 45.0) + 0.36 * vn(p * 110.0);
  float li = fbm(p * 5.0 + 9.0, 5); c = mix(c, srgb(150., 148., 134.), 0.75 * smoothstep(0.10, 0.20, li) * smoothstep(-0.1, 0.5, n.y)); c = mix(c, srgb(44., 42., 40.), 0.7 * smoothstep(0.12, 0.24, fbm(p * 4.0 + 21.0, 5))); // pale and black lichen
  c *= mix(0.35, 1.0, smoothstep(0.03, 0.16, p.y + 0.05 * a)); // wet line
  return c * (SUN * sat(dot(n, SD)) * sh + SKY * ao * (0.5 + 0.5 * n.y) + vec3(0.07, 0.06, 0.05) * ao * (0.5 - 0.4 * n.y));
}
vec3 backdrop(vec3 ro, vec3 rd, int steps) {
  vec4 T; float t = castLand(ro, rd, 40.0, 17000.0, T), far = t > 0.0 ? t : 17000.0; vec3 c;
  if (t > 0.0) c = air(land(ro, rd, t, T), t, rd); else c = skyLight(rd, SD, 0.55, 0.9) * vec3(0.74, 0.89, 1.10);
  if (rd.y > 0.0) { float d; vec4 k = cloudMarch(ro, rd, 550.0, 2150.0, far, steps, SD, SUN * 1.6, vec3(0.50, 0.58, 0.70), vec3(0.34, 0.41, 0.52), 350.0, d); c = c * k.a + air(k.rgb, d * 0.7 * step(k.a, 0.99), rd) * step(k.a, 0.99) + k.rgb * step(0.99, k.a); }
  return c;
}
vec3 render(vec2 p) {
  vec3 ro = EYE, rd = camRay(p, ro, ro + vec3(0, 72, 1000), 0.295, 0.0); gEye = ro; gPix = 0.59 / uRes.y;
  vec3 o = vec3(0); float tw = rd.y < 0.0 ? -ro.y / rd.y : 1e5, r = castRocks(vec3(0, ro.y, 0), normalize(rd), 4.0 + rnd(), min(tw, 40.0)); if (r > 0.0) return rockShade(vec3(0, ro.y, 0), rd, r);
  if (rd.y < 0.0) {
    vec3 q = ro + rd * tw; vec4 T = terr(q.xz);
    if (T.x < 0.0) {
      float calm = smoothstep(0.25, -0.25, fbm(q.xz * vec2(0.01, 0.03), 3)); vec2 s = rippleSlope(q.xz, tw, 0.9, 5) * mix(0.0045, 0.0012, calm) + gauss2() * 0.0011; vec3 n = normalize(vec3(-s.x, 1, -s.y)), w = reflect(rd, n); w.y = abs(w.y);
      float F = fresnel(dot(-rd, n), 0.02); vec3 l = q - vec3(ro.x, 0, ro.z); float rr = castRocks(l + vec3(0, 0.004, 0), w, 0.01, 30.0); vec3 c = rr > 0.0 ? rockShade(l, w, rr) : backdrop(q, w, 36);
      vec3 bed = mix(srgb(58., 62., 52.), srgb(18., 36., 44.), smoothstep(6.0, 26.0, tw)) * (0.8 + 0.5 * vn(l.xz * 2.5)); bed *= 0.75; return c * F + bed * (1.0 - F);
    }
  }
  return backdrop(ro, rd, 56);
}
