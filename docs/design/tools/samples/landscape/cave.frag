// Looking out of a sandstone cave: dark layered walls frame a pale sky, sunlit cliff and boulders outside.
const vec3 SD = normalize(vec3(-0.34, 0.80, 0.42)), SUN = vec3(1.0, 0.90, 0.74) * 1.7, SKY = vec3(0.62, 0.62, 0.60); const vec3 EYE = vec3(0.0, 1.55, 0.0);

float strata(vec3 p, float k) { // ledges along gently dipping beds
  float n = fbm(p * vec3(0.35, 0.8, 0.35) * k, 4), l = (p.y + 0.10 * p.x - 0.06 * p.z) * 2.4 * k + 1.1 * n, i = floor(l), f = l - i, a = unit(hcell(ivec2(int(i), 5))), b = unit(hcell(ivec2(int(i) + 1, 5))); return (mix(a, b, smoothstep(0.65, 1.0, f)) - 0.5) + 1.3 * n;
}
float floorH(vec2 p) { return 0.10 * fbm(p * 0.5, 4) + 0.045 * fbm(p * 3.0, 3) + 0.10 * smoothstep(3.0, 14.0, p.y) + 0.28 * smoothstep(1.6, 4.0, abs(p.x + 0.2)) * smoothstep(14.0, 4.0, p.y) + 0.10 * max(p.y - 14.0, 0.0) * 0.5; }
const int NB = 9;
const vec4 B[NB] = vec4[NB](vec4(1.35, 0.55, 12.2, 1.20), vec4(-1.15, 0.30, 10.6, 0.72), vec4(2.75, 0.25, 9.6, 0.62), vec4(-2.6, 0.45, 13.5, 1.05), vec4(0.10, 0.12, 8.8, 0.36), vec4(-0.75, 0.02, 5.4, 0.20), vec4(1.55, 0.02, 6.1, 0.24), vec4(3.9, 0.5, 13.0, 1.1), vec4(0.45, 0.0, 4.1, 0.11));
float boulders(vec3 p, bool fine) { float d = 1e3; for (int i = 0; i < NB; i++) { vec3 q = (p - B[i].xyz) / B[i].w; float r = length(q) - 1.4; if (r > 0.3) { d = min(d, r * B[i].w); continue; } q.xz = rot(float(i) * 1.9 + 0.3) * q.xz; q *= vec3(1.0, 1.08, 1.0); float b = block(q, float(i) + 51.0, 0.22); if (b < 0.35) { b -= granite(q, float(i) + 3.0) + 0.05 * strata(q * 0.9 + float(i), 1.2); if (fine) b -= 0.035 * fbm(q * 9.0, 5); } d = min(d, b * B[i].w * 0.72); } return d; }
float shell(vec3 p, bool fine) { // the cave: rock around a winding opening that widens inwards; and the cliff to the right outside
  float z = p.z, mouth = smoothstep(9.0, 6.0, z); vec2 c = vec2(0.15 + 0.35 * sin(z * 0.45), 1.75 + 0.10 * z); vec2 q = p.xy - c; float a = atan(q.y, q.x);
  float R = 2.55 + 0.05 * z + 0.42 * vn(vec2(a * 1.6 + 7.0, z * 0.35)) + 0.55 * smoothstep(0.55, 1.0, sin(a * 1.0 + 0.9)) - 0.35 * smoothstep(0.75, 1.0, cos(a - 2.55)); float d = R - length(q * vec2(0.86, 1.0)); // positive inside the hollow
  float n = strata(p, 1.0); d += 0.34 * n + 0.10 * strata(p.zyx * 1.3, 2.3) + (fine ? 0.030 * fbm(p * 9.0, 4) : 0.0); d = max(d, z - 7.6 - 1.4 * fbm(p.xy * 0.45 + 3.0, 3)); // rock ends at the mouth
  return d;
}
float cliff(vec3 p, bool fine) { // stepped wall outside
  vec3 r = p - vec3(6.4, 0.0, 14.5); float top = 4.6 + 1.5 * fbm(vec2(p.x * 0.5, p.z * 0.3), 3) - 0.35 * max(6.2 - p.x, 0.0); float d = max(-(r.x + 0.32 * r.z * 0.5 + 1.5 - 0.25 * p.y), p.y - top); vec3 l = p - vec3(-7.6, 0.0, 19.0); float e = max(l.x - 0.12 * p.y * -1.0 - 2.6, p.y - 3.0 - 1.4 * fbm(vec2(p.x * 0.4 + 4.0, p.z * 0.3), 3)); d = min(d, e);
  d -= 0.55 * strata(p * vec3(1.0, 1.0, 1.0), 0.8) + 0.16 * strata(p.zyx, 2.1) + (fine ? 0.04 * fbm(p * 6.0, 4) : 0.0); return d * 0.8;
}
float map(vec3 p, bool fine, out int id) { float a = shell(p, fine) * 0.62, b = p.z > 6.5 ? cliff(p, fine) * 0.62 : 1e3, c = boulders(p, fine), f = (p.y - floorH(p.xz) - (fine ? 0.012 * fbm(p.xz * 14.0, 3) : 0.0)) * 0.8; id = 0; float d = a; if (b < d) { d = b; id = 1; } if (c < d) { d = c; id = 2; } if (f < d) { d = f; id = 3; } return d; }
float march(vec3 ro, vec3 rd, float t, float tmax, out int id) { id = -1; for (int i = 0; i < 200; i++) { vec3 p = ro + rd * t; if (t > tmax || p.y > 14.0) return -1.0; float d = map(p, false, id); if (d < 0.0008 * t + 0.0004) return t; t += d; } return t; }
float shadow(vec3 p, vec3 l, float tmax, float k) { float s = 1.0, t = 0.04; int id; for (int i = 0; i < 44; i++) { float d = map(p + l * t, false, id); s = min(s, k * d / t); if (s < 0.004 || t > tmax) break; t += clamp(d, 0.03, 0.8); } s = sat(s); return s * s * (3.0 - 2.0 * s); }
vec3 sky(vec3 rd) { vec2 q = rd.xz / (max(rd.y, 0.0) + 0.25); float f = fbm(q * 0.8 + 2.0, 5); return mix(srgb(238., 238., 230.), srgb(204., 212., 214.), sat(0.25 + 1.3 * f)) * 1.25; }
vec3 albedo(vec3 p, int id, vec3 n) {
  float s = strata(p, 1.0), a = fbm(p * 0.9, 4), g = vn(p * 26.0); vec3 c = mix(srgb(196., 132., 86.), srgb(152., 94., 62.), sat(0.5 + 0.9 * s)); c = mix(c, srgb(214., 168., 122.), 0.55 * smoothstep(0.1, 0.5, a)); if (id == 2) c = mix(c, mix(srgb(150., 116., 92.), srgb(100., 80., 68.), sat(0.5 + 1.6 * fbm(p * 2.3, 4))), 0.8); if (id == 3) c = mix(srgb(188., 122., 76.), srgb(152., 94., 60.), sat(0.5 + a)) * (0.75 + 0.4 * vn(p.xz * 9.0));
  if (id == 0) c = mix(c, srgb(150., 122., 104.), 0.55 * smoothstep(-0.2, 0.4, fbm(p * 0.6 + 8.0, 3))); return c * (0.72 + 0.5 * g);
}
vec3 render(vec2 p) {
  vec3 ro = EYE, rd = camRay(p, ro, ro + vec3(0.02, 0.115, 1.0), 0.62, 0.0); gEye = ro; gPix = 1.24 / uRes.y; int id; float t = march(ro, rd, 0.3 + 0.1 * rnd(), 60.0, id); if (t < 0.0 || t > 55.0) return sky(rd);
  vec3 q = ro + rd * t; float e = max(0.0025, t * gPix); int k; float d = map(q, true, k); vec3 n = normalize(vec3(map(q + vec3(e, 0, 0), true, k), map(q + vec3(0, e, 0), true, k), map(q + vec3(0, 0, e), true, k)) - d), a = albedo(q, id, n), o = q + n * 0.02;
  float s = dot(n, SD) > 0.0 ? shadow(o, SD, 14.0, 22.0) : 0.0; if (q.x < -1.2 && q.z < 5.0) s = 0.0; vec3 l = SUN * sat(dot(n, SD)) * s;
  // occlusion at three scales, then the cave mouth as a soft area light for everything behind it
  int h; float ao = sat(0.30 + map(o + n * 0.12, false, h) * 5.5) * sat(0.35 + map(o + n * 0.5, false, h) * 1.5) * sat(0.45 + map(o + n * 1.4, false, h) * 0.5);
  if (id == 3 || id == 2 || q.z > 8.0) l += SKY * 0.62 * ao * (0.55 + 0.45 * n.y) * smoothstep(3.0, 9.5, q.z) + vec3(0.30, 0.16, 0.08) * 0.55 * ao * (0.6 - 0.4 * n.y) * smoothstep(6.0, 10.0, q.z);
  vec3 mv = vec3(0.4, 2.5, 8.6) + vec3(2.0, 1.2, 0.0) * (vec3(rnd2(), 0.5) * 2.0 - 1.0) - q; float r2 = dot(mv, mv); mv /= sqrt(r2); float inside = smoothstep(9.0, 7.0, q.z), vis = shadow(o, mv, sqrt(r2) - 0.6, 5.0);
  l += inside * SKY * 11.0 / (7.0 + r2) * sat(0.22 + 0.78 * dot(n, mv)) * (0.25 + 0.75 * vis) * mix(0.45, 1.0, ao);
  l += inside * vec3(0.42, 0.21, 0.10) * (0.10 + 1.5 / (3.0 + dot(q - vec3(0.4, 0.0, 6.8), q - vec3(0.4, 0.0, 6.8)))) * ao * (0.75 - 0.35 * n.y); // warm light thrown back by the sunlit sand
  return a * l;
}
