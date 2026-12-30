// Mixed forest on hills that rise out of morning fog. Diffuse light, the sun is a glow behind the fog to the right.
#define CARDS 6.2
const vec3 SD = normalize(vec3(0.55, 0.30, 0.78)), SUN = vec3(1.0, 0.93, 0.84) * 0.5, SKY = vec3(0.40, 0.46, 0.54);
const vec3 EYE = vec3(130, 262, -2060);

float relief(vec2 p, vec4 T) { return 0.0; }
vec4 plantAt(vec2 p, vec4 h, vec4 T) {
  float t = distance(p, EYE.xz); if (t < 170.0) return vec4(0); float n = fbm(p * 0.007 + 3.0, 3), g = fract(h.x * 9.7 + h.z); if (h.z > 0.93 - 0.5 * smoothstep(0.25, 0.4, n)) return vec4(0);
  float k = n * 1.5 + (h.w - 0.5) * 0.8; if (k > 0.10) return vec4(13.0 + 7.0 * g, float(LEAF) + floor(h.y * 2.99), 2.0 + g, 0); if (k > -0.02 && h.y > 0.6) return vec4(13.0 + 5.0 * g, BARE, g, 0); return vec4(14.0 + 14.0 * g * g + 3.0 * h.y, float(SPRUCE) + floor(h.y * 2.99), g, 0);
}
vec3 veil(vec3 rd) { float s = pow(sat(dot(rd, SD)), 3.0); vec3 c = mix(srgb(170., 196., 228.), srgb(222., 231., 241.), sat(0.55 + 0.9 * rd.x + 1.2 * rd.y)); return mix(c, srgb(252., 244., 232.) * 1.08, 0.8 * s); }
float fogAt(vec3 p) { // fog fills the valleys up to about 120 m, torn at the top
  vec3 q = p / vec3(900, 420, 900); float n = vol(q + 0.17).x, m = vol(q * 3.3 + 0.4).x; float top = 95.0 + 190.0 * (n - 0.5) + 70.0 * (m - 0.5); return 0.0135 * smoothstep(55.0, -45.0, p.y - top) + 0.00016 + 0.0009 * smoothstep(210.0, 40.0, p.y);
}
vec3 render(vec2 p) {
  vec3 ro = EYE, rd = camRay(p, ro, ro + vec3(-95, -165, 1000), 0.29, 0.0); gEye = ro; gPix = 0.58 / uRes.y;
  Hit h = trace(ro, rd, 150.0, terrExit(ro, rd), 32.0, SD); vec3 v = veil(rd), c = v; float t = 5200.0;
  if (h.t > 0.0) {
    t = h.t; vec3 q = ro + rd * t;
    if (h.tree) { float up = h.uv.y; vec3 l = cardLight(h.c, h.l, SUN * mix(0.3, 1.0, up), SKY * mix(0.25, 1.0, up * up), vec3(0.01)); bool leaf = h.tint >= 2.0; float g = fract(h.tint);
      vec3 a = leaf ? mix(srgb(104., 92., 50.), srgb(92., 98., 56.), g) : mix(srgb(46., 58., 42.), srgb(64., 74., 48.), g); if (leaf && g > 0.8) a = srgb(142., 104., 52.); c = l * mix(a, srgb(92., 84., 78.), h.c.b.y) * (0.7 + 0.6 * h.c.b.z); }
    else c = srgb(66., 62., 44.) * SKY * 0.35;
  }
  Plant b; b.t = -1.0; // the edge of the viewer's own slope: a stand of spruce in the lower right corner
  for (int i = 0; i < 26; i++) { vec4 k = hash4(vec2(i, 47)); float z = 62.0 + 78.0 * k.x, u = 0.13 + 0.36 * pow(k.y, 0.75), H = 12.0 + 13.0 * k.w * k.w + 5.0 * k.z, top = -0.375 + 0.30 * pow(sat((u - 0.10) / 0.38), 1.4) - 0.05 * k.z; plant(ro, rd, ro + vec3(u * z, top * z - H, z), H, int(k.z * 2.99), k.y < 0.5 ? 1.0 : -1.0, SD, b); }
  if (b.t > 0.0 && (h.t < 0.0 || b.t < h.t)) { t = b.t; vec3 l = cardLight(b.c, b.l, SUN, SKY * 0.9 * mix(0.35, 1.0, b.uv.y), vec3(0.01)); c = l * mix(srgb(52., 62., 46.), srgb(92., 84., 78.), b.c.b.y) * (0.7 + 0.6 * b.c.b.z); c = mix(c, v, 0.10 + 0.0022 * (b.t - 60.0) + 0.25 * sat(1.0 - b.uv.y * 1.6)); }
  float n = 26.0, dt = min(t, 5200.0) / n, x = dt * rnd(), od = 0.0; for (float i = 0.0; i < n; i++, x += dt) od += fogAt(ro + rd * x) * dt;
  return mix(v, c, exp(-od));
}
