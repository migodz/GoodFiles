// Alpine lake below a steep, partly forested limestone wall. The sun stands behind the ridge to the left, so the wall is
// raked by light while the meadow at the shore is fully lit.
#define CARDS 6.5
const vec3 SD = normalize(vec3(-0.66, 0.66, -0.22)), SUN = vec3(1.0, 0.94, 0.82) * 1.35, SKY = vec3(0.17, 0.24, 0.36), HAZE = vec3(0.38, 0.43, 0.46);

float relief(vec2 p, vec4 T) { return T.x < 1.5 ? 0.0 : 1.6 * fbm(p * 0.09, 4, 0.55) * smoothstep(20.0, 90.0, T.x) + 0.12 * vn(p * 1.3); }
float woods(vec2 p, vec4 T, float slope) {
  float n = fbm(p * 0.006, 4), meadow = smoothstep(62.0, 88.0, T.x + 40.0 * n + 26.0 * abs(p.x - 200.0) / 300.0);
  return meadow * smoothstep(2.0, 1.3, slope + 0.5 * n) * smoothstep(-0.2, 0.2, n + 0.36 - T.x / 1500.0);
}
vec4 plantAt(vec2 p, vec4 h, vec4 T) {
  if (T.x < 1.2) return vec4(0); float e = 6.0, slope = length(vec2(terr(p + vec2(e, 0)).x - terr(p - vec2(e, 0)).x, terr(p + vec2(0, e)).x - terr(p - vec2(0, e)).x)) / (2.0 * e);
  float w = woods(p, T, slope); float edge = step(T.x, 60.0) * step(1.0 - 0.75 * smoothstep(0.12, 0.42, fbm(p * vec2(0.011, 0.02) + 3.0, 2) + 0.25 * smoothstep(300.0, 520.0, abs(p.x - 60.0))), h.z); // single trees on the meadow
  if (h.z > w && edge < 0.5) return vec4(0); float g = fract(h.x * 7.31 + h.y); bool leaf = fbm(p * 0.01 + 5.0, 3) + (h.w - 0.5) * 0.7 > 0.22;
  float H = mix(0.55, 1.0, sat(1.4 - T.x / 700.0)) * (leaf ? 8.0 + 8.0 * g : 11.0 + 15.0 * g); return vec4(H, leaf ? float(LEAF) + floor(h.y * 2.99) : float(SPRUCE) + floor(h.y * 2.99), g, 0);
}
vec3 air(vec3 c, float t, vec3 rd, float y) { float m = 1.0 + 1.6 * sat(1.0 - y / 500.0); vec3 k = exp(-t * vec3(5.0e-5, 6.2e-5, 8.0e-5) * 1.05 * m); return c * k + HAZE * (0.7 + 1.0 * pow(sat(dot(rd, SD) * 0.5 + 0.5), 3.0)) * (1.0 - k); }
vec3 shade(vec3 ro, vec3 rd, Hit h) {
  vec3 p = ro + rd * h.t; vec3 q = h.tree ? h.base + vec3(0, 6, 0) : p; float sh = terrShadow(q + vec3(0, 2, 0), SD, 0.04, 2500.0);
  if (sh > 0.0 && h.T.x > 1.0 && h.T.x < 130.0 && !h.tree) { Hit c = trace(p, SD, 0.4, 120.0, 27.0, SD); if (c.tree) sh *= 0.12; }
  if (h.tree) {
    bool leaf = h.c.b.y < 0.5 && h.tint > 2.0; vec3 l = cardLight(h.c, h.l, SUN * 2.3 * sh * mix(0.45, 1.0, h.uv.y), SKY * h.T.z * mix(0.45, 1.0, h.uv.y), vec3(0.04) * sh);
    vec3 a = mix(srgb(66., 82., 38.), srgb(104., 114., 48.), h.tint); return l * mix(a, srgb(110., 98., 86.), h.c.b.y) * (0.7 + 0.6 * h.c.b.z);
  }
  float e = max(2.5, h.t * 0.0008); vec3 N = terrNormal(p.xz, e); float r0 = relief(p.xz, h.T), e2 = 0.5; vec3 n = normalize(N + vec3(r0 - relief(p.xz + vec2(e2, 0), h.T), 0, r0 - relief(p.xz + vec2(0, e2), h.T)) / e2 * 0.9);
  float slope = length(N.xz) / N.y, a = fbm(p.xz * 0.02, 4), b = fbm(p.xz * 0.16, 4);
  vec3 meadow = mix(srgb(134., 134., 74.), srgb(92., 108., 50.), sat(0.5 + 2.0 * a)) * (0.7 + 0.6 * vn(p.xz * vec2(0.8, 0.4))) * (0.85 + 0.5 * vn(p.xz * vec2(0.03, 0.12))), grass = mix(srgb(104., 116., 56.), srgb(122., 118., 72.), sat(0.5 + a + b));
  float st = fbm(vec3(p.x * 0.02, p.y * 0.10 + 2.0 * a, p.z * 0.02), 4); vec3 rock = mix(srgb(150., 146., 138.), srgb(96., 94., 92.), sat(0.5 + 1.6 * st)) * (0.75 + 0.5 * vn(vec3(p.x * 0.35, p.y * 0.06, p.z * 0.35)));
  float rk = smoothstep(1.25, 1.6, slope + 0.8 * b + 0.5 * a); vec3 alb = mix(mix(meadow, grass, smoothstep(40.0, 90.0, h.T.x)), rock, rk);
  alb = mix(srgb(120., 112., 98.), alb, smoothstep(0.35, 1.6, p.y + 0.8 * b));
  float ao = h.T.z * mix(1.0, 0.55, woods(p.xz, h.T, slope)); return alb * (SUN * sat(dot(n, SD)) * sh + SKY * ao * (0.4 + 0.6 * n.y) + vec3(0.05, 0.05, 0.035) * ao);
}
vec3 world(vec3 ro, vec3 rd, float t0) {
  Hit h = trace(ro, rd, t0, 4600.0, 27.0, SD); if (h.t < 0.0) return skyLight(rd, SD, 1.5, 1.0) * 0.9; vec3 p = ro + rd * h.t; return air(shade(ro, rd, h), distance(gEye, p), rd, p.y);
}
vec3 render(vec2 p) {
  vec3 ro = vec3(60, 9, -2300), rd = camRay(p, ro, vec3(110, 78, -1300), 0.285, 0.0); gEye = ro; gPix = 0.57 / uRes.y;
  if (rd.y < 0.0) {
    float t = -ro.y / rd.y; vec3 q = ro + rd * t;
    if (terr(q.xz).x < 0.0) {
      float wind = smoothstep(0.0, 0.5, fbm(q.xz * vec2(0.004, 0.012), 3) + 0.1); vec2 s = rippleSlope(q.xz, t, 3.0, 5) * mix(0.003, 0.009, wind) + gauss2() * mix(0.0015, 0.007, wind); vec3 n = normalize(vec3(-s.x, 1, -s.y)), r = reflect(rd, n); r.y = abs(r.y);
      float F = fresnel(dot(-rd, n), 0.02); vec3 c = world(q + vec3(0, 0.02, 0), r, 1.0); return mix(srgb(20., 48., 52.), c, F * 0.97) ;
    }
  }
  return world(ro, rd, 600.0);
}
