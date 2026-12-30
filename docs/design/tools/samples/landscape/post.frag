// Develops the linear render: bloom, white balance, filmic curve, split tone, vignette, sharpening and grain.
uniform sampler2D uHdr; uniform vec2 uRes;
uniform vec4 uTone;   // exposure, contrast, saturation, black lift
uniform vec4 uLook;   // bloom, vignette, grain, sharpening
uniform vec3 uWb, uShadow, uHigh;
out vec4 outColor;
uint mixu(uint h) { h ^= h >> 15; h *= 0x85ebca6bu; h ^= h >> 13; h *= 0xc2b2ae35u; return h ^ (h >> 16); }
float r01(ivec2 c, uint s) { return float(mixu(uint(c.x) * 0x27d4eb2du ^ uint(c.y) * 0x165667b1u ^ s * 0x9e3779b1u) >> 8) / 16777216.0; }
vec3 fetch(ivec2 c) { vec4 t = texelFetch(uHdr, clamp(c, ivec2(0), ivec2(uRes) - 1), 0); return t.rgb / t.a; }
vec3 blur(vec2 uv, float l) { vec3 s = vec3(0); vec2 e = exp2(l) / uRes; for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) { vec4 t = textureLod(uHdr, uv + vec2(x, y) * e * 0.75, l); s += t.rgb / t.a * (x == 0 ? 2.0 : 1.0) * (y == 0 ? 2.0 : 1.0); } return s / 16.0; }
vec3 curve(vec3 x) { float a = uTone.y, w = 1.04, k = 0.18, b = pow(k, a) * (w / k - 1.0); vec3 y = pow(max(x, 0.0), vec3(a)); return w * y / (y + b); }
void main() {
  ivec2 c = ivec2(gl_FragCoord.xy); vec2 uv = gl_FragCoord.xy / uRes;
  vec3 x = fetch(c), n = 0.25 * (fetch(c + ivec2(1, 0)) + fetch(c - ivec2(1, 0)) + fetch(c + ivec2(0, 1)) + fetch(c - ivec2(0, 1)));
  vec3 lx = log2(x + 0.004), ln = log2(n + 0.004); x = max(exp2(lx + clamp(uLook.w * (lx - ln), -0.5, 0.5)) - 0.004, 0.0);
  float l = log2(uRes.y / 600.0); vec3 g = 0.45 * blur(uv, 3.0 + l) + 0.35 * blur(uv, 5.0 + l) + 0.2 * blur(uv, 6.5 + l); x = mix(x, g, uLook.x);
  vec2 q = (uv - 0.5) * vec2(uRes.x / uRes.y, 1.0); x *= 1.0 / pow(1.0 + uLook.y * dot(q, q), 2.0);
  x *= uTone.x * uWb; float y = dot(x, vec3(0.2126, 0.7152, 0.0722)); x = max(mix(vec3(y), x, uTone.z), 0.0);
  x = curve(x); y = dot(x, vec3(0.2126, 0.7152, 0.0722)); x *= mix(uShadow, uHigh, smoothstep(0.0, 0.7, sqrt(y)));
  x = uTone.w + (1.0 - uTone.w) * clamp(x, 0.0, 1.0);
  x = mix(x * 12.92, 1.055 * pow(x, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, x));
  float gr = 0.0; for (int j = -1; j <= 1; j++) for (int i = -1; i <= 1; i++) gr += (r01(c + ivec2(i, j), 5u) - 0.5) * (i == 0 && j == 0 ? 1.0 : 0.35);
  y = dot(x, vec3(0.3, 0.6, 0.1)); x += gr * uLook.z * (0.35 + 2.4 * y * (1.0 - y)) + (r01(c, 9u) - 0.5) / 255.0;
  outColor = vec4(clamp(x, 0.0, 1.0), 1.0);
}
