// Surf on a flat beach, the sun breaks through a storm cloud and throws rays over a green sea.
const vec3 SD = normalize(vec3(0.16, 0.40, 1.0)); const float EYE = 4.6;

float puff(vec2 q) { return 0.62 * vol(vec3(q * 0.10, 0.37)).y + 0.38 * vol(vec3(q * 0.27, 0.71)).y; }
vec3 heaven(vec3 rd, bool rays) {
  float y = max(rd.y, 0.0), mu = sat(dot(rd, SD)); vec2 q = rot(0.25) * (rd.xz / (y + 0.20)) * vec2(1.25, 1.5);
  float w = fbm(q * 0.55 + 4.0, 4), a = 0.62 * fbm(q * vec2(1.0, 1.35) + 0.5 * w + 1.7, 8, 0.54) + 1.05 * (puff(q) - 0.42); vec2 g = (q - rot(0.25) * (SD.xz / (SD.y + 0.20)) * vec2(1.25, 1.5)); vec2 k = 0.10 * normalize(g + 1e-3); float b = 0.62 * fbm(q * vec2(1.0, 1.35) + 0.5 * w + 1.7 - k, 6, 0.54) + 1.05 * (puff(q - k) - 0.42);
  float near = exp(-dot(g, g) * 3.6) * sat(0.75 + 1.9 * b + 1.2 * w), wide = exp(-dot(g, g) * 0.9), dens = smoothstep(-0.30, 0.22, a + 0.35 * w + 0.20 - 0.30 * near), rim = sat(0.45 + 3.2 * (a - b)); // rim: edge that faces the sun
  vec3 dark = mix(srgb(84., 98., 102.), srgb(168., 176., 174.), rim * 0.6 + 0.35 * sat(1.0 - dens)), glow = srgb(255., 246., 222.);
  dark *= 0.62 + 0.55 * wide; vec3 c = mix(glow * (0.42 + 0.3 * wide + 1.1 * near), dark, dens); c += glow * near * (1.0 - dens) * 0.6 + glow * (0.30 * near + 0.10 * wide) * rim * dens; c += glow * (0.10 * pow(mu, 8.0));
  c = mix(c, srgb(58., 78., 84.), 0.80 * smoothstep(0.17, 0.0, y) * (1.0 - 0.35 * pow(mu, 3.0))); // rain-dark band over the horizon
  if (rays) { float el = asin(rd.y), az = atan(rd.x, rd.z); vec2 d = vec2(az - atan(SD.x, SD.z), el - asin(SD.y)); float th = atan(d.x, -d.y), r = length(d); float s = smoothstep(0.28, 0.85, 0.66 * vn(vec2(th * 4.0 + 1.3, 1.0)) + 0.26 * vn(vec2(th * 11.0, 4.0)) + 0.08 * vn(vec2(th * 31.0, 9.0))); c += glow * 0.27 * s * smoothstep(1.5, 0.1, abs(th)) * smoothstep(0.0, 0.22, r) * smoothstep(0.62, 0.14, r); }
  return c;
}
float edge(float x, float k) { return 11.0 * fbm(vec2(x * 0.022, k), 3) + 1.0 * fbm(vec2(x * 0.16, k + 5.0), 3); }
vec4 wave(vec2 p, float z, float high, float k) { // height, distance to the crest line, amount broken, height factor
  float d = p.y - z - 0.24 * p.x - edge(p.x, k), m = 0.35 + 0.85 * smoothstep(0.2, 0.7, vn(vec2(p.x * 0.028 + 3.0 * k, k))), w = d < 0.0 ? 0.75 : 3.4; return vec4(high * m * exp(-d * d / (w * w)), d, smoothstep(0.30, 0.55, vn(vec2(p.x * 0.035 + 9.0 * k, 2.0)) + 0.1), m);
}
float level(vec2 p) {
  float out_ = smoothstep(30.0, 85.0, p.y), h = out_ * sea(p, 7.0, 0.55, 6) + (1.0 - out_) * 0.012 * fbm(p * vec2(0.8, 1.6), 3); vec4 a = wave(p, 47.0, 0.62, 1.0), b = wave(p, 72.0, 0.80, 2.0), c = wave(p, 108.0, 0.75, 3.0), s = wave(p, 27.0, 0.11, 4.0); return h + a.x + b.x + c.x + s.x + 0.05 * (a.x + b.x) * fbm(vec3(p * 2.2, 1.0), 3);
}
float lace(vec2 p, float k) { // net of foam around holes of clear water, strands swell, thin out and break
  vec2 q = p * k + 1.1 * vec2(fbm(p * k * 0.8, 3), fbm(p * k * 0.8 + 7.0, 3)); vec4 c = cells(q); float w = 0.05 + 0.30 * smoothstep(-0.25, 0.5, fbm(p * k * 0.45 + 3.0, 3)); return smoothstep(w, 0.25 * w, c.y - c.x) * smoothstep(0.22, 0.55, vn(p * k * 1.9 + 5.0)) * (0.55 + 0.6 * vn(p * k * 9.0)); }
vec3 render(vec2 p) {
  vec3 ro = vec3(0, EYE, 0), rd = camRay(p, ro, vec3(0, EYE + 62.0, 1000), 0.40, 0.0); gEye = ro; gPix = 0.8 / uRes.y;
  float tp = rd.y < 0.0 ? (ro.y - 1.3) / -rd.y : 1e5, t = min(tp, 40.0), pt = t; bool hit = false;
  for (int i = 0; i < 170 && t < 260.0; i++) { vec3 q = ro + rd * t; if (q.y > 1.5 && rd.y > 0.0) break; float d = q.y - level(q.xz); if (d < 0.0) { for (int k = 0; k < 6; k++) { float m = 0.5 * (pt + t); q = ro + rd * m; if (q.y - level(q.xz) < 0.0) t = m; else pt = m; } hit = true; break; } pt = t; t += clamp(d * 2.2, 0.03 + 0.0015 * t, 6.0); }
  if (!hit) { if (rd.y > -0.0006) return heaven(rd, true); t = min(EYE / -rd.y, 6000.0); }
  vec2 q = (ro + rd * t).xz; float e = max(0.02, t * gPix * 1.2), h = level(q); vec3 n = normalize(vec3(h - level(q + vec2(e, 0)), e, h - level(q + vec2(0, e)))); vec2 j = gauss2() * mix(0.012, 0.13, smoothstep(12.0, 300.0, t)); n = normalize(n + vec3(j.x, 0, j.y));
  float deep = smoothstep(16.0, 95.0, q.y - 0.24 * q.x + 8.0 * fbm(q * 0.03, 3)); vec3 r = reflect(rd, n); r.y = abs(r.y) + 0.02; float F = min(fresnel(max(dot(-rd, n), 0.05), 0.02), 0.55);
  vec3 body = mix(srgb(134., 126., 94.) * (0.75 + 0.3 * vn(q * vec2(0.5, 1.6))), srgb(34., 108., 86.), deep) * mix(0.26, 0.75, deep); vec4 A = wave(q, 47.0, 0.62, 1.0), B2 = wave(q, 72.0, 0.80, 2.0), C = wave(q, 108.0, 0.75, 3.0), S = wave(q, 27.0, 0.11, 4.0);
  body *= 1.0 - 0.45 * smoothstep(0.2, 0.6, max(max(A.x, B2.x), C.x)); body += srgb(110., 160., 134.) * 0.10 * smoothstep(0.25, 0.7, max(max(A.x, B2.x), C.x)); // light through the crests
  float under = pow(sat(dot(normalize(vec3(rd.x, 0, rd.z)), normalize(vec3(SD.x, 0, SD.z)))), 40.0); // the break in the cloud mirrored in wet sand and glittering on the waves
  vec3 c = mix(body, heaven(normalize(r), false), F) + vec3(1.0, 0.96, 0.86) * under * (0.10 * (1.0 - deep) + 0.55 * deep * smoothstep(0.55, 0.9, vn(q * vec2(1.3, 0.35)) * 0.6 + 0.4 * rnd()));
  float churn = 0.0; for (int i = 0; i < 2; i++) { vec4 w = i == 0 ? A : B2; float n2 = fbm(q * vec2(0.6, 0.9), 4); churn = max(churn, w.z * smoothstep(0.35, -0.3, w.y + 0.9 * n2) * smoothstep(-4.2, -1.4, w.y + 2.2 * n2)); churn = max(churn, 0.75 * w.z * smoothstep(9.0, 0.0, w.y + 3.0 * n2) * smoothstep(0.0, 0.6, w.y + 0.6) * smoothstep(0.30, 0.65, vn(q * vec2(0.5, 1.4)))); }
  churn = max(churn, 0.8 * C.z * smoothstep(0.4, -0.2, C.y) * smoothstep(-2.0, -0.8, C.y + 0.8 * fbm(q * 0.6, 3)));
  churn = max(churn, 0.9 * smoothstep(0.45, 0.0, abs(S.y + 0.25 + 0.5 * fbm(q * 1.3, 3))) * (0.5 + 0.5 * vn(q * 3.0)));
  float drift = smoothstep(-0.15, 0.30, fbm(q * vec2(0.09, 0.22) + 2.0, 4)) * (1.0 - 0.6 * deep), net = max(max(lace(q * vec2(0.75, 1.0), 0.9), 0.8 * lace(q + 3.0, 2.3)), 0.5 * smoothstep(0.5, 0.8, vn(q * vec2(2.0, 4.0)))) * exp(-t * 0.012); float foam = sat(churn + 0.95 * drift * net + 0.25 * drift * smoothstep(20.0, 60.0, t));
  float near = 0.55 + 0.75 * pow(sat(dot(normalize(vec3(rd.x, 0, rd.z)), normalize(vec3(SD.x, 0, SD.z)))), 14.0); c = mix(c, vec3(0.78, 0.82, 0.79) * near * (0.55 + 0.6 * fbm(q * vec2(1.6, 2.6), 4) + 0.3 * vn(q * 6.0)) * (0.55 + 0.55 * n.y), foam);
  return mix(c, srgb(104., 122., 122.), 1.0 - exp(-t * 0.00035));
}
