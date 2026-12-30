// A damp asphalt road bending into an autumn larch forest under a grey sky. Units: metres.
#include "plants.h"
#include "scenes.h"
#include "tex.h"
enum { ASPHALT, GROUND, BARK, LARCH, SPRUCE, BEECH, LITTER, GRASS };
static float cx(float z) { float d = std::max(0.f, -z); return 0.9f - 0.0052f * d * d * (1 - 0.22f * smooth(50, 120, d)) + 1.2f * std::sin(d * 0.022f); }
static float cy(float z) { float d = std::max(0.f, -z); return 0.032f * d + 0.55f * std::sin(d * 0.045f); }
static std::vector<V3> path; static std::vector<V3> side; static std::vector<float> arc;
struct Near { float d, s, y; };  // signed offset (right positive), arc length, road height
static Near nearest(float x, float z) { float b = 1e30f; size_t k = 0; for (size_t i = 0; i < path.size(); i++) { float q = sq(path[i].x - x) + sq(path[i].z - z); if (q < b) { b = q; k = i; } } V3 v(x - path[k].x, 0, z - path[k].z); return {dot(v, side[k]), arc[k], path[k].y}; }
static const float HW = 2.85f;
static float ground(float x, float z) {
  Near n = nearest(x, z); float a = std::fabs(n.d) - HW, e = fbm2(x * 0.35f, z * 0.35f, 4, 0.5f, 3) * 0.16f; if (a < 0) return n.y - 0.10f; float t = smooth(0, 1.2f, a);
  float bank = n.d > 0 ? 0.62f * smooth(0.6f, 5.0f, a) + 0.13f * std::max(0.f, a - 3) : -0.28f * smooth(0.3f, 1.8f, a) + 0.75f * smooth(2.2f, 7, a) + 0.07f * std::max(0.f, a - 5); return n.y - 0.035f + t * (bank + e) + 0.02f * noise(V3(x * 2.2f, z * 2.2f, 1)) * t;
}
static float asphaltH(V3 p) { float a = noise(V3(p.x * 95, p.y * 95, 0)), b = noise(V3(p.x * 210, p.y * 210, 3)); return 0.0016f * std::max(a, -0.2f) + 0.0007f * b; }
void sceneRoad(Scene& s) {
  Rng r(19); Frame I{V3(1, 0, 0), V3(0, 1, 0), V3(0, 0, 1), V3(0)};
  path.clear(); side.clear(); arc.clear(); float L = 0;
  { float z = 8; V3 last(cx(z), cy(z), z); while (path.size() < 460) { path.push_back(last); arc.push_back(L); float dz = 0.35f; V3 a(cx(z - dz), cy(z - dz), z - dz); V3 t = norm(a - last); if (t.x < -0.80f) t = norm(V3(-0.80f, t.y, -0.6f)); V3 nx = last + t * 0.4f; side.push_back(norm(V3(-t.z, 0, t.x))); L += 0.4f; z = nx.z; last = V3(nx.x, cy(z), z); } }
  Mesh* rd = new Mesh; int N = int(path.size()) - 1; addGrid(*rd, N, 28, ASPHALT, 0, [&](float u, float v) { int i = int(u * N + 0.5f); float w = (v * 2 - 1) * HW, edge = std::fabs(v * 2 - 1) > 0.99f ? 0.035f * noise(V3(i * 0.31f, v * 5, 2)) : 0; return path[i] + side[i] * (w + edge) + V3(0, 0.05f * (1 - sq(w / HW)) + 0.008f * noise(V3(i * 0.09f, w * 0.7f, 5)), 0); }, [&](float u, float v) { return V3(arc[int(u * N + 0.5f)], (v * 2 - 1) * HW, 0); }); s.w.add(s.w.addMesh(rd), I);
  Mesh* g = new Mesh; addTerrain(*g, -95, -150, 60, 9, 520, 530, GROUND, ground); s.w.add(s.w.addMesh(g), I);
  // trees
  int la[5], bc[3]; for (int i = 0; i < 5; i++) { ConOpt c; c.H = 23 + 1.2f * i; c.R = 3.4f + 0.3f * (i % 3); c.whorls = 56 + 2 * i; c.droop = 0.35f + 0.18f * (i % 3); c.base = 0.05f + 0.05f * (i % 3); c.trunkR = 0.24f; c.irregular = 0.35f; Mesh* m = new Mesh; Rng k(40 + i); conifer(*m, c, BARK, i < 4 ? LARCH : SPRUCE, k); la[i] = s.w.addMesh(m); }
  for (int i = 0; i < 3; i++) { CrownOpt c; c.height = 7.0f + i; c.trunk = 1.3f; c.rx = 2.7f; c.ry = 3.0f; c.points = 3000; c.step = 0.16f; c.infl = 1.1f; c.kill = 0.36f; c.limbs = 9; c.gnarl = 0.6f; c.iters = 160; Skel k = growTree(c, 80 + i); finishSkel(k, 0.0045f, 2.25f); Mesh* m = new Mesh; Rng t(90 + i); skelMesh(k, *m, BARK, t, 9); foliage(k, *m, BEECH, t, 5, 0.075f, 0.014f, 0.20f, 0.35f, 0.85f); bc[i] = s.w.addMesh(m); }
  auto tree = [&](int m, float x, float z, float sc) { s.w.place(m, V3(x, ground(x, z) - 0.15f, z), r.r(0, 7), sc, r.f(), norm(V3(r.g() * 0.02f, 1, r.g() * 0.02f)), r.f() < 0.5f); };
  std::vector<V3> put; auto ok = [&](float x, float z, float md) { for (auto& p : put) if (sq(p.x - x) + sq(p.z - z) < md * md) return false; put.push_back(V3(x, 0, z)); return true; };
  for (int i = 0; i < 9000; i++) { float z = r.r(-145, 1), x = r.r(-90, 55); Near n = nearest(x, z); float a = std::fabs(n.d) - HW; if (a < 3.1f || a > 46 || (a > 24 && r.f() < 0.5f)) continue; if (z > -4.5f && a < 5) continue; if (!ok(x, z, a < 8 ? 2.6f : 3.0f)) continue; bool dark = noise(V3(x * 0.05f, z * 0.05f, 7)) + r.g() * 0.18f > (n.d < 0 ? 0.02f : 0.22f); tree(dark ? la[4] : la[r.i(4)], x, z, r.r(0.72f, 1.05f) * (n.d > 0 ? 0.86f : 1.0f)); }
  for (int i = 0; i < 260; i++) { float z = r.r(-135, -7), x = r.r(-80, 40); Near n = nearest(x, z); float a = std::fabs(n.d) - HW; if (a < 2.4f || a > 7.5f || !ok(x, z, 1.7f)) continue; tree(bc[r.i(3)], x, z, r.r(0.35f, 0.85f)); }
  // fallen leaves and tired grass on the verges, a few leaves on the road
  Mesh* lt = new Mesh; for (int i = 0; i < 2600; i++) { float a = r.r(0, 7), l = r.r(0.03f, 0.065f); V3 d = norm(V3(std::cos(a), r.r(-0.25f, 0.5f), std::sin(a))), sv = norm(cross(d, norm(V3(r.g() * 0.45f, 1, r.g() * 0.45f)))); quickLeaf(*lt, V3(r.r(-1, 1), r.r(0.0f, 0.035f), r.r(-1, 1)), d, sv, l, l * 0.6f, LITTER, r.f()); } int li = s.w.addMesh(lt);
  Mesh* gr = new Mesh; grassPatch(*gr, 0.9f, 420, 0.24f, 0.006f, 1.0f, GRASS, r, 4); int gi = s.w.addMesh(gr);
  for (int i = 0; i < 7000; i++) { float z = -std::pow(r.f(), 1.5f) * 75 + 4, x = r.f() < 0.25f ? r.r(-7, 6) : r.r(-34, 22); Near n = nearest(x, z); float a = std::fabs(n.d) - HW; if (a < 0.55f || a > 9) continue; s.w.place(li, V3(x, ground(x, z), z), r.r(0, 7), r.r(0.9f, 1.15f), r.f()); }
  for (int i = 0; i < 14000; i++) { float z = -std::pow(r.f(), 1.5f) * 80 + 4, x = r.f() < 0.25f ? r.r(-7, 6) : r.r(-38, 22); Near n = nearest(x, z); float a = std::fabs(n.d) - HW; if (a < 0.35f || a > 6 || noise(V3(x * 0.7f, z * 0.7f, 6)) + 0.35f * std::exp(-sq(a - 0.8f)) < 0.10f) continue; s.w.place(gi, V3(x, ground(x, z), z), r.r(0, 7), r.r(0.55f, 1.2f), r.f()); }
  Mesh* rl = new Mesh; for (int i = 0; i < 5200; i++) { int k = r.i(int(path.size() * 0.42f)); float e = r.f() < 0.80f ? 1 - std::fabs(r.g()) * 0.10f : r.f(), w = HW * e * (r.f() < 0.5f ? -1 : 1), a = r.r(0, 7), l = r.r(0.03f, 0.065f); V3 p = path[k] + side[k] * w + V3(r.g() * 0.2f, 0.05f * (1 - e * e) + 0.007f, r.g() * 0.2f), d = norm(V3(std::cos(a), r.r(0, 0.3f), std::sin(a))), sv = norm(cross(d, norm(V3(r.g() * 0.3f, 1, r.g() * 0.3f)))); quickLeaf(*rl, p, d, sv, l, l * 0.6f, LITTER, r.f()); } s.w.add(s.w.addMesh(rl), I);
  s.eye = V3(0.35f, 1.55f, 3.2f); s.at = V3(-0.75f, 1.62f, -6); s.fov = 52; s.shiftY = 0.10f; s.focus = 13; s.aperture = 0.006f;
  s.sunDir = norm(V3(-0.5f, 0.75f, -0.45f)); s.sunCol = V3(0.55f, 0.50f, 0.44f); s.sunRad = 0.16f; s.bounces = 5; s.fogD = 0.0021f; s.fogH = 60; s.fogAmb = V3(0.50f, 0.52f, 0.52f) * 0.85f;
  s.sky = [](V3 d) { float e = std::max(d.y, 0.f), k = 1 / (e + 0.25f), n = fbm2(d.x * k * 1.4f, d.z * k * 1.4f, 6, 0.55f, 9), n2 = fbm2(d.x * k * 1.4f - 0.05f, d.z * k * 1.4f - 0.08f, 5, 0.55f, 9); V3 c = mix(V3(0.42f, 0.47f, 0.50f), V3(0.95f, 0.96f, 0.95f), sat(0.55f + 1.0f * n + (n - n2) * 1.8f)); return c * mix(0.85f, 1.25f, smooth(0, 0.8f, e)); };
  s.shade = [](Surf& q) {
    switch (q.mat) {
      case ASPHALT: { float x = q.t.x, w = q.t.y, big = fbm2(x * 0.22f, w * 0.5f, 5, 0.55f, 2), tr = std::exp(-sq((std::fabs(w) - 0.75f) / 0.32f)) + std::exp(-sq((std::fabs(w) - 2.05f) / 0.32f)); float st = noise(V3(x * 95, w * 95, 0)), g = hashf(int(std::floor(x * 160)), int(std::floor(w * 160)));
        V3 c = mix(V3(0.050f, 0.050f, 0.052f), V3(0.085f, 0.083f, 0.080f), sat(0.45f + 0.9f * big + 0.35f * tr)); c *= 0.72f + 0.55f * sat(0.4f + st) + 0.35f * (g > 0.86f) * (q.dist < 14); float wet = smooth(0.02f, 0.40f, fbm2(x * 0.16f + 4, w * 0.8f, 4, 0.5f, 8) + 0.16f * tr);
        Cell cl = worley(V3(x * 0.75f + 0.25f * noise(V3(x * 2.5f, w * 2.5f, 1)), w * 0.95f + 0.25f * noise(V3(x * 2.5f, w * 2.5f, 4)), 0.5f)); float cr = 0.75f * smooth(0.013f, 0.004f, (cl.d2 - cl.d1) + 0.004f * noise(V3(x * 30, w * 30, 2))) * smooth(0.0f, 0.2f, noise(V3(x * 0.13f, w * 0.3f, 12))); float seam = smooth(0.020f, 0.008f, std::fabs(w - 0.06f - 0.03f * noise(V3(x * 0.8f, 0, 3)))); cr = std::max(cr, 0.8f * seam); c = mix(c, V3(0.016f), 0.85f * cr);
        float ln = smooth(0.068f, 0.056f, std::fabs(std::fabs(w) - 2.52f)); float wear = smooth(-0.32f, 0.02f, noise(V3(x * 7, w * 26, 5)) * 0.6f + 0.45f * noise(V3(x * 60, w * 60, 8)) + 0.12f); c = mix(c, V3(0.56f, 0.55f, 0.52f) * (0.85f + 0.2f * big), ln * wear * 0.92f); c = mix(c, V3(0.14f, 0.085f, 0.04f), 0.5f * smooth(2.5f, 2.85f, std::fabs(w) + 0.25f * noise(V3(x * 1.4f, w * 3, 9))));
        q.alb = c * mix(1.0f, 0.62f, wet); q.spec = 0.04f; q.rough = mix(0.62f, 0.33f, wet); if (q.dist < 30) bump(q, asphaltH, 0.0012f + q.dist * 0.0004f, mix(1.0f, 0.45f, wet)); break; }
      case GROUND: { float n = fbm2(q.p.x * 0.5f, q.p.z * 0.5f, 5), f = noise(q.p * 18.f); q.alb = mix(V3(0.085f, 0.045f, 0.022f), V3(0.19f, 0.098f, 0.040f), sat(0.5f + n + 0.35f * f)); q.alb = mix(q.alb, V3(0.10f, 0.095f, 0.035f), 0.5f * smooth(0.05f, 0.35f, fbm2(q.p.x * 0.8f + 9, q.p.z * 0.8f, 4))); q.spec = 0; break; }
      case BARK: shadeBark(q, V3(0.040f, 0.030f, 0.026f), V3(0.155f, 0.115f, 0.095f)); break;
      case LARCH: { float k = 0.45f * q.seed + 0.55f * q.iseed; V3 c = mix(V3(0.165f, 0.062f, 0.018f), V3(0.33f, 0.150f, 0.032f), k); c = mix(c, V3(0.12f, 0.105f, 0.03f), 0.5f * smooth(0.8f, 1.0f, seedf(q.iseed, 3))); q.alb = c * 0.85f; q.trans = c * 0.75f; q.spec = 0.03f; q.rough = 0.5f; break; }
      case SPRUCE: { V3 c = mix(V3(0.020f, 0.030f, 0.015f), V3(0.045f, 0.056f, 0.022f), 0.5f * q.seed + 0.5f * q.iseed); q.alb = c; q.trans = c * 0.5f; q.spec = 0.035f; q.rough = 0.5f; break; }
      case BEECH: { float k = 0.6f * q.seed + 0.4f * q.iseed; V3 c = mix(V3(0.21f, 0.075f, 0.022f), V3(0.40f, 0.20f, 0.045f), k); q.alb = c * 0.8f; q.trans = c * V3(0.95f, 0.85f, 0.6f); q.spec = 0.04f; q.rough = 0.42f; break; }
      case LITTER: { V3 c = mix(V3(0.15f, 0.060f, 0.024f), V3(0.42f, 0.20f, 0.060f), q.seed * q.seed * 0.7f + 0.3f * q.iseed); q.alb = c; q.trans = c * 0.25f; q.spec = 0.05f; q.rough = 0.40f; break; }
      default: { V3 c = mix(V3(0.11f, 0.125f, 0.035f), V3(0.29f, 0.23f, 0.10f), q.seed); q.alb = c; q.trans = c * 0.6f; q.spec = 0.03f; q.rough = 0.5f; }
    }
  };
}
