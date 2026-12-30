// Dark lake valley, low sun breaking through the cloud deck and lighting the haze.
#define GROUND 2300.0
const vec3 SD = normalize(vec3(0.34, 0.125, 1.0)), SUN = vec3(1.0, 0.68, 0.42) * 1.5, SKY = vec3(0.15, 0.18, 0.235);
const vec3 EYE = vec3(-900, 1050, -6500);

float relief(vec2 p, vec4 T, float t) { return smoothstep(1.0, 40.0, T.x) * (26.0 * (ridged(p * 0.006, 5) - 0.5) + 5.0 * vn(p * 0.10)); }
float deck(vec2 q) { return 1.05 * (0.60 * vol(vec3(q * 0.115, 0.43)).y + 0.40 * vol(vec3(q * 0.31, 0.77)).y - 0.42) + 0.50 * fbm(q * 1.7 + 5.0, 6, 0.55); } // underside of a broken stratocumulus deck
vec3 heaven(vec3 rd) {
  float y = max(rd.y, 0.0), mu = sat(dot(rd, SD)), g = pow(mu, 24.0); vec2 q = rot(0.5) * (rd.xz / (y + 0.10)) * vec2(0.9, 1.25);
  vec3 clear = mix(srgb(255., 176., 96.), srgb(170., 158., 156.), smoothstep(0.02, 0.16, y)) * (0.55 + 0.5 * pow(mu, 6.0)) + vec3(1.0, 0.72, 0.38) * (0.9 * pow(mu, 90.0) + 3.0 * pow(mu, 1400.0));
  float w = fbm(q * 0.45 + 2.0, 4), a = deck(q) + 0.3 * w, b = deck(q - 0.13 * normalize(SD.xz)) + 0.3 * w;
  float d = smoothstep(-0.20, 0.30, a + 0.30 * w + 0.16 + 0.22 * smoothstep(0.03, 0.25, y) - 0.30 * g), rim = sat(0.5 + 2.6 * (a - b)); // cloud amount, side facing the sun
  vec3 grey = mix(srgb(88., 92., 104.), srgb(138., 138., 146.), rim), warm = mix(srgb(150., 104., 84.), srgb(255., 190., 134.), rim); vec3 c = mix(grey, warm, sat(0.95 * pow(mu, 26.0) + 0.16 * rim * smoothstep(0.30, 0.04, y))) * mix(1.0, 0.62, smoothstep(0.2, 0.75, a));
  c = mix(clear, c, d * smoothstep(0.0, 0.05, y)); return c * 0.8;
}
float lit(vec3 p) { float r = 1.0, t = 30.0 * (0.5 + rnd()); for (int i = 0; i < 22; i++) { vec3 q = p + SD * t; float d = q.y - terr(q.xz).x; r = min(r, 0.5 + 0.5 * d / (0.018 * t)); if (r < 0.0 || q.y > 2300.0) break; t += max(0.7 * d, 40.0 + 0.05 * t); } return sat(r); }
vec3 air(vec3 c, vec3 ro, vec3 rd, float t) { // haze with shadows of the ridges in it
  float dt = t / 16.0, od = 0.0, mu = dot(rd, SD), ph = 0.18 + 2.7 * pow(sat(mu), 18.0) + 0.45 * pow(sat(mu), 4.0); vec3 s = vec3(0); float x = dt * rnd();
  for (int i = 0; i < 16; i++, x += dt) { vec3 p = ro + rd * x; float k = (1.8e-5 + 0.60e-4 * exp(-max(p.y, 0.0) / 380.0)) * dt; vec3 l = SUN * ph * lit(p) * 0.55 + vec3(0.12, 0.145, 0.185); s += exp(-od) * (1.0 - exp(-k)) * l; od += k; } return c * exp(-od) + s;
}
vec3 land(vec3 ro, vec3 rd, float t, vec4 T) {
  vec3 p = ro + rd * t, n = groundNormal(p.xz, T, t, 14.0, 0.9); float a = fbm(p.xz * 0.006, 4), rk = smoothstep(0.75, 1.1, length(n.xz) / n.y + a); vec3 alb = mix(mix(srgb(50., 54., 44.), srgb(78., 76., 56.), sat(0.4 + a)), srgb(96., 92., 90.), 0.7 * rk) * (0.7 + 0.6 * vn(p.xz * 0.05));
  return alb * (SUN * 1.6 * sat(dot(n, SD)) * lit(p + vec3(0, 10, 0)) + SKY * T.z * (0.4 + 0.6 * n.y));
}
vec3 render(vec2 p) {
  vec3 ro = EYE, rd = camRay(p, ro, ro + vec3(190, -115, 1000), 0.40, 0.0); gEye = ro; gPix = 0.8 / uRes.y;
  vec4 T; float ex = terrExit(ro, rd), t = castLand(ro, rd, 100.0, ex, T), tw = rd.y < 0.0 ? -ro.y / rd.y : 1e9;
  if (tw < ex && (t < 0.0 || tw < t) && terr((ro + rd * tw).xz).x < 0.0) {
    vec3 q = ro + rd * tw; float wind = fbm(q.xz * vec2(0.0012, 0.0006), 4); vec2 s = rippleSlope(q.xz, tw, 14.0, 4) * 0.012 + gauss2() * mix(0.02, 0.05, sat(0.5 + wind)); vec3 n = normalize(vec3(-s.x, 1, -s.y)), r = reflect(rd, n); r.y = abs(r.y);
    vec4 U; float tr = castLand(q, r, 5.0, terrExit(q, r), U); vec3 c = tr > 0.0 ? land(q, r, tr, U) * 0.6 + vec3(0.06, 0.07, 0.085) : heaven(r); float F = fresnel(dot(-rd, n), 0.02); return air(c * F + vec3(0.02, 0.028, 0.034), ro, rd, tw);
  }
  if (t > 0.0) return air(land(ro, rd, t, T), ro, rd, t);
  vec2 k = skyline(rd, 11000.0, 40000.0, 4, 2000.0, 8.3); vec3 sky = heaven(rd); if (k.x < 0.0) return sky; vec3 h = heaven(normalize(vec3(rd.x, 0.02, rd.z))); return mix(h * mix(vec3(0.42, 0.50, 0.68), vec3(0.80, 0.78, 0.80), pow(sat(dot(rd, SD)), 22.0)), air(vec3(0.03), ro, rd, ex), 0.75 * exp(-(k.x - 11000.0) * 4.0e-5));
}
