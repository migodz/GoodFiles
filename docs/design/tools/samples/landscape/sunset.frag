// Wide lake twenty minutes after sunset: a red band on the horizon, teal sky, thin torn cloud, still water.
const vec3 SD = normalize(vec3(-0.10, 0.02, 1.0)); const float EYE = 3.2;

vec3 heaven(vec3 rd) {
  float y = max(rd.y, 0.0), s = pow(sat(dot(normalize(vec3(rd.x, 0, rd.z)), normalize(vec3(SD.x, 0, SD.z)))), 9.0);
  vec3 c = mix(srgb(246., 82., 48.), srgb(250., 142., 88.), smoothstep(0.004, 0.045, y)) * 1.1; c = mix(c, srgb(222., 190., 160.), smoothstep(0.02, 0.085, y)); c = mix(c, srgb(118., 168., 178.), smoothstep(0.06, 0.17, y)); c = mix(c, srgb(38., 112., 142.), smoothstep(0.13, 0.33, y)); c = mix(c, srgb(12., 66., 96.), smoothstep(0.28, 0.62, y));
  c *= mix(0.62, 1.12, s) ; c = mix(c, c * vec3(0.86, 0.80, 0.95), (1.0 - s) * smoothstep(0.12, 0.0, y));
  vec2 q = rot(-0.18) * (rd.xz / (y + 0.045)); float w = fbm(q * vec2(0.10, 0.22) + 3.0, 4), f = fbm(q * vec2(0.28, 1.05) + 1.4 * w, 7, 0.55), r = fbm(q * vec2(1.6, 2.6) + 2.0 * w + 7.0, 4); // streaks, then ripples inside them
  float m = smoothstep(-0.02, 0.34, f + 0.9 * w - 0.02 + 0.30 * smoothstep(0.1, 0.9, rd.x / rd.z + 0.3) - 0.18 * smoothstep(0.2, 0.45, y)) * (0.55 + 0.45 * smoothstep(-0.25, 0.2, r)) * smoothstep(0.004, 0.03, y);
  vec3 cloud = mix(srgb(214., 92., 72.), srgb(66., 74., 98.), smoothstep(0.02, 0.15, y)); cloud = mix(cloud, srgb(38., 70., 96.), smoothstep(0.15, 0.4, y)) * mix(0.75, 1.1, s); return mix(c, cloud, 0.80 * m);
}
vec4 shore(vec3 ro, vec3 rd) { // far hills, then wooded headlands on both sides; w = 1 where something is hit
  float az = rd.x / rd.z, el = (ro.y + rd.y / rd.z * 3000.0) ; vec3 glow = srgb(150., 70., 60.);
  Plant b; b.t = -1.0; float x1 = az * 420.0, x2 = az * 900.0; vec3 dim = srgb(62., 76., 92.) * 0.5;
  float head = 15.0 * smoothstep(150.0, 300.0, x1) - 3.0, left = 26.0 * smoothstep(-260.0, -620.0, x2) + 1.0 * smoothstep(260.0, -300.0, x2) - 1.0;
  if (x1 > 142.0) for (int i = 0; i < 3; i++) treeRow(ro, rd, 420.0 + 9.0 * float(i), head * (0.6 + 0.3 * float(i)), vec4(5.5, 11.0, 0.5, 0.35), 3.0 + float(i), SD, b);
  if (x2 < 330.0) for (int i = 0; i < 3; i++) treeRow(ro, rd, 900.0 + 14.0 * float(i), left * (0.6 + 0.3 * float(i)), vec4(7.0, 13.0, 0.5, 0.4), 13.0 + float(i), SD, b);
  if (b.t > 0.0) { vec3 l = cardLight(b.c, b.l, vec3(1.0, 0.35, 0.2) * 0.10, dim, vec3(0)); vec3 c = l * srgb(58., 62., 50.); return vec4(mix(c, vec3(0.035, 0.038, 0.055), b.t > 700.0 ? 0.45 : 0.1), 1); }
  if ((x1 > 150.0 && ro.y + rd.y / rd.z * 420.0 < head * 0.75) || (x2 < 300.0 && ro.y + rd.y / rd.z * 900.0 < left * 0.75)) return vec4(vec3(0.006, 0.007, 0.010), 1);
  float h2 = 84.0 + 80.0 * fbm(vec2(az * 2.6 + 1.0, 4.0), 4) + 4.0 * fbm(vec2(az * 60.0, 9.0), 3) - 34.0 * smoothstep(0.5, 0.0, abs(az + 0.1)); if (el < h2) return vec4(mix(srgb(52., 44., 58.), srgb(104., 58., 58.), 0.55 * smoothstep(0.7, 0.0, abs(az + 0.1))) * 0.8, 1);
  return vec4(0);
}
vec3 world(vec3 ro, vec3 rd) { vec4 s = shore(ro, rd); return s.w > 0.5 ? s.rgb : heaven(rd); }
vec3 render(vec2 p) {
  vec3 ro = vec3(0, EYE, 0), rd = camRay(p, ro, vec3(0, EYE + 18.0, 1000), 0.34, 0.0); gEye = ro; gPix = 0.68 / uRes.y;
  if (rd.y > -0.0004) return world(ro, rd); float t = -ro.y / rd.y; vec2 q = (ro + rd * t).xz; if (q.y > 890.0) return world(ro, normalize(vec3(rd.x, -0.0008, rd.z)));
  float wind = smoothstep(0.0, 0.45, fbm(q * vec2(0.0045, 0.022) + 4.0, 4) + 0.08); vec2 s = rippleSlope(q, t, 3.5, 5) * mix(0.0035, 0.013, wind) + gauss2() * mix(0.0016, 0.012, wind); s *= mix(1.0, 0.25, smoothstep(120.0, 600.0, t)); vec3 n = normalize(vec3(-s.x, 1, -s.y)), r = reflect(rd, n); r.y = abs(r.y);
  float F = fresnel(dot(-rd, n), 0.02); return world(vec3(q.x, 0.02, q.y), r) * mix(F, 1.0, 0.28) * 0.92 + srgb(18., 40., 52.) * 0.5 * (1.0 - F);
}
