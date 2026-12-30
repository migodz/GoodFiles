// Long lake between glacially rounded, forested mountains on a clear summer day.
#define CLOUDS
const vec3 SD = normalize(vec3(0.72, 0.50, -0.42)), SUN = vec3(1.0, 0.95, 0.87) * 1.25, SKY = vec3(0.17, 0.25, 0.40), HAZE = vec3(0.36, 0.47, 0.62);
const float Z0 = -7000.0; // camera position along the lake

float forest(vec2 p, vec4 t, float slope) { // tree density 0..1
  float n = fbm(p * 0.0021, 4) + 0.5 * fbm(p * 0.013, 3);
  return smoothstep(0.0, 0.35, n * 0.9 + 0.55 + (640.0 - t.x) / 420.0) * smoothstep(1.7, 1.1, slope + 0.6 * n) * smoothstep(1.0, 6.0, t.x);
}
vec3 canopy(vec2 p, float dens) { // height of the crowns, relative height, tree id
  const float S = 7.5; vec2 b = floor(p / S - 0.5); vec3 r = vec3(0);
  for (int j = 0; j < 2; j++) for (int i = 0; i < 2; i++) {
    vec2 c = b + vec2(i, j); vec4 h = hash4(c); if (h.w > dens * 1.15) continue;
    float R = S * (0.42 + 0.26 * h.z), d = length(p - (c + 0.5 + 0.7 * (h.xy - 0.5)) * S) / R, H = (9.0 + 11.0 * h.z) * (0.5 + 0.5 * dens);
    if (d < 1.0) { float y = H * (h.x < 0.72 ? 1.0 - d : 0.72 * sqrt(1.0 - d * d)); if (y > r.x) r = vec3(y, y / H, h.x < 0.72 ? h.x : 1.0 + h.x); }
  }
  return r;
}
float detail(vec2 p, float t) { return 7.0 * fbm(p * 0.02, 5, 0.55); }

struct Hit { float t; vec4 terr; float dens; vec3 can; };
Hit march(vec3 ro, vec3 rd, float tmax) {
  Hit h; h.t = -1.0; h.can = vec3(0); h.dens = 0.0; float t = 2.0 + 4.0 * rnd(), pt = t;
  for (int i = 0; i < 400; i++) {
    vec3 p = ro + rd * t; if (t > tmax || p.y > 2300.0) break;
    vec4 T = terr(p.xz); float d = p.y - T.x; float g = 0.0;
    if (d < 34.0) { d -= detail(p.xz, t); if (d < 24.0) { float e = 14.0; vec2 s = vec2(terr(p.xz + vec2(e, 0)).x - T.x, terr(p.xz + vec2(0, e)).x - T.x) / e; h.dens = forest(p.xz, T, length(s)); h.can = canopy(p.xz, h.dens); g = h.can.x; } }
    if (d - g < 0.0) { h.t = t; h.terr = T; return h; }
    pt = t; t += max(d > 26.0 ? max((d - 20.0) * 0.6, 4.0 + 0.004 * t) : min((d - g) * 0.35, 2.5 + 0.0012 * t), 0.0003 * t);
    if (i == 399 && d < 60.0) { h.t = t; h.terr = T; }
  }
  return h;
}
float cloudMap(vec3 p, int detail) {
  float h = (p.y - 1500.0) / 1500.0; if (h < 0.0 || h > 1.0) return 0.0;
  float m = vol(vec3(p.xz / 15000.0 + vec2(0.13, 0.42), 0.3)).x * 0.75 + vol(vec3(p.xz / 5200.0, 0.7)).x * 0.45; // where the thermals are
  float c = (m - 0.70) * 4.2 - h * 0.95; if (c < -0.6) return 0.0;
  vec4 v = vol(p / 2600.0); c += (v.y - 0.42) * 1.25; if (detail > 0) { vec3 q = p / 620.0; c += (vol(q).y - 0.45) * 0.42; c += (vol(q * 3.1).z - 0.45) * 0.16; }
  return sat(c * 3.0) * smoothstep(0.0, 0.06, h) * 0.02;
}
vec3 air(vec3 c, float t, vec3 rd) { vec3 k = exp(-t * vec3(1.9e-5, 2.9e-5, 5.0e-5) * 1.05); return c * k + HAZE * (1.0 + 0.8 * pow(sat(dot(rd, SD)), 4.0)) * (1.0 - k); }

vec3 land(vec3 ro, vec3 rd, Hit h) {
  vec3 p = ro + rd * h.t; float e = max(8.0, h.t * 0.001); vec3 N = terrNormal(p.xz, e), W = terrNormal(p.xz, 90.0); N = normalize(N * vec3(1.5, 1.0, 1.5) + 0.8 * (N - W)); // exaggerate gullies slightly, like low sun does
  float s0 = detail(p.xz, h.t), e2 = max(0.8, h.t * 0.0006); vec3 n = normalize(N + vec3(s0 - detail(p.xz + vec2(e2, 0), h.t), 0.0, s0 - detail(p.xz + vec2(0, e2), h.t)) / e2 * 0.8);
  float sh = terrShadow(p + vec3(0, 6, 0), SD, 0.05, 6000.0), sky = h.terr.z; float slope = length(N.xz) / N.y;
  float a = fbm(p.xz * 0.004, 4), b = fbm(p.xz * 0.05, 3);
  vec3 grass = mix(srgb(112., 120., 62.), srgb(84., 98., 48.), sat(0.5 + a)); grass = mix(grass, srgb(128., 118., 78.), sat(b + 0.2 + (h.terr.x - 600.0) / 700.0));
  float strata = fbm(vec3(p.x * 0.006, p.y * 0.035 + 5.0 * a, p.z * 0.006), 3) + 0.5; vec3 rock = mix(srgb(124., 120., 114.), srgb(92., 90., 88.), strata) * (0.8 + 0.5 * vn(p.xz * 0.11));
  float rk = smoothstep(0.75, 1.15, slope + 0.7 * b + 0.25 * a + (h.terr.x - 750.0) / 1600.0); vec3 alb = mix(grass, rock, rk);
  float sn = smoothstep(0.1, 0.35, (h.terr.x - 1010.0) / 260.0 + 2.2 * a + 0.6 * b - 0.9 * slope + 0.10 * (h.terr.y - 5.0)); alb = mix(alb, vec3(0.8, 0.82, 0.85), sn);
  vec3 lit; float ao = 1.0;
  if (h.can.x > 0.3) { // crown: soft normal, darker towards the ground, partly self shadowed
    float e3 = max(0.9, h.t * 0.00035); float x1 = canopy(p.xz + vec2(e3, 0), h.dens).x, z1 = canopy(p.xz + vec2(0, e3), h.dens).x; vec3 cn = normalize(vec3(h.can.x - x1, e3 * 1.6, h.can.x - z1));
    n = normalize(cn + 0.7 * N); bool leaf = h.can.z > 1.0; float id = fract(h.can.z * 17.3);
    alb = leaf ? mix(srgb(104., 116., 54.), srgb(84., 100., 48.), id) : mix(srgb(44., 60., 36.), srgb(68., 80., 45.), id); alb *= (1.0 + 0.7 * a) * mix(1.25, 0.8, smoothstep(2.0, 8.0, h.terr.y));
    ao = mix(0.25, 1.0, h.can.y); float ss = 1.0; vec3 q = p; for (int i = 0; i < 4; i++) { q += SD * (1.5 + 1.5 * float(i)); float cc = canopy(q.xz, h.dens).x + terr(q.xz).x + s0 - q.y; ss -= 0.3 * sat(cc * 0.4); }
    sh *= max(ss, 0.05);
  } else if (h.dens > 0.3) ao = 0.35;
  vec2 cs = p.xz + SD.xz / SD.y * (1700.0 - p.y); sh *= mix(0.22, 1.0, smoothstep(0.62, 0.50, vol(vec3(cs / 9000.0, 0.45)).x)); // drifting cloud shadows
  float nl = sat(dot(n, SD)); lit = SUN * nl * sh + SKY * (0.35 + 0.65 * n.y) * sky * ao + vec3(0.05, 0.05, 0.03) * sky * ao;
  return alb * lit;
}
vec3 skyView(vec3 ro, vec3 rd, int steps) {
  vec3 c = skyLight(rd, SD, 0.9, 1.0) * vec3(0.92, 0.98, 1.12); float d; vec4 k = cloudMarch(ro, rd, 1500.0, 3000.0, 60000.0, steps, SD, SUN * 2.3, vec3(0.52, 0.58, 0.68), vec3(0.36, 0.41, 0.49), 420.0, d);
  float f = exp(-d * 2.6e-5); return mix(c, c * k.a + k.rgb, f);
}
Plant shore(vec3 ro, vec3 rd) { // spruces on the near bank, their feet are below the frame
  Plant b; b.t = -1.0;
  for (int i = 0; i < 7; i++) {
    vec4 h = hash4(vec2(i, 5)); float z = 26.0 + 5.0 * float(i) + 4.0 * h.x, x = -z * 0.46 - (h.y - 0.25) * 9.0; plant(ro, rd, vec3(300.0 + x, 1.5 + 2.0 * h.z, Z0 + z), 11.0 + 9.0 * h.z, SPRUCE + i % 3, h.w < 0.5 ? 1.0 : -1.0, SD, b);
  }
  return b;
}
vec3 shoreLit(Plant b) {
  vec3 l = cardLight(b.c, b.l, SUN * 1.5, SKY * 1.1, vec3(0.06)); return l * mix(srgb(70., 90., 48.), srgb(120., 104., 88.), b.c.b.y) * (0.75 + 0.5 * b.c.b.z);
}
vec3 world(vec3 ro, vec3 rd, int steps) { Hit h = march(ro, rd, 17000.0); return h.t > 0.0 ? air(land(ro, rd, h), h.t, rd) : skyView(ro, rd, steps); }

vec3 render(vec2 p) {
  vec3 ro = vec3(300, 16, Z0), rd = camRay(p, ro, vec3(300, 80, -6000), 0.37, 0.0); gEye = ro; gPix = 0.74 / uRes.y;
  Plant b = shore(ro, rd); if (b.t > 0.0) return shoreLit(b);
  if (rd.y < 0.0) {
    float t = -ro.y / rd.y; vec3 q = ro + rd * t; Hit h = march(ro, rd, t);
    if (h.t < 0.0) {
      vec2 s = (rippleSlope(q.xz, t, 6.0, 5) * 0.0035 + gauss2() * 0.0022) * mix(1.0, 0.35, smoothstep(500.0, 4000.0, t)); vec3 n = normalize(vec3(-s.x, 1, -s.y)), r = reflect(rd, n); r.y = abs(r.y);
      float F = fresnel(dot(-rd, n), 0.02); Hit g = march(q + vec3(0, 0.05, 0), r, 17000.0); vec3 c = g.t > 0.0 ? air(land(q, r, g), g.t, r) : r.y < 0.035 ? HAZE * 0.45 : skyView(q, r, 40);
      return air(c * F + vec3(0.012, 0.026, 0.028) * (1.0 - F), t, rd);
    }
    return air(land(ro, rd, h), h.t, rd);
  }
  return world(ro, rd, 56);
}
