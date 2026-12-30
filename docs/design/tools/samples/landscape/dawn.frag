// Mountain ranges fading into sunrise haze, seen from a dark rocky ridge.
#define GROUND 3000.0
const vec3 SD = normalize(vec3(0.42, 0.045, 1.0)), EYE = vec3(-1500, 1750, -25200);

float relief(vec2 p, vec4 T, float t) { return 60.0 * (ridged(p * 0.0022, 5) - 0.5); }
vec3 heaven(vec3 rd) {
  float y = max(rd.y, 0.0), s = pow(sat(dot(normalize(vec3(rd.x, 0.0, rd.z)), normalize(vec3(SD.x, 0.0, SD.z)))), 6.0);
  vec3 c = mix(srgb(255., 160., 112.), srgb(255., 196., 146.), smoothstep(0.0, 0.09, y)); c = mix(c, srgb(236., 212., 178.), smoothstep(0.07, 0.19, y)); c = mix(c, srgb(128., 172., 194.), smoothstep(0.15, 0.40, y)); c *= 1.5;
  c = mix(c * vec3(0.92, 0.80, 0.86), c * vec3(1.15, 1.08, 0.95), s);
  // high thin cloud, combed by the wind and lit from below
  vec2 q = rd.xz / (y + 0.05); q = rot(0.35) * q; float w = fbm(q * vec2(0.35, 1.4) + 3.0, 4), f = fbm(q * vec2(0.8, 4.2) + vec2(1.6 * w, 2.0 * w) + 11.0, 6, 0.55), m = smoothstep(-0.05, 0.45, f + 0.7 * w + 0.12) * smoothstep(0.05, 0.16, y) * smoothstep(0.75, 0.3, y);
  c = mix(c, mix(srgb(255., 214., 160.), srgb(236., 206., 190.), smoothstep(0.12, 0.35, y)) * 1.05, 0.8 * m);
  float mu = dot(rd, SD); return c + vec3(1.0, 0.62, 0.28) * (0.30 * pow(sat(mu), 40.0) + 0.9 * pow(sat(mu), 700.0));
}
vec3 haze(vec3 c, vec3 ro, vec3 rd, float t) { // dense in the valleys, rose near the viewer, golden towards the light
  float H = 300.0, y0 = ro.y, dy = rd.y * t, od = exp(-y0 / H) * (abs(dy) < 1.0 ? 1.0 : (1.0 - exp(-dy / H)) * H / dy) * t; float a = od * 0.013 + t * 2.0e-5;
  float k = 1.0 - exp(-a), f = smoothstep(4000.0, 34000.0, t), s = pow(sat(dot(rd, SD)), 5.0); vec3 near = srgb(168., 136., 154.), mid = srgb(246., 158., 138.), far = srgb(255., 182., 126.);
  vec3 h = mix(mix(near, mid, smoothstep(0.0, 0.5, f)), far, smoothstep(0.35, 1.0, f)) * (0.92 + 0.35 * s); return mix(c, h, k);
}
// near ridge in metres around the camera
float crest(float x) { return -17.0 - 0.20 * x + 14.0 * fbm(vec2(x * 0.03, 3.0), 6, 0.55) - 16.0 * smoothstep(-20.0, 30.0, x) + 13.0 * exp(-pow((x - 44.0) / 24.0, 2.0)) + 26.0 * smoothstep(-20.0, -90.0, x); }
float ridgeTop(vec2 p) { float d = p.y - 78.0 - 10.0 * fbm(vec2(p.x * 0.03, 8.0), 3); float h = crest(p.x) - (d < 0.0 ? 0.62 : 0.9) * abs(d); return h + 4.0 * (ridged(p * 0.045, 4) - 0.5) + 0.35 * fbm(p * 0.6, 4); }
vec3 render(vec2 p) {
  vec3 rd = camRay(p, vec3(0), vec3(0, -34, 1000), 0.30, 0.0); gEye = EYE; gPix = 0.6 / uRes.y;
  float t = 22.0, pt = t; bool hit = false; // near ridge
  for (int i = 0; i < 220 && t < 190.0; i++) { vec3 q = rd * t; float d = q.y - ridgeTop(q.xz); if (d < 0.0) { for (int k = 0; k < 6; k++) { float m = 0.5 * (pt + t); q = rd * m; if (q.y - ridgeTop(q.xz) < 0.0) t = m; else pt = m; } hit = true; break; } pt = t; t += max(d * 0.35, 0.05); }
  Plant b; b.t = -1.0; gEye = vec3(0); // conifers on the near ridge, denser away from the rocky top on the left
  for (int k = 0; k < 17; k++) { float z = 34.0 + 3.3 * float(k), cx = floor(rd.x / rd.z * z / 2.9); if (hit && z > t * rd.z + 6.0) break;
    for (int i = -1; i <= 1; i++) { vec2 c = vec2(cx + float(i), float(k) + 70.0); vec4 h = hash4(c); vec2 q = vec2((c.x + 0.5 + 0.8 * (h.x - 0.5)) * 2.9, z + 2.6 * h.y); if (h.z > 0.30 + 0.9 * fbm(q * 0.05 + 6.0, 3) + 0.35 * smoothstep(-45.0, 5.0, q.x)) continue; float g = ridgeTop(q); plant(vec3(0), rd, vec3(q.x, g - 0.25, q.y), 2.6 + 4.6 * h.w * h.w + 1.6 * h.x, int(h.y * 2.99), h.x < 0.5 ? 1.0 : -1.0, SD, b); } }
  if (b.t > 0.0 && (!hit || b.t < t)) { vec3 l = cardLight(b.c, b.l, vec3(1.0, 0.52, 0.30) * 0.9, srgb(170., 150., 165.) * 0.40, vec3(0)); return mix(l * srgb(58., 58., 50.), srgb(168., 136., 154.), 0.05 + 0.0006 * b.t); }
  if (hit) {
    vec2 q = (rd * t).xz; float e = 0.06, h = ridgeTop(q); vec3 n = normalize(vec3(h - ridgeTop(q + vec2(e, 0)), e, h - ridgeTop(q + vec2(0, e)))); float v = fbm(q * 1.6, 5), g = vn(q * 9.0);
    vec3 c = mix(srgb(70., 58., 60.), srgb(112., 96., 92.), sat(0.5 + 1.8 * v)) * (0.6 + 0.8 * g); vec3 l = srgb(150., 128., 140.) * 0.5 * (0.35 + 0.65 * n.y) + vec3(1.0, 0.55, 0.32) * 0.9 * sat(dot(n, normalize(SD + vec3(0, 0.05, 0)))) + vec3(0.30, 0.20, 0.22) * 0.35 * sat(-n.z);
    return mix(c * l * 0.7, srgb(168., 136., 154.), 0.05 + 0.0006 * t);
  }
  gEye = EYE; vec4 T; t = castLand(EYE, rd, 1500.0, 50000.0, T); vec3 sky = heaven(rd); if (t < 0.0) return sky;
  vec3 q = EYE + rd * t, n = groundNormal(q.xz, T, t, 30.0, 0.8); float w = sat(0.5 + fbm(q.xz * 0.006, 4)); vec3 c = mix(srgb(52., 44., 50.), srgb(78., 66., 66.), w) * (srgb(170., 140., 150.) * 0.5 * T.z * (0.5 + 0.5 * n.y) + vec3(1.0, 0.5, 0.26) * 0.3 * sat(dot(n, SD)));
  return mix(haze(c, EYE, rd, t), sky, smoothstep(22000.0, 50000.0, t) * 0.85);
}
