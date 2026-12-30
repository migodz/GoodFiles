// Solid textures: weathered timber, bark, rock and soil helpers.
#pragma once
#include "build.h"

struct Wood { float ring, fibre, crack, knot, tone; };
// Texture point in metres, x along the grain. Rings come from a log axis outside the board, bent around knots.
inline Wood woodAt(V3 p, float sd, float scale = 1) {
  p = p / scale; float a = seedf(sd, 1) * 6.28f, yc = std::cos(a) * mix(0.03f, 0.12f, seedf(sd, 2)), zc = std::sin(a) * mix(0.03f, 0.12f, seedf(sd, 3));
  float dx = 0, kn = 0; int cx = int(std::floor(p.x * 1.1f));
  for (int i = cx - 1; i <= cx + 1; i++) { uint32_t h = hcomb(uint32_t(i + 70000), uint32_t(sd * 65535)); if (u2f(h) > 0.42f) continue; float kx = (i + u2f(mix32(h + 1))) / 1.1f, kz = (u2f(mix32(h + 2)) - 0.5f) * 0.13f, kr = 0.006f + 0.010f * u2f(mix32(h + 3)); float ux = p.x - kx, uz = p.z - std::floor(p.z / 0.2f + 0.5f) * 0.2f - kz, d2 = sq(ux * 0.45f) + sq(uz); float g = std::exp(-d2 / (kr * kr * 9)); dx += g * 0.018f * (uz > 0 ? 1 : -1) * (1 - std::exp(-std::fabs(uz) / kr)); kn = std::max(kn, smooth(kr * 1.15f, kr * 0.75f, std::sqrt(sq(ux * 0.8f) + sq(uz)))); }
  float w = 0.010f * noise(V3(p.x * 0.7f, sd * 31, 0)) + 0.0035f * noise(V3(p.x * 2.6f, p.z * 9, sd * 17));
  float rr = std::sqrt(sq(p.y - yc) + sq(p.z - zc + dx + w)) / mix(0.0032f, 0.0065f, seedf(sd, 4)) + 0.8f * noise(V3(p.x * 1.2f, p.z * 14, sd * 7)); float fr = rr - std::floor(rr);
  Wood o; o.ring = smooth(0.25f, 0.85f, fr) * smooth(1.0f, 0.9f, fr); float zy = p.z + p.y * 0.7f;
  o.fibre = 0.6f * noise(V3(p.x * 3.5f, zy * 420, sd * 50)) + 0.5f * noise(V3(p.x * 9, zy * 1100, sd * 20)); float c = noise(V3(p.x * 0.9f + 3, (zy + dx + w) * 34, sd * 90)), m = noise(V3(p.x * 1.7f, zy * 11, sd * 40 + 5));
  o.crack = smooth(0.045f, 0.0f, std::fabs(c)) * smooth(0.05f, 0.35f, m); float c2 = noise(V3(p.x * 1.6f, (zy + w) * 95, sd * 10 + 8)); o.crack = std::max(o.crack, 0.55f * smooth(0.07f, 0.0f, std::fabs(c2)) * smooth(0.1f, 0.4f, noise(V3(p.x * 2.3f, zy * 30, sd * 60)))); o.knot = kn; o.tone = 0.5f + 0.7f * fbm(V3(p.x * 1.3f, zy * 6, sd * 33), 3); return o;
}
struct WoodLook { V3 pale, deep, late; float relief; };
inline void shadeWood(Surf& s, const WoodLook& k, float scale = 1, bool fine = true) {
  Wood w = woodAt(s.t, s.seed, scale); V3 c = mix(k.deep, k.pale, sat(0.15f + 0.45f * w.tone + 0.55f * seedf(s.seed, 9))); c = mix(c, k.late, 0.55f * w.ring); c *= 1 + 0.32f * w.fibre; c = mix(c, k.late * 0.42f, 0.75f * w.knot); c *= 1 - 0.80f * w.crack; s.alb = vmax(c, V3(0.004f)); s.spec = 0.035f; s.rough = 0.62f;
  if (fine && k.relief > 0) { float sd = s.seed; bump(s, [&](V3 p) { Wood q = woodAt(p, sd, scale); return k.relief * (0.00030f * q.ring + 0.00016f * q.fibre - 0.0016f * q.crack + 0.0006f * q.knot); }, std::max(0.0004f, s.dist * 0.00035f)); }
}
const WoodLook GREY_WOOD{V3(0.34f, 0.32f, 0.29f), V3(0.20f, 0.18f, 0.155f), V3(0.15f, 0.125f, 0.10f), 1.0f};

// Furrowed bark; tex = (length, radius*cos, radius*sin)
inline float barkH(V3 p, float sd) { float a = noise(V3(p.x * 2.2f, p.y * 16 + 0.6f * noise(V3(p.x * 5, p.y * 7, sd)), p.z * 16)); float b = noise(V3(p.x * 7, p.y * 40, p.z * 40 + sd)); return 0.018f * (1 - std::fabs(a) * 2.4f) + 0.005f * b; }
inline void shadeBark(Surf& s, V3 dark, V3 light) { float sd = s.seed * 9, h = barkH(s.t, sd) / 0.018f; s.alb = mix(dark, light, sat(0.25f + 0.6f * h)) * (0.9f + 0.4f * noise(s.t * 3.f)); s.spec = 0.02f; s.rough = 0.85f; if (s.dist < 60) bump(s, [&](V3 p) { return barkH(p, sd); }, 0.002f + s.dist * 0.0004f, 0.8f); }
