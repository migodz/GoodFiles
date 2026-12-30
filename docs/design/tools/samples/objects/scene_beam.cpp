// Morning light falling through a misty beech wood in autumn. Units: metres.
#include "plants.h"
#include "scenes.h"
#include "tex.h"
enum { GROUND, BARK, LEAVES, LITTER, MOSS, BENCH, RUST };
static float ground(float x, float z) { return 0.9f * fbm2(x * 0.045f, z * 0.045f, 4, 0.5f, 6) + 0.05f * std::max(0.f, -z - 14) + 0.20f * clampf(-z - 24 + 3 * noise(V3(x * 0.05f, 0, 3)), 0, 34 + 14 * noise(V3(x * 0.045f, 0, 9))) + 0.12f * noise(V3(x * 0.6f, z * 0.6f, 2)) + 0.03f * noise(V3(x * 2.4f, z * 2.4f, 5)); }
void sceneBeam(Scene& s) {
  Rng r(23); Frame I{V3(1, 0, 0), V3(0, 1, 0), V3(0, 0, 1), V3(0)};
  Mesh* g = new Mesh; addTerrain(*g, -60, -120, 60, 8, 480, 520, GROUND, ground); s.w.add(s.w.addMesh(g), I);
  int tr[5], sm[3]; for (int i = 0; i < 5; i++) { CrownOpt c; c.height = 23 + i; c.trunk = 8.5f + 1.1f * i; c.rx = 3.9f + 0.3f * i; c.ry = 6.4f; c.points = 6500; c.step = 0.30f; c.infl = 1.9f; c.kill = 0.62f; c.limbs = 9; c.gnarl = 0.6f; c.iters = 200; Skel k = growTree(c, 300 + i); finishSkel(k, 0.0085f, 2.15f); Mesh* m = new Mesh; Rng t(320 + i); skelMesh(k, *m, BARK, t, 18, 0.9f); foliage(k, *m, LEAVES, t, 20, 0.125f, 0.045f, 0.50f, 0.25f, 1.0f, 0.52f); tr[i] = s.w.addMesh(m); }
  for (int i = 0; i < 3; i++) { CrownOpt c; c.height = 6.6f + 0.8f * i; c.trunk = 1.1f; c.rx = 2.5f; c.ry = 3.0f; c.points = 3600; c.step = 0.13f; c.infl = 0.95f; c.kill = 0.30f; c.limbs = 10; c.gnarl = 0.7f; c.iters = 190; Skel k = growTree(c, 350 + i); finishSkel(k, 0.0038f, 2.2f); Mesh* m = new Mesh; Rng t(360 + i); skelMesh(k, *m, BARK, t, 10); foliage(k, *m, LEAVES, t, 5, 0.072f, 0.010f, 0.17f, 0.45f, 0.9f); sm[i] = s.w.addMesh(m); }
  std::vector<V3> put; auto ok = [&](float x, float z, float md) { for (auto& p : put) if (sq(p.x - x) + sq(p.z - z) < md * md) return false; put.push_back(V3(x, 0, z)); return true; };
  auto tree = [&](int m, float x, float z, float sc) { s.w.place(m, V3(x, ground(x, z) - 0.15f, z), r.r(0, 7), sc, r.f(), norm(V3(r.g() * 0.035f, 1, r.g() * 0.035f)), r.f() < 0.5f); };
  put.push_back(V3(0.6f, 0, -10)); tree(sm[1], 4.7f, -11.5f, 0.95f); put.push_back(V3(4.7f, 0, -11.5f)); tree(sm[0], 6.8f, -16.5f, 1.0f); tree(sm[2], -8.6f, -24, 0.8f); tree(tr[2], -5.6f, -13.5f, 0.95f); put.push_back(V3(-5.6f, 0, -13.5f)); tree(tr[0], -3.4f, -21, 1.0f); put.push_back(V3(-3.4f, 0, -21));
  for (int i = 0; i < 900; i++) { float z = r.r(-112, -17), x = r.r(-0.55f, 0.55f) * (-z + 14); if (!ok(x, z, 4.7f) || (std::fabs(x - 0.4f) < 2.2f && z > -34)) continue; if (put.size() > 230) break; tree(tr[r.i(5)], x, z, r.r(0.8f, 1.12f)); }
  for (int i = 0; i < 40; i++) { float z = r.r(-80, -26), x = r.r(-0.45f, 0.45f) * -z; if (ok(x, z, 2.4f)) tree(sm[r.i(3)], x, z, r.r(0.4f, 0.9f)); }
  Mesh* lt = new Mesh; for (int i = 0; i < 2300; i++) { float a = r.r(0, 7), l = r.r(0.04f, 0.08f); V3 d = norm(V3(std::cos(a), r.r(-0.25f, 0.5f), std::sin(a))), sv = norm(cross(d, norm(V3(r.g() * 0.45f, 1, r.g() * 0.45f)))); quickLeaf(*lt, V3(r.r(-1, 1), r.r(0.0f, 0.04f), r.r(-1, 1)), d, sv, l, l * 0.62f, LITTER, r.f()); } int li = s.w.addMesh(lt);
  Mesh* gr = new Mesh; grassPatch(*gr, 1.0f, 520, 0.13f, 0.005f, 1.0f, MOSS, r, 3); int gi = s.w.addMesh(gr);
  for (int i = 0; i < 5200; i++) { float z = -4 - std::pow(r.f(), 1.4f) * 50, x = r.r(-0.50f, 0.50f) * (-z + 5); V3 n = norm(V3(ground(x - 0.4f, z) - ground(x + 0.4f, z), 0.8f, ground(x, z - 0.4f) - ground(x, z + 0.4f))); s.w.place(li, V3(x, ground(x, z), z), r.r(0, 7), r.r(0.9f, 1.15f), r.f(), n); }
  for (int i = 0; i < 5000; i++) { float z = -4 - std::pow(r.f(), 1.2f) * 36, x = r.r(-0.50f, 0.50f) * (-z + 5); if (noise(V3(x * 0.38f, z * 0.38f, 8)) < -0.02f) continue; s.w.place(gi, V3(x, ground(x, z), z), r.r(0, 7), r.r(0.7f, 1.4f), r.f()); }
  // plain bench: a thick slab on two sawn logs
  Mesh* b = new Mesh; V3 bp(-0.55f, ground(-0.55f, -10.2f), -10.2f); float yb = 0.16f; V3 ax(std::cos(yb), 0, std::sin(yb)), bz(-ax.z, 0, ax.x); addBeam(*b, bp - ax * 0.95f + V3(0, 0.46f, 0), bp + ax * 0.95f + V3(0, 0.455f, 0), 0.19f, 0.045f, 0.014f, BENCH, r);
  for (float q : {-0.62f, 0.62f}) { V3 c = bp + ax * q; std::vector<V3> p{c + V3(0, -0.15f, 0), c + V3(0, 0.2f, 0), c + V3(0, 0.41f, 0)}; addTube(*b, p, {0.165f, 0.15f, 0.155f}, 22, BARK, r.f(), true); } s.w.add(s.w.addMesh(b), I);
  s.eye = V3(0, ground(0, 0) + 1.45f, 0); s.at = s.eye + V3(0.0f, 0.10f, -1); s.fov = 33; s.shiftY = 0.0f; s.focus = 11; s.aperture = 0.010f;
  s.sunDir = norm(V3(0.34f, 0.56f, -0.84f)); s.sunCol = V3(9.5f, 8.2f, 6.5f); s.sunRad = 0.006f; s.bounces = 5; s.clampv = 8;
  s.fogD = 0.0120f; s.fogH = 30; s.fogSky = true; s.fogCol = [](V3 d) { float m = std::max(0.f, dot(d, norm(V3(0.34f, 0.45f, -0.84f)))); return mix(V3(0.34f, 0.44f, 0.54f), V3(0.95f, 0.85f, 0.68f), 0.65f * std::pow(m, 9.f)) * 0.26f; };
  s.shaft = 9.0f; s.shaftG = 0.62f; s.shaftMax = 60; s.shaftN = 2; s.fogMod = [](V3 p) { return smooth(4, 13, -p.z) * smooth(58, 34, -p.z) * (0.45f + 1.3f * sat(0.5f + 1.2f * fbm(p * 0.16f, 3))); };
  s.sky = [](V3 d) { float m = std::max(0.f, dot(d, norm(V3(0.34f, 0.56f, -0.84f)))); return mix(V3(0.70f, 0.76f, 0.80f), V3(0.55f, 0.68f, 0.88f), sat(d.y)) * 0.85f + V3(1.0f, 0.82f, 0.55f) * (0.9f * std::pow(m, 14.f)); };
  s.shade = [](Surf& q) {
    switch (q.mat) {
      case GROUND: { float n = fbm2(q.p.x * 0.6f, q.p.z * 0.6f, 5), f = noise(q.p * 16.f); q.alb = mix(V3(0.040f, 0.028f, 0.017f), V3(0.105f, 0.066f, 0.034f), sat(0.5f + n + 0.3f * f)); q.spec = 0; break; }
      case BARK: { shadeBark(q, V3(0.050f, 0.044f, 0.038f), V3(0.150f, 0.140f, 0.120f)); float ms = smooth(1.6f, 0.1f, q.po.y) * smooth(-0.1f, 0.3f, fbm(q.p * 1.6f, 3)); q.alb = mix(q.alb, V3(0.055f, 0.075f, 0.020f), 0.6f * ms); break; }
      case LEAVES: { float k = 0.55f * q.seed + 0.45f * q.iseed; V3 c = mix(V3(0.20f, 0.060f, 0.022f), V3(0.42f, 0.205f, 0.040f), k); q.alb = c * 0.75f; q.trans = c * V3(1.0f, 0.9f, 0.6f); q.spec = 0.04f; q.rough = 0.42f; break; }
      case LITTER: { V3 c = mix(V3(0.065f, 0.034f, 0.019f), V3(0.30f, 0.150f, 0.058f), q.seed * q.seed * 0.8f + 0.2f * q.iseed); q.alb = c; q.trans = c * 0.35f; q.spec = 0.05f; q.rough = 0.38f; break; }
      case MOSS: { V3 c = mix(V3(0.065f, 0.095f, 0.025f), V3(0.18f, 0.185f, 0.055f), q.seed); q.alb = c; q.trans = c * 0.8f; q.spec = 0.04f; q.rough = 0.4f; break; }
      default: { shadeWood(q, WoodLook{V3(0.24f, 0.21f, 0.17f), V3(0.13f, 0.11f, 0.085f), V3(0.08f, 0.06f, 0.045f), 1.4f}); q.alb = mix(q.alb, V3(0.06f, 0.08f, 0.025f), 0.55f * smooth(0.0f, 0.35f, fbm(q.p * 5.f, 3))); }
    }
  };
}
