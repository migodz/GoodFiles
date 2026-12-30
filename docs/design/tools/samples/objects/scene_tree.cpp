// A bare tree against a dusk sky.
#include "plants.h"
#include "scenes.h"
static V3 duskSky(V3 d) {
  float e = d.y, az = std::atan2(d.x, -d.z), gl = std::exp(-sq((az - 0.10f) / 0.30f) - sq((e + 0.01f) / 0.13f));
  V3 c = mix(hex(0xc46a4e), hex(0xe8944a), smooth(0.0f, 0.055f, e)); c = mix(c, hex(0xd0885a), smooth(0.06f, 0.16f, e)); c = mix(c, hex(0x966a62), smooth(0.14f, 0.30f, e)); c = mix(c, hex(0x5f505c), smooth(0.26f, 0.5f, e));
  c += hex(0xffa24a) * (gl * 0.38f);
  // thin, wind-drawn cloud sheets seen at a grazing angle, lit from below the horizon
  float k = 1 / (std::max(e, 0.f) + 0.10f); V3 p(d.x * k * 1.25f, d.z * k * 1.9f, 0); float w1 = fbm2(p.x * 0.6f, p.y * 0.6f, 3, 0.5f, 3), w2 = fbm2(p.x * 0.6f + 9, p.y * 0.6f, 3, 0.5f, 8);
  auto den = [&](float ox, float oy) { return fbm2(p.x * 0.55f + w1 * 0.9f + ox, p.y * 1.15f + w2 * 0.8f + oy, 7, 0.54f, 21) + 0.35f * fbm2(p.x * 0.2f, p.y * 0.35f, 2, 0.5f, 5); };
  float n = den(0, 0), cv = smooth(-0.10f, 0.26f, n), lit = sat(0.42f + (n - den(0.02f, 0.10f)) * 4.5f);
  V3 dark = mix(hex(0x7a5458), hex(0x5f5160), smooth(0.05f, 0.3f, e)), bright = mix(hex(0xffb877), hex(0xe39a7c), smooth(0.04f, 0.28f, e));
  V3 cl = mix(dark, bright, sat(lit * (1.1f - 0.55f * smooth(0.1f, 0.4f, n)) + gl * 0.3f)); return mix(c, cl, cv * 0.78f * smooth(-0.01f, 0.05f, e));
}
void sceneTree(Scene& s) {
  Rng r(11);
  auto hill = [](float x, float z) { return -0.035f * x + 0.55f * fbm2(x * 0.02f, z * 0.02f, 4, 0.5f, 2) - 0.0009f * sq(z + 60) * (z < -60 ? 1.f : 0.f); };
  Mesh* g = new Mesh; addTerrain(*g, -130, -170, 130, 12, 260, 180, 0, [&](float x, float z) { return hill(x, z) + 0.05f * fbm2(x * 1.3f, z * 1.3f, 4); }); s.w.add(s.w.addMesh(g), Frame{V3(1, 0, 0), V3(0, 1, 0), V3(0, 0, 1), V3(0)});
  CrownOpt c; c.height = 15.5f; c.trunk = 2.7f; c.rx = 7.4f; c.ry = 6.7f; c.points = 60000; c.step = 0.125f; c.infl = 0.9f; c.kill = 0.215f; c.wobble = 0.28f; c.droop = 0.03f; c.limbs = 13; c.gnarl = 0.75f; c.iters = 420;
  Skel k = growTree(c, 5); finishSkel(k, 0.0068f, 2.33f); Mesh* t = new Mesh; skelMesh(k, *t, 1, r, 16, 0.75f);
  s.w.place(s.w.addMesh(t), V3(-3.4f, hill(-3.4f, -58) - 0.1f, -58), 0.6f, 1.0f, 0.3f);
  int ti = s.w.inst.back().mesh; for (int i = 0; i < 11; i++) { float x = 26 + i * 4.3f + r.g() * 1.5f, z = -205 + r.g() * 8; s.w.place(ti, V3(x, hill(x * 0.6f, -110) - 6.2f - r.f() * 1.5f, z), r.r(0, 7), r.r(0.40f, 0.62f), r.f()); }  // a copse beyond the rise
  Mesh* gp = new Mesh; grassPatch(*gp, 2.0f, 900, 0.22f, 0.006f, 0.8f, 2, r); int gi = s.w.addMesh(gp);
  for (int i = 0; i < 9000; i++) { float z = -r.r(20, 75), x = r.r(-0.42f, 0.42f) * -z; s.w.place(gi, V3(x, hill(x, z), z), r.r(0, 7), r.r(0.6f, 1.5f), r.f()); }
  s.eye = V3(0, 1.7f, 0); s.at = V3(0, 1.7f, -58); s.shiftY = 0.72f; s.fov = 2 * 180 / PI * std::atan(9.6f / 58); s.focus = 58; s.aperture = 0.025f;
  s.sky = duskSky; s.sunCol = V3(0); s.bounces = 3;
  s.fogD = 0.0009f; s.fogAmb = hex(0xd98f66) * 0.8f;
  s.shade = [](Surf& q) { q.spec = 0.02f; q.rough = 0.8f; if (q.mat == 0) q.alb = hex(0x4a3d2c) * 0.6f; else if (q.mat == 1) q.alb = hex(0x4b4038) * 0.7f; else { q.alb = hex(0x6b5a38) * 0.6f; q.trans = q.alb * 0.6f; } };
}
