// Old tarred timber post mills on a dry summer pasture. Units: metres.
#include "plants.h"
#include "scenes.h"
#include "tex.h"
enum { BOARD, TRIM, SAIL, ROOFB, STONE, IRON, GRASSD, SEEDH, GROUND, LEAFG, BARK, DARK };
static float ground(float x, float z) { return 1.15f * std::exp(-sq((x + 2.5f) / 15) - sq((z + 31) / 14)) + 0.35f * fbm2(x * 0.05f, z * 0.05f, 4, 0.5f, 3) + 0.05f * noise(V3(x * 0.8f, z * 0.8f, 2)) + 0.010f * std::max(0.f, -z - 30); }

// Local frame: +z is the front (sails), y up, origin on the ground under the post.
static Mesh* mill(uint64_t seed, float sailA) {
  Rng r(seed); Mesh* m = new Mesh; const float W = 1.72f, D = 1.95f, Y0 = 2.35f, H = 5.2f, taper = 0.10f; const float Y1 = Y0 + H; auto half = [&](float y) { return 1 - taper * (y - Y0) / H; };
  // trestle: stones, cross trees, quarter bars, post
  for (int i = 0; i < 4; i++) { float a = i * PI / 2 + PI / 4; V3 h(std::cos(a), 0, std::sin(a)); V3 c = h * 2.15f; for (int k = 0; k < 3; k++) { Frame f = randFrame(r, V3(h.z, r.g() * 0.05f, -h.x)); f.y = norm(V3(r.g() * 0.06f, 1, r.g() * 0.06f)); f.z = norm(cross(f.x, f.y)); f.x = cross(f.y, f.z); f.o = c + V3(r.g() * 0.03f, 0.02f + 0.19f * k, r.g() * 0.03f); addBox(*m, f, V3(0.33f, 0.095f, 0.30f) * r.r(0.88f, 1.05f), 0.045f, STONE, r.f(), V3(r.r(-9, 9))); }
    addBeam(*m, h * 1.95f + V3(0, 0.72f, 0), V3(0, 2.05f, 0) + h * 0.22f, 0.115f, 0.115f, 0.02f, TRIM, r); }
  for (int i = 0; i < 2; i++) { float a = i * PI / 2 + PI / 4; V3 h(std::cos(a), 0, std::sin(a)); addBeam(*m, h * -2.55f + V3(0, 0.62f + 0.22f * i, 0), h * 2.55f + V3(0, 0.62f + 0.22f * i, 0), 0.14f, 0.13f, 0.02f, TRIM, r); }
  addTube(*m, {V3(0, 0.5f, 0), V3(0, 3.2f, 0)}, {0.36f, 0.30f}, 20, TRIM, r.f());
  // floor frame and boarded body: vertical boards with small gaps, some lifted or short
  for (float x : {-W * 0.94f, -0.45f, 0.45f, W * 0.94f}) addBeam(*m, V3(x, Y0 - 0.02f, -D * 0.98f), V3(x, Y0 - 0.02f, D * 0.98f), 0.11f, 0.13f, 0.015f, TRIM, r);
  for (float z : {-D * 0.9f, 0.f, D * 0.9f}) addBeam(*m, V3(-W, Y0 + 0.12f, z), V3(W, Y0 + 0.12f, z), 0.10f, 0.10f, 0.015f, TRIM, r);
  { Frame f{V3(1, 0, 0), V3(0, 1, 0), V3(0, 0, 1), V3(0, Y0 + H * 0.5f, 0)}; addBox(*m, f, V3(W * 0.86f, H * 0.5f, D * 0.86f), 0.02f, DARK, 0); }
  auto gable = [&](float x) { return Y1 + 1.75f * std::pow(std::max(0.f, 1 - std::fabs(x) / (W * 0.98f)), 0.80f); };
  for (int side = 0; side < 4; side++) { bool front = side < 2; float sg = side % 2 ? -1.f : 1.f, span = front ? W : D; float x = -span; while (x < span - 0.02f) { float w = std::min(r.r(0.15f, 0.21f), span - x); float cx = x + w * 0.5f; x += w; float bot = Y0 - 0.16f - r.f() * 0.05f - (r.f() < 0.1f ? r.r(0, 0.08f) : 0), top = front ? gable(cx) - 0.03f : Y1 + 0.03f; float kb = 1.0f + 0.004f, kt = half(front ? Y1 : Y1); float lift = r.r(0.0f, 0.014f) + (r.f() < 0.06f ? 0.02f : 0), tw = r.g() * 0.004f;
      auto P = [&](float y, float xx) { float k = mix(kb, kt, sat((y - Y0) / H)); return front ? V3(xx * k, y, sg * (D * k + lift)) : V3(sg * (W * k + lift), y, xx * k); };
      V3 a = P(bot, cx), b = P(top, cx + tw); addBeam(*m, a, b, w * 0.5f - 0.0035f, 0.0135f, 0.004f, BOARD, r, front ? V3(0, 0, sg) : V3(sg, 0, 0));
      if (r.f() < 0.55f) { V3 o = front ? V3(0, 0, sg) : V3(sg, 0, 0), t = front ? V3(1, 0, 0) : V3(0, 0, 1); addBeam(*m, a + t * (w * 0.5f) + o * 0.016f, b + t * (w * 0.5f) + o * 0.016f, 0.024f, 0.008f, 0.003f, BOARD, r, o); } } }
  for (int sx = -1; sx <= 1; sx += 2) for (int sz = -1; sz <= 1; sz += 2) { float k = half(Y1); addBeam(*m, V3(sx * (W + 0.03f), Y0 - 0.18f, sz * (D + 0.03f)), V3(sx * (W * k + 0.03f), Y1 + 0.05f, sz * (D * k + 0.03f)), 0.055f, 0.055f, 0.01f, TRIM, r); }
  // rails across the boarding, a hatch, a small window, a door at the back
  for (float y : {Y0 + 1.75f, Y0 + 3.45f}) { float k = half(y); for (int sz = -1; sz <= 1; sz += 2) addBeam(*m, V3(-W * k, y, sz * (D * k + 0.035f)), V3(W * k, y, sz * (D * k + 0.035f)), 0.02f, 0.065f, 0.006f, TRIM, r); for (int sx = -1; sx <= 1; sx += 2) addBeam(*m, V3(sx * (W * k + 0.035f), y, -D * k), V3(sx * (W * k + 0.035f), y, D * k), 0.02f, 0.065f, 0.006f, TRIM, r); }
  { float k = half(Y0 + 2.6f); V3 c(W * k + 0.03f, Y0 + 2.6f, 0.65f); Frame f{V3(0, 1, 0), V3(1, 0, 0), V3(0, 0, -1), c}; addBox(*m, f, V3(0.30f, 0.018f, 0.24f), 0.004f, DARK, 0.2f); for (int q = -1; q <= 1; q += 2) { addBeam(*m, c + V3(0.02f, -0.34f, q * 0.27f), c + V3(0.02f, 0.34f, q * 0.27f), 0.035f, 0.022f, 0.005f, SAIL, r, V3(1, 0, 0)); addBeam(*m, c + V3(0.02f, q * 0.33f, -0.30f), c + V3(0.02f, q * 0.33f, 0.30f), 0.035f, 0.022f, 0.005f, SAIL, r, V3(1, 0, 0)); } addBeam(*m, c + V3(0.022f, 0, -0.27f), c + V3(0.022f, 0, 0.27f), 0.012f, 0.012f, 0.003f, SAIL, r, V3(1, 0, 0)); addBeam(*m, c + V3(0.022f, -0.32f, 0), c + V3(0.022f, 0.32f, 0), 0.012f, 0.012f, 0.003f, SAIL, r, V3(1, 0, 0)); }
  // roof boards run from ridge to eaves, bent over the ogee gable
  for (int sx = -1; sx <= 1; sx += 2) { float z = -D * 0.98f - 0.12f; while (z < D * 0.98f + 0.10f) { float w = r.r(0.15f, 0.20f), sn = r.f(), to = r.r(-50, 50), lf = r.r(0.0f, 0.012f); addGrid(*m, 14, 1, ROOFB, sn, [&](float u, float v) { float q = mix(0.0f, 1.10f, u); float x = q * W * 0.98f; float y = q <= 1 ? gable(x) : Y1 - (q - 1) * 1.1f; float zz = z + (sx > 0 ? v : 1 - v) * (w - 0.007f); return V3(sx * (x + 0.02f + u * 0.02f), y + 0.05f + lf, zz); }, [&](float u, float v) { return V3(u * 2.3f + to, 0, v * w); });
        addGrid(*m, 14, 1, ROOFB, sn, [&](float u, float v) { float q = mix(0.0f, 1.10f, u); float x = q * W * 0.98f; float y = q <= 1 ? gable(x) : Y1 - (q - 1) * 1.1f; float zz = z + (sx < 0 ? v : 1 - v) * (w - 0.007f); return V3(sx * (x + 0.02f + u * 0.02f), y + 0.028f + lf, zz); }, [&](float u, float v) { return V3(u * 2.3f + to, 0.02f, v * w); }); z += w; } }
  addBeam(*m, V3(0, gable(0) + 0.07f, -D - 0.15f), V3(0, gable(0) + 0.07f, D + 0.12f), 0.075f, 0.022f, 0.008f, TRIM, r);
  // windshaft, stocks and lattice sails
  V3 hub(0, Y1 + 0.35f, D * 0.9f + 0.62f), ax = norm(V3(0, 0.14f, 1)); addTube(*m, {hub - ax * 1.3f, hub + ax * 0.1f, hub + ax * 0.24f}, {0.19f, 0.19f, 0.15f}, 14, IRON, 0.3f, true); V3 ux(1, 0, 0), uy = cross(ax, ux);
  for (int k = 0; k < 2; k++) { float a = sailA + k * PI / 2; V3 d = ux * std::cos(a) + uy * std::sin(a), c = hub + ax * (0.03f + 0.15f * k); addBeam(*m, c - d * 5.75f, c + d * 5.75f, 0.070f, 0.080f, 0.012f, SAIL, r, ax);
    for (int s = -1; s <= 1; s += 2) { V3 e = d * float(s), t = norm(cross(ax, e)); const float R0 = 1.05f, R1 = 5.7f; int n = 17; auto pit = [&](float q) { return norm(t + ax * mix(0.42f, 0.10f, (q - R0) / (R1 - R0))); }; float w0 = -0.34f, w1 = 1.02f;
      for (int i = 0; i <= n; i++) { float q = mix(R0, R1, float(i) / n); V3 p = c + e * q, tt = pit(q); if (r.f() < 0.035f) continue; float sag = r.g() * 0.008f; addBeam(*m, p + tt * w0 + e * sag + ax * 0.085f, p + tt * (w1 + r.g() * 0.008f) - e * sag + ax * 0.085f, 0.019f, 0.013f, 0.003f, SAIL, r, ax); }
      for (float w : {w0 + 0.03f, 0.36f, 0.70f, w1 - 0.03f}) { for (int i = 0; i < 4; i++) { float q0 = mix(R0, R1, i / 4.f), q1 = mix(R0, R1, (i + 1) / 4.f); addBeam(*m, c + e * q0 + pit(q0) * w + ax * 0.11f, c + e * q1 + pit(q1) * w + ax * 0.11f, 0.016f, 0.011f, 0.003f, SAIL, r, ax); } } } }
  // tail pole and ladder at the back
  V3 tb(0, Y0 + 0.05f, -D), te(0.0f, 0.75f, -D - 5.4f); addBeam(*m, tb + V3(0, 0, 0.6f), te, 0.10f, 0.11f, 0.02f, TRIM, r); for (int s = -1; s <= 1; s += 2) addBeam(*m, V3(s * 0.42f, Y0 + 0.02f, -D - 0.05f), V3(s * 0.46f, 0.02f, -D - 2.75f), 0.035f, 0.095f, 0.008f, SAIL, r); for (int i = 0; i < 9; i++) { float t = (i + 0.6f) / 9.3f; V3 c = mix(V3(0, Y0 + 0.02f, -D - 0.05f), V3(0, 0.02f, -D - 2.75f), t); addBeam(*m, c - V3(0.43f, 0, 0), c + V3(0.43f, 0, 0), 0.095f, 0.017f, 0.005f, SAIL, r); }
  for (int s = -1; s <= 1; s += 2) { addBeam(*m, V3(s * 0.42f, Y0 + 0.95f, -D - 0.08f), V3(s * 0.47f, 0.95f, -D - 2.7f), 0.022f, 0.030f, 0.006f, SAIL, r); addBeam(*m, V3(s * 0.46f, 0.0f, -D - 2.62f), V3(s * 0.47f, 1.0f, -D - 2.62f), 0.028f, 0.028f, 0.006f, SAIL, r, V3(0, 0, 1)); addBeam(*m, V3(s * W * 0.93f, Y0 + 2.2f, -D * 0.95f), V3(s * 0.12f, 1.05f, -D - 4.6f), 0.035f, 0.045f, 0.008f, TRIM, r); }
  return m;
}
void sceneWindmill(Scene& s) {
  Rng r(61); Frame I{V3(1, 0, 0), V3(0, 1, 0), V3(0, 0, 1), V3(0)}; Mesh* g = new Mesh; addTerrain(*g, -140, -260, 140, 4, 480, 460, GROUND, ground); s.w.add(s.w.addMesh(g), I);
  int a = s.w.addMesh(mill(3, 0.70f)), b = s.w.addMesh(mill(9, 1.12f)); auto yawPlace = [&](int m, float x, float z, float yaw, float sc) { V3 fz(std::sin(yaw), 0, std::cos(yaw)), fx(fz.z, 0, -fz.x); s.w.add(m, Frame{fx * sc, V3(0, sc, 0), fz * sc, V3(x, ground(x, z) - 0.03f, z)}, r.f()); };
  yawPlace(a, -3.9f, -30.5f, 0.62f, 1.0f); yawPlace(b, 15.5f, -76, 0.46f, 1.0f);
  // dry pasture: short sward, taller tufts with seed heads
  Mesh* p1 = new Mesh; grassPatch(*p1, 1.0f, 1100, 0.17f, 0.0042f, 1.1f, GRASSD, r, 3); Mesh* p2 = new Mesh; grassPatch(*p2, 0.55f, 260, 0.46f, 0.0044f, 0.75f, GRASSD, r, 4);
  for (int i = 0; i < 60; i++) { V3 o(r.r(-0.3f, 0.3f), 0, r.r(-0.3f, 0.3f)), d(r.g() * 0.16f, 1, r.g() * 0.16f); float h = r.r(0.40f, 0.72f); V3 t = o + norm(d) * h, k = norm(d + V3(r.g() * 0.3f, 0, r.g() * 0.3f)); addTube(*p2, {o, mix(o, t, 0.5f), t}, {0.0013f, 0.0012f, 0.0009f}, 3, GRASSD, 0.9f); for (int q = 0; q < 22; q++) { V3 c = t + k * (0.10f * q / 22.f), e = norm(k * 1.2f + V3(r.g(), r.g(), r.g()) * 0.55f); quickLeaf(*p2, c, e, norm(cross(e, V3(r.g(), r.g(), r.g()))), 0.013f, 0.004f, SEEDH, r.f()); } }
  int i1 = s.w.addMesh(p1), i2 = s.w.addMesh(p2);
  for (int i = 0; i < 26000; i++) { float z = -2.0f - 88 * std::pow(r.f(), 1.55f), x = r.r(-0.52f, 0.52f) * (-z + 3); s.w.place(i1, V3(x, ground(x, z), z), r.r(0, 7), r.r(0.7f, 1.25f) * (z < -45 ? 1.5f : 1), sat(0.5f + 0.9f * fbm2(x * 0.22f, z * 0.22f, 3, 0.5f, 4) + r.g() * 0.08f)); }
  for (int i = 0; i < 9000; i++) { float z = -2.2f - 62 * std::pow(r.f(), 1.5f), x = r.r(-0.52f, 0.52f) * (-z + 3); if (noise(V3(x * 0.30f, z * 0.30f, 6)) + 0.4f * noise(V3(x * 1.1f, z * 1.1f, 9)) < 0.13f) continue; s.w.place(i2, V3(x, ground(x, z), z), r.r(0, 7), r.r(0.55f, 1.0f), r.f()); }
  // hedge and small trees along the horizon
  int tr[3]; for (int i = 0; i < 3; i++) { CrownOpt c; c.height = 6.5f + i; c.trunk = 1.3f; c.rx = 3.6f; c.ry = 3.0f; c.points = 2600; c.step = 0.22f; c.infl = 1.4f; c.kill = 0.5f; c.limbs = 8; c.iters = 120; Skel k = growTree(c, 30 + i); finishSkel(k, 0.008f, 2.3f); Mesh* m = new Mesh; Rng t(35 + i); skelMesh(k, *m, BARK, t, 8); foliage(k, *m, LEAFG, t, 16, 0.12f, 0.03f, 0.40f, 0.2f); tr[i] = s.w.addMesh(m); }
  for (int i = 0; i < 90; i++) { float z = -r.r(135, 215), x = r.r(-0.55f, 0.55f) * -z; if (noise(V3(x * 0.035f, 0, 5)) < -0.02f) continue; s.w.place(tr[r.i(3)], V3(x, ground(x, z) - 0.4f, z), r.r(0, 7), r.r(0.45f, 1.0f), r.f()); }
  s.w.place(tr[1], V3(17.5f, ground(17.5f, -62) - 0.5f, -62), 1.0f, 0.42f, 0.6f);
  s.eye = V3(0, ground(0, 0) + 1.25f, 0); s.at = s.eye + V3(0, 0, -1); s.shiftY = 0.46f; s.fov = 31.0f; s.focus = 29; s.aperture = 0.013f; s.bounces = 5;
  s.sunDir = norm(V3(0.72f, 0.62f, 0.34f)); s.sunCol = V3(3.6f, 3.3f, 2.75f); s.sunRad = 0.05f; s.fogD = 0.0008f; s.fogAmb = V3(0.80f, 0.84f, 0.86f);
  s.sky = [](V3 d) { float e = std::max(d.y, 0.f), k = 1 / (e + 0.20f), w = fbm2(d.x * k * 0.5f, d.z * k * 0.5f, 3, 0.5f, 4), n = fbm2(d.x * k * 0.8f + w, d.z * k * 1.3f, 6, 0.55f, 11), n2 = fbm2(d.x * k * 0.8f + w - 0.06f, d.z * k * 1.3f - 0.05f, 5, 0.55f, 11); V3 c = mix(V3(1.02f, 1.02f, 0.99f), V3(0.70f, 0.80f, 0.90f), smooth(0, 0.6f, e)); V3 cl = mix(V3(0.76f, 0.79f, 0.82f), V3(1.16f, 1.14f, 1.10f), sat(0.55f + (n - n2) * 3.0f)); return mix(c, cl, 0.75f * smooth(-0.15f, 0.3f, n)); };
  s.shade = [](Surf& q) {
    switch (q.mat) {
      case BOARD: { shadeWood(q, WoodLook{V3(0.078f, 0.076f, 0.070f), V3(0.030f, 0.030f, 0.029f), V3(0.022f, 0.020f, 0.018f), 1.6f}, 1.6f); float n = fbm(V3(q.t.x * 1.1f, q.t.z * 14, q.seed * 30), 4), k = smooth(0.05f, 0.42f, n + 0.22f * (seedf(q.seed, 7) - 0.4f)); q.alb = mix(q.alb, V3(0.185f, 0.175f, 0.155f) * (0.8f + 0.5f * q.seed), 0.75f * k); q.alb = mix(q.alb, V3(0.045f, 0.062f, 0.045f), 0.30f); q.rough = 0.52f; break; }
      case ROOFB: { shadeWood(q, WoodLook{V3(0.17f, 0.16f, 0.145f), V3(0.075f, 0.07f, 0.063f), V3(0.045f, 0.04f, 0.035f), 1.8f}, 1.6f); break; }
      case TRIM: { shadeWood(q, WoodLook{V3(0.125f, 0.115f, 0.10f), V3(0.052f, 0.047f, 0.042f), V3(0.035f, 0.030f, 0.026f), 1.8f}, 2.0f); break; }
      case SAIL: { shadeWood(q, WoodLook{V3(0.20f, 0.185f, 0.16f), V3(0.090f, 0.082f, 0.070f), V3(0.06f, 0.052f, 0.043f), 1.0f}, 1.2f); break; }
      case STONE: { float n = fbm(q.t * 7.f, 5); q.alb = mix(V3(0.15f, 0.145f, 0.135f), V3(0.33f, 0.32f, 0.30f), sat(0.5f + n)); q.alb = mix(q.alb, V3(0.30f, 0.27f, 0.12f), 0.5f * smooth(0.15f, 0.4f, fbm(q.t * 11.f + V3(4), 4))); q.spec = 0.02f; bump(q, [](V3 p) { return 0.02f * fbm(p * 9.f, 4); }, 0.006f); break; }
      case IRON: q.alb = V3(0.055f, 0.045f, 0.040f); q.spec = 0.12f; q.rough = 0.55f; break;
      case DARK: q.alb = V3(0.012f); q.spec = 0; break;
      case GRASSD: { float k = q.seed; V3 c = mix(V3(0.27f, 0.205f, 0.095f), V3(0.53f, 0.43f, 0.235f), k); c = mix(c, V3(0.17f, 0.185f, 0.060f), 0.70f * smooth(0.52f, 0.30f, q.iseed) * smooth(0.95f, 0.2f, k)); q.alb = c * mix(0.62f, 1.0f, q.t.x); q.trans = q.alb * 0.5f; q.spec = 0.04f; q.rough = 0.45f; break; }
      case SEEDH: q.alb = mix(V3(0.38f, 0.28f, 0.14f), V3(0.56f, 0.45f, 0.27f), q.seed); q.trans = q.alb * 0.5f; break;
      case LEAFG: { V3 c = mix(V3(0.040f, 0.062f, 0.020f), V3(0.10f, 0.125f, 0.038f), 0.5f * q.seed + 0.5f * q.iseed); q.alb = c; q.trans = c * 0.8f; q.rough = 0.45f; break; }
      case BARK: q.alb = V3(0.09f, 0.075f, 0.06f); break;
      default: { float n = fbm2(q.p.x * 0.4f, q.p.z * 0.4f, 5); q.alb = mix(V3(0.17f, 0.125f, 0.065f), V3(0.36f, 0.28f, 0.145f), sat(0.5f + n)); q.spec = 0; }
    }
  };
}
