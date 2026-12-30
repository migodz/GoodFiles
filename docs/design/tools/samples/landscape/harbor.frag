// Quiet bay at dusk: pink and violet sky, dark trees along the shore, moored sailing boats and their reflections.
const vec3 SD = normalize(vec3(0.42, 0.03, 1.0)); const float EYE = 2.6;

vec3 heaven(vec3 rd) {
  float y = max(rd.y, 0.0), s = pow(sat(dot(normalize(vec3(rd.x, 0, rd.z)), normalize(vec3(SD.x, 0, SD.z)))), 7.0);
  vec3 a = mix(srgb(255., 170., 128.), srgb(248., 196., 176.), smoothstep(0.0, 0.10, y)), b = mix(srgb(226., 160., 178.), srgb(204., 172., 206.), smoothstep(0.0, 0.14, y)); vec3 c = mix(b, a * 1.12, s); c = mix(c, srgb(160., 172., 218.), smoothstep(0.10, 0.30, y)); c = mix(c, srgb(92., 124., 186.), smoothstep(0.26, 0.60, y));
  vec2 q = rot(0.32) * (rd.xz / (y + 0.10)); float w = fbm(q * vec2(0.22, 0.4) + 1.0, 4), f = fbm(q * vec2(0.32, 1.2) + 1.6 * w + 4.0, 7, 0.54), m = smoothstep(-0.10, 0.45, f + 0.7 * w + 0.02) * smoothstep(0.01, 0.09, y) * smoothstep(0.7, 0.25, y);
  vec3 cl = mix(srgb(246., 150., 160.), srgb(214., 156., 196.), smoothstep(0.06, 0.32, y)); cl = mix(cl, srgb(255., 176., 136.) * 1.1, s * smoothstep(0.25, 0.0, y)); return mix(c, cl, 0.70 * m) * 0.92;
}
float box(vec2 p, vec2 a, vec2 b) { vec2 d = max(a - p, p - b); return max(d.x, d.y); }
float seg(vec2 p, vec2 a, vec2 b) { vec2 e = b - a; return length(p - a - e * sat(dot(p - a, e) / dot(e, e))); }
// Side view of a sloop, metres, bow to the right, waterline at y = 0. rgb and coverage.
vec4 sloop(vec2 p, float ketch) {
  float sheer = 0.95 + 0.030 * (p.x - 0.5) * (p.x - 0.5) * 0.5, bow = 5.4 + 0.55 * p.y, stern = -4.7 - 0.35 * p.y; vec3 sky = vec3(0.55, 0.45, 0.52), lit = vec3(1.0, 0.62, 0.45);
  vec4 c = vec4(0); if (p.y > -0.1 && p.y < sheer && p.x < bow && p.x > stern) { float r = p.y / sheer; vec3 a = srgb(226., 226., 224.); if (r < 0.16) a = srgb(54., 62., 84.); if (r > 0.86 && r < 0.93) a = srgb(60., 74., 104.); c = vec4(a * (sky * (0.42 + 0.35 * r) + lit * 0.10 * sat(p.x * 0.12 + 0.4)), 1); }
  float cab = 1.62 - 0.05 * (p.x - 0.2) * (p.x - 0.2); if (p.y >= sheer - 0.02 && p.y < cab && p.x > -2.5 && p.x < 2.7 - 0.8 * (p.y - 0.95)) { vec3 a = srgb(214., 210., 204.); if (p.y > 1.13 && p.y < 1.36 && fract(p.x * 0.72 + 0.15) < 0.62) a = srgb(32., 34., 44.); c = vec4(a * (sky * 0.6 + lit * 0.08), 1); }
  if (box(p, vec2(-4.0, 1.0), vec2(-2.5, 1.9)) < 0.0 && p.y < 1.9 - 0.22 * abs(p.x + 3.2)) c = vec4(srgb(52., 66., 92.) * sky * 0.6, 1); // spray hood
  float mast = max(abs(p.x - 0.9) - 0.075, box(p, vec2(0.0, 1.2), vec2(2.0, 13.6))); if (mast < 0.0) c = vec4(srgb(206., 204., 204.) * (sky * 0.55 + lit * 0.22 * step(0.9, p.x)), 1);
  if (seg(p, vec2(0.8, 2.25), vec2(-3.6, 2.1)) < 0.19 + 0.05 * sin(p.x * 5.0)) c = vec4(srgb(58., 72., 104.) * (sky * 0.55 + lit * 0.05), 1); // furled mainsail
  float w = min(seg(p, vec2(0.9, 13.5), vec2(5.6, 1.15)), seg(p, vec2(0.9, 13.5), vec2(-4.7, 1.1))), sp = min(seg(p, vec2(0.25, 8.0), vec2(1.55, 8.0)), min(seg(p, vec2(0.25, 8.0), vec2(0.55, 1.1)), seg(p, vec2(1.55, 8.0), vec2(1.25, 1.1)))); if (w < 0.022 || sp < 0.022) c = vec4(srgb(92., 88., 98.) * 0.5, 1);
  if (seg(p, vec2(1.55, 11.9), vec2(5.55, 1.5)) < 0.055) c = vec4(srgb(196., 196., 200.) * sky * 0.6, 1); // furled jib
  if (ketch > 0.5) { if (max(abs(p.x + 3.4) - 0.06, box(p, vec2(-4.4, 1.2), vec2(-2.4, 9.4))) < 0.0) c = vec4(srgb(206., 204., 204.) * sky * 0.6, 1); if (seg(p, vec2(-3.4, 9.3), vec2(-5.4, 1.2)) < 0.02) c = vec4(srgb(92., 88., 98.) * 0.5, 1); }
  float rail = min(min(seg(p, vec2(-4.8, 1.75), vec2(-2.8, 1.72)), seg(p, vec2(3.2, 1.78), vec2(5.6, 1.85))), min(abs(fract(p.x * 0.55) - 0.5) / 0.55 + step(0.8, abs(p.y - 1.4) * 2.0), 9.0)); if (rail < 0.022 && abs(p.x) < 5.3 && p.y > 0.9) c = vec4(srgb(150., 146., 152.) * 0.6, 1);
  return c;
}
const int NB = 5;
const vec4 AT[NB] = vec4[NB](vec4(14.5, 66.0, 1.0, 1.0), vec4(-34.0, 142.0, -0.95, 0.0), vec4(-62.0, 190.0, 1.0, 0.0), vec4(52.0, 205.0, 0.9, 0.0), vec4(-6.0, 238.0, -0.9, 1.0)); // x, distance, length and heading, ketch
vec4 boats(vec3 ro, vec3 rd) { for (int i = 0; i < NB; i++) { float t = (AT[i].y - ro.z) / rd.z; vec2 q = vec2(ro.x + rd.x * t - AT[i].x, ro.y + rd.y * t); if (t < 0.0 || abs(q.x) > 7.0 || q.y > 14.5 || q.y < -0.05) continue; q.x -= 0.012 * q.y * float(i % 3 - 1); vec4 c = sloop(q / vec2(AT[i].z, abs(AT[i].z)), AT[i].w); if (c.w > 0.0) return vec4(mix(c.rgb, srgb(150., 122., 142.) * 0.5, smoothstep(60.0, 500.0, AT[i].y)), 1); } return vec4(0); }
vec3 world(vec3 ro, vec3 rd) {
  vec4 k = boats(ro, rd); if (k.w > 0.0) return k.rgb; Plant b; b.t = -1.0; float az = rd.x / rd.z, x = ro.x + az * (330.0 - ro.z), foot = 1.2 + 5.0 * smoothstep(40.0, 190.0, x) + 3.0 * smoothstep(-90.0, -260.0, x);
  for (int i = 0; i < 4; i++) treeRow(ro, rd, 330.0 + 8.0 * float(i), foot * (0.5 + 0.45 * float(i)), vec4(4.6, 8.5 + 1.2 * float(i), 0.55, 0.30), 23.0 + float(i), SD, b);
  float yy = ro.y + rd.y / rd.z * (330.0 - ro.z); vec3 sky = vec3(0.42, 0.34, 0.42);
  if (b.t > 0.0) { vec3 l = cardLight(b.c, b.l, vec3(1.0, 0.5, 0.36) * 0.28, sky * 0.55, vec3(0)); return mix(l * mix(srgb(60., 66., 44.), srgb(96., 80., 74.), b.c.b.y) * (0.7 + 0.6 * b.c.b.z), srgb(120., 92., 112.) * 0.5, 0.10); }
  // houses among the trees, lamps on the quay
  vec2 hc = vec2(floor(x / 13.0), 3.0); vec4 h = hash4(hc); float hx = x - (hc.x + 0.5) * 13.0; if (b.t < 0.0 && h.x < 0.45 && x < 120.0 && yy > 0.0 && abs(hx) < 3.2 + 1.5 * h.y) { float ht = foot * 0.6 + 6.4 + 4.2 * h.z, roof = ht + 1.9 * (1.0 - abs(hx) / (3.5 + 1.5 * h.y)); if (yy < ht) { vec2 w = fract(vec2(hx * 0.55 + 0.5, yy * 0.42)); bool pane = w.x > 0.32 && w.x < 0.68 && w.y > 0.3 && w.y < 0.72; return pane && hash(vec2(floor(hx * 0.55 + 0.5), hc.x)) > 0.55 ? srgb(255., 206., 140.) * 0.9 : mix(srgb(150., 138., 134.), srgb(96., 88., 92.), h.w) * sky * 0.55; } if (yy < roof) return srgb(92., 70., 70.) * sky * 0.5; }
  float lamp = min(length(vec2(mod(x + 7.0, 47.0) - 23.0, yy - 3.4)), length(vec2(mod(x, 71.0) - 30.0, yy - 2.6))); if (lamp < 0.22) return srgb(255., 214., 150.) * 2.2;
  if (yy < foot * 0.6 + 1.0 && yy > -1.0) return yy < 1.1 ? srgb(96., 90., 92.) * sky * (0.35 + 0.3 * vn(vec2(x * 0.6, yy * 3.0))) : vec3(0.012, 0.012, 0.012);
  float h2 = 40.0 + 34.0 * fbm(vec2(az * 2.2 + 3.0, 2.0), 3) + 6.0 * fbm(vec2(az * 50.0, 5.0), 3), e2 = ro.y + rd.y / rd.z * 1500.0; if (e2 < h2) return mix(srgb(104., 92., 122.), srgb(176., 116., 122.), sat(az + 0.2)) * 0.75; return heaven(rd);
}
vec3 render(vec2 p) {
  vec3 ro = vec3(0, EYE, 0), rd = camRay(p, ro, vec3(0, EYE - 4.0, 1000), 0.235, 0.0); gEye = ro; gPix = 0.47 / uRes.y;
  if (rd.y > -0.0004) return world(ro, rd); float t = -ro.y / rd.y; vec2 q = (ro + rd * t).xz; if (q.y > 328.0) return world(ro, rd); vec4 k = boats(ro, rd); if (k.w > 0.0) return k.rgb;
  float wind = smoothstep(0.05, 0.5, fbm(q * vec2(0.012, 0.05) + 2.0, 4) + 0.05); vec2 s = rippleSlope(q, t, 1.6, 5) * mix(0.004, 0.011, wind) + gauss2() * mix(0.0016, 0.008, wind); vec3 n = normalize(vec3(-s.x, 1, -s.y)), r = reflect(rd, n); r.y = abs(r.y);
  float F = fresnel(dot(-rd, n), 0.02); return world(vec3(q.x, 0.01, q.y), r) * mix(F, 1.0, 0.30) * 0.90 + srgb(40., 46., 70.) * 0.4 * (1.0 - F);
}
