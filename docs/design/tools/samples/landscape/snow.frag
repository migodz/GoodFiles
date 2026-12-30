// Broken summit with old snow under a heavy, towering cloud cover.
#define CLOUDS
#define GROUND 2700.0
const vec3 SD = normalize(vec3(-0.66, 0.62, -0.42)), SUN = vec3(1.0, 0.93, 0.84) * 1.05, SKY = vec3(0.24, 0.27, 0.33), HAZE = vec3(0.42, 0.45, 0.52);

float relief(vec2 p, vec4 T, float t) { float hi = smoothstep(350.0, 1000.0, T.x); return mix(9.0, 44.0, hi) * (ridged(p * mix(0.010, 0.0065, step(0.5, hi)), 6) - 0.5) + 5.0 * (0.4 + 0.6 * hi) * (ridged(p * 0.045, 5) - 0.5); }
float cloudMap(vec3 p, int detail) {
  float h = (p.y - 1500.0) / 2600.0; if (h < 0.0 || h > 1.0) return 0.0; float m = vol(vec3(p.xz / 11000.0 + vec2(0.27, 0.55), 0.35)).x * 0.7 + vol(vec3(p.xz / 3900.0, 0.1)).x * 0.5;
  float c = (m - 0.52) * 3.6 - h * 0.75; if (c < -0.7) return 0.0; c += (vol(p / 2700.0).y - 0.44) * 1.5; if (detail > 0) c += (vol(p / 700.0).y - 0.45) * 0.55 + (vol(p / 220.0).z - 0.45) * 0.22; return sat(c * 2.2) * smoothstep(0.0, 0.05, h) * smoothstep(2200.0, 5200.0, p.z) * 0.016;
}
vec3 air(vec3 c, float t) { vec3 k = exp(-t * vec3(3.0e-5, 3.8e-5, 5.0e-5) * 1.0); return c * k + HAZE * (1.0 - k); }
vec3 render(vec2 p) {
  vec3 ro = vec3(-250, 620, -4300), rd = camRay(p, ro, ro + vec3(20, 128, 1000), 0.285, 0.0); gEye = ro; gPix = 0.6 / uRes.y; vec4 T; float t = castLand(ro, rd, 200.0, terrExit(ro, rd), T);
  if (t > 0.0) {
    vec3 q = ro + rd * t, N = terrNormal(q.xz, 7.0), n = groundNormal(q.xz, T, t, 7.0, 1.2), W = terrNormal(q.xz, 36.0); float slope = length(N.xz) / N.y, ns = length(n.xz) / n.y, ws = length(W.xz) / W.y, a = fbm(q.xz * 0.005, 4), b = fbm(q.xz * 0.035, 4);
    float sh = terrShadow(q + vec3(0, 7, 0), SD, 0.05, 4000.0); vec2 cs = q.xz + SD.xz / SD.y * (2400.0 - q.y); sh *= mix(0.25, 1.0, smoothstep(0.60, 0.48, vol(vec3(cs / 7000.0, 0.62)).x));
    float st = fbm(vec3(q.x * 0.005, (q.y + 0.35 * q.x) * 0.018, q.z * 0.005), 5); vec3 rock = mix(srgb(138., 128., 114.), srgb(86., 80., 74.), sat(0.5 + 1.4 * st)) * (0.72 + 0.6 * vn(q.xz * 0.12));
    vec3 scree = mix(srgb(126., 106., 86.), srgb(98., 82., 68.), sat(0.5 + 1.5 * b)), heath = mix(srgb(112., 94., 66.), srgb(84., 78., 54.), sat(0.5 + 1.8 * a)) * (0.7 + 0.6 * vn(q.xz * 0.06));
    vec3 alb = mix(mix(heath, scree, smoothstep(520.0, 1000.0, q.y + 400.0 * a)), rock, smoothstep(0.62, 0.95, slope + 0.6 * b + (q.y - 900.0) / 1800.0));
    float sn = smoothstep(-0.06, 0.06, (q.y - 1120.0) / 900.0 + 0.9 * a + 0.35 * b + 0.10 * (T.y - 4.0) + 0.95 * (0.90 - 0.40 * ws - 0.22 * slope - 0.16 * ns) + 0.52) * smoothstep(620.0, 900.0, q.y + 300.0 * a); alb = mix(alb, vec3(0.80, 0.82, 0.85), sn);
    float ao = T.z * T.z; vec3 c = alb * (SUN * 1.5 * sat(dot(n, SD)) * sh + SKY * ao * (0.45 + 0.55 * n.y) + 0.045 * ao); return air(c, t);
  }
  vec3 sky = mix(srgb(206., 204., 204.), srgb(150., 164., 184.), smoothstep(0.0, 0.35, rd.y)) * 0.9; float d; vec4 k = cloudMarch(ro, rd, 1500.0, 4100.0, 26000.0, 64, SD, SUN * 1.05, vec3(0.20, 0.215, 0.25), vec3(0.075, 0.083, 0.105), 1100.0, d);
  return mix(HAZE * 1.35, sky * k.a + k.rgb, exp(-d * 0.9e-5));
}
