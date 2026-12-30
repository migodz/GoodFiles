// Fills one slice of the tileable cloud noise volume.
uniform float uZ;
out vec4 outColor;
uint mixu(uint h) { h ^= h >> 15; h *= 0x85ebca6bu; h ^= h >> 13; h *= 0xc2b2ae35u; return h ^ (h >> 16); }
uint hc(ivec3 c, int n) { c = ((c % n) + n) % n; return mixu(uint(c.x) * 0x27d4eb2du ^ uint(c.y) * 0x165667b1u ^ uint(c.z) * 0x9e3779b1u ^ uint(n) * 0x51ed27u); }
float cell(vec3 p, int n) { // 1 at a feature point, 0 far away
  p *= float(n); ivec3 i = ivec3(floor(p)); vec3 f = p - vec3(i); float d = 9.0;
  for (int z = -1; z <= 1; z++) for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) { ivec3 g = ivec3(x, y, z); uint h = hc(i + g, n); vec3 r = vec3(float(h & 1023u), float((h >> 10) & 1023u), float((h >> 20) & 1023u)) / 1023.0; vec3 e = vec3(g) + r - f; d = min(d, dot(e, e)); }
  return clamp(1.0 - sqrt(d), 0.0, 1.0);
}
float cor(ivec3 c, vec3 d, int n) { uint h = hc(c, n); return dot(vec3(float(h & 1023u), float((h >> 10) & 1023u), float((h >> 20) & 1023u)) * (2.0 / 1023.0) - 1.0, d); }
float grad(vec3 p, int n) {
  p *= float(n); ivec3 i = ivec3(floor(p)); vec3 f = p - vec3(i), u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0); ivec2 e = ivec2(1, 0); vec2 o = vec2(1, 0);
  return mix(mix(mix(cor(i, f, n), cor(i + e.xyy, f - o.xyy, n), u.x), mix(cor(i + e.yxy, f - o.yxy, n), cor(i + e.xxy, f - o.xxy, n), u.x), u.y),
             mix(mix(cor(i + e.yyx, f - o.yyx, n), cor(i + e.xyx, f - o.xyx, n), u.x), mix(cor(i + e.yxx, f - o.yxx, n), cor(i + e.xxx, f - o.xxx, n), u.x), u.y), u.z);
}
void main() {
  vec3 p = vec3(gl_FragCoord.xy / 128.0, uZ);
  float g = 0.0, a = 0.5; int n = 4; for (int i = 0; i < 4; i++) { g += a * grad(p, n); n *= 2; a *= 0.5; } g = clamp(g * 0.9 + 0.5, 0.0, 1.0);
  float w1 = 0.6 * cell(p, 4) + 0.27 * cell(p, 8) + 0.13 * cell(p, 16), w2 = 0.6 * cell(p, 8) + 0.27 * cell(p, 16) + 0.13 * cell(p, 32), w3 = 0.65 * cell(p, 16) + 0.35 * cell(p, 32);
  outColor = vec4(clamp(g * 0.55 + w1 * 0.75 - 0.1, 0.0, 1.0), w2, w3, g);
}
