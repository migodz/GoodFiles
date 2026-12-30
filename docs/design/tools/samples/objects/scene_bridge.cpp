// A timber suspension footbridge over a wooded gorge, mountain behind. Units: metres.
#include "plants.h"
#include "scenes.h"
#include "terrain.h"
#include "tex.h"
enum { DECK, RAIL, TOWER, STEEL, NAIL, BARK, LEAF, NEEDLE, FARN, GROUND, ROCK, LITTER };
static const float Z0 = 2.6f, Z1 = -46, ZM = (Z0 + Z1) / 2, HL = (Z0 - Z1) / 2;
static float deckY(float z) { return -0.62f * (1 - sq((z - ZM) / HL)); }
static float cableY(float z) { return 1.30f + 4.35f * sq((z - ZM) / HL); }
static float ground(float x, float z) {
  float n = fbm2(x * 0.03f, z * 0.03f, 4, 0.5f, 3), gorge = smooth(6, -13, z) * smooth(-49.5f, -38, z), y = -14 * gorge - 0.3f;
  if (z < -48) y += 0.045f * (-48 - z) + 0.00016f * sq(std::min(-48 - z, 260.f));
  y += 0.13f * std::max(0.f, std::fabs(x) - 9) * smooth(-30, -60, z) + n * 2.2f * smooth(3, 12, std::fabs(x) + std::max(0.f, -52 - z)); return y;
}
static float hills(float x, float z) {  // wooded foothills between the gorge and the mountain
  float d = -z, y = ground(x, z) * smooth(420, 240, d); float side = std::fabs(x + 40) / (0.42f * d + 60); return y + smooth(220, 1150, d) * (34 + 170 * fbm2(x * 0.0021f + 3, z * 0.0021f, 5, 0.5f, 6) + 110 * side * side);
}
void sceneBridge(Scene& s) {
  Rng r(77); Frame I{V3(1, 0, 0), V3(0, 1, 0), V3(0, 0, 1), V3(0)}; Mesh* b = new Mesh;
  // deck: loose planks on two stringers
  const float pitch = 0.152f; int np = int((Z0 + 1.2f - Z1 + 0.8f) / pitch);
  for (int i = 0; i < np; i++) {
    float z = Z0 + 1.2f - i * pitch, zz = clampf(z, Z1, Z0), sl = (deckY(zz - 0.05f) - deckY(zz + 0.05f)) / 0.1f; float w = 0.0695f * r.r(0.975f, 1.012f); Frame f; f.z = norm(V3(r.g() * 0.0035f, sl + r.g() * 0.010f, -1) * -1.f); f.x = norm(V3(1, r.g() * 0.0022f, f.z.x * -1)); f.y = cross(f.z, f.x); f.x = cross(f.y, f.z);
    f.o = V3(r.g() * 0.010f, deckY(zz) - 0.022f + r.g() * 0.0022f, z); float sd = r.f(); addBox(*b, f, V3(0.99f + r.r(-0.02f, 0.015f), 0.022f, w), 0.0055f, DECK, sd, V3(r.r(-50, 50), 0, 0));
    for (float x : {-0.70f, 0.70f}) for (float q : {-0.036f, 0.036f}) { V3 c = f.pt(V3(x + r.g() * 0.006f, 0.0215f, q + r.g() * 0.004f)); addTube(*b, {c, c + f.y * 0.0015f}, {0.0062f, 0.0052f}, 8, NAIL, r.f(), true); }
  }
  auto along = [&](float x, float y, float hw, float hh, float bev, float step, int mat) { for (float z = Z0 + 0.6f; z > Z1; z -= step) { float e = std::max(z - step + 0.006f, Z1), q0 = clampf(z, Z1, Z0), q1 = clampf(e, Z1, Z0); addBeam(*b, V3(x + r.g() * 0.003f, deckY(q0) + y + r.g() * 0.002f, z), V3(x + r.g() * 0.003f, deckY(q1) + y + r.g() * 0.002f, e), hw, hh, bev, mat, r); } };
  for (int sg = -1; sg <= 1; sg += 2) {
    float X = sg * 0.985f; along(sg * 0.845f, 0.048f, 0.044f, 0.040f, 0.010f, 3.0f, RAIL); along(sg * 0.7f, -0.13f, 0.05f, 0.08f, 0.006f, 4.0f, RAIL);
    along(X, 1.075f, 0.062f, 0.019f, 0.007f, 3.0f, RAIL); along(X, 1.012f, 0.021f, 0.042f, 0.006f, 3.0f, RAIL); along(X, 0.145f, 0.021f, 0.042f, 0.006f, 3.0f, RAIL);
    for (float z = Z0 + 0.4f; z > Z1; z -= 0.118f) { float q = clampf(z, Z1, Z0), y = deckY(q); addBeam(*b, V3(X - sg * 0.034f + r.g() * 0.002f, y + 0.085f + r.g() * 0.006f, z + r.g() * 0.004f), V3(X - sg * 0.034f + r.g() * 0.002f, y + 1.035f + r.g() * 0.005f, z + r.g() * 0.005f), 0.0215f, 0.0115f, 0.003f, RAIL, r, V3(float(sg), 0, 0)); }
    for (float z = Z0 - 0.75f; z > Z1; z -= 1.5f) { float y = deckY(z); addBeam(*b, V3(X + sg * 0.062f, y - 0.24f, z), V3(X + sg * 0.062f + r.g() * 0.004f, y + 1.056f, z + r.g() * 0.006f), 0.042f, 0.042f, 0.007f, RAIL, r, V3(1, 0, 0));
      if (sg > 0) addBeam(*b, V3(-1.32f, y - 0.24f, z), V3(1.32f, y - 0.24f, z), 0.055f, 0.07f, 0.008f, RAIL, r); addTube(*b, {V3(sg * 1.24f, y - 0.32f, z), V3(sg * 1.225f, cableY(z), z)}, {0.006f, 0.006f}, 8, STEEL, r.f()); addTube(*b, {V3(sg * 1.225f, cableY(z) - 0.055f, z), V3(sg * 1.225f, cableY(z) + 0.035f, z)}, {0.036f, 0.036f}, 10, STEEL, r.f(), true);
      addBeam(*b, V3(sg * 1.28f, y - 0.2f, z), V3(X + sg * 0.09f, y + 0.72f, z), 0.024f, 0.030f, 0.005f, RAIL, r, V3(0, 0, 1)); }
    std::vector<V3> cp; std::vector<float> cr; for (int i = 0; i <= 90; i++) { float z = mix(Z0, Z1, i / 90.f); cp.push_back(V3(sg * 1.225f, cableY(z), z)); cr.push_back(0.021f); } cp.insert(cp.begin(), V3(sg * 1.225f, 0, Z0 + 8)); cr.push_back(0.021f); cp.push_back(V3(sg * 1.225f, 0, Z1 - 9)); cr.push_back(0.021f); addTube(*b, cp, cr, 10, STEEL, 0.5f);
    // far tower
    addBeam(*b, V3(sg * 1.22f, -4, Z1 - 0.15f), V3(sg * 1.20f, 5.75f, Z1 - 0.15f), 0.125f, 0.125f, 0.015f, TOWER, r, V3(1, 0, 0)); addBeam(*b, V3(sg * 1.18f, 3.0f, Z1 - 0.15f), V3(-sg * 1.18f, 4.9f, Z1 - 0.15f + sg * 0.05f), 0.05f, 0.07f, 0.01f, TOWER, r);
  }
  addBeam(*b, V3(-1.65f, 5.35f, Z1 - 0.15f), V3(1.65f, 5.35f, Z1 - 0.15f), 0.10f, 0.13f, 0.015f, TOWER, r); addBeam(*b, V3(-1.35f, 2.85f, Z1 - 0.15f), V3(1.35f, 2.85f, Z1 - 0.15f), 0.08f, 0.10f, 0.012f, TOWER, r);
  s.w.add(s.w.addMesh(b), I);
  // litter against the kerbs
  Mesh* li = new Mesh; for (int i = 0; i < 520; i++) { float z = -std::pow(r.f(), 1.4f) * 26 + 1.5f, x = r.f() < 0.72f ? (r.f() < 0.5f ? -1 : 1) * (0.79f - std::fabs(r.g()) * 0.06f) : r.r(-0.75f, 0.75f); float a = r.r(0, 7), L = r.r(0.018f, 0.045f); V3 d = norm(V3(std::cos(a), r.r(-0.05f, 0.25f), std::sin(a))), sv = norm(cross(d, norm(V3(r.g() * 0.3f, 1, r.g() * 0.3f)))); if (r.f() < 0.5f) sv = sv * 0.18f; quickLeaf(*li, V3(x, deckY(z) + 0.004f, z), d, sv, L, L * 0.6f, LITTER, r.f()); } s.w.add(s.w.addMesh(li), I);
  // ground, foothills and mountain
  Mesh* g = new Mesh; addTerrain(*g, -160, -430, 160, 12, 260, 340, GROUND, [](float x, float z) { return ground(x, z) + (z < -300 ? hills(x, z) - ground(x, z) : 0); }); s.w.add(s.w.addMesh(g), I);
  Mesh* h2 = new Mesh; addTerrain(*h2, -1500, -1900, 1500, -240, 300, 200, GROUND, hills); s.w.add(s.w.addMesh(h2), I);
  HMap M(1300, 900, 5.2f); const float mx = -3380, mz = -1500; for (int j = 0; j < M.H; j++) for (int i = 0; i < M.W; i++) { float x = mx + i * M.cell, z = mz - j * M.cell, wx = x + 260 * fbm2(x * 0.0011f, z * 0.0011f, 4, 0.5f, 31), wz = z + 260 * fbm2(x * 0.0011f + 7, z * 0.0011f, 4, 0.5f, 35);
    auto pk = [&](float cx, float cz, float h, float rx, float rz) { float d = std::sqrt(sq((wx - cx) / rx) + sq((wz - cz) / rz)); return h * std::pow(std::max(0.f, 1 - d), 1.25f) + h * 0.10f * std::exp(-d * d * 40); };
    float y = std::max(std::max(pk(170, -4150, 1560, 1900, 2300), pk(-820, -4300, 1180, 1500, 2000)), std::max(pk(1500, -4500, 1150, 1700, 2100), pk(-2200, -4500, 1020, 1600, 2000))); y += (260 * ridged(wx * 0.0016f, wz * 0.0016f, 6, 11) - 90) * smooth(0, 500, y) + 26 * fbm2(x * 0.01f, z * 0.01f, 4); M.at(i, j) = y + 40; }
  M.erode(420000, 5, 1.0f); Mesh* mt = new Mesh; M.mesh(*mt, mx, mz, 0, ROCK); s.w.add(s.w.addMesh(mt), I);
  // conifers, broad-leaved trees
  int con[5], lf[4], fc[5]; for (int i = 0; i < 5; i++) { ConOpt c; c.H = 20 + 1.5f * i; c.R = 3.3f + 0.25f * (i % 3); c.whorls = 58 + 3 * i; c.droop = 0.45f + 0.15f * (i % 4); c.base = i == 2 ? 0.2f : 0.08f; Mesh* m = new Mesh; Rng q(500 + i); conifer(*m, c, BARK, NEEDLE, q); con[i] = s.w.addMesh(m); }
  for (int i = 0; i < 4; i++) { CrownOpt c; c.height = 11 + i; c.trunk = 2.6f + 0.6f * i; c.rx = 3.6f + 0.35f * i; c.ry = 4.4f + 0.3f * i; c.points = 5200; c.step = 0.2f; c.infl = 1.3f; c.kill = 0.42f; c.limbs = 9; c.gnarl = 0.7f; c.iters = 200; Skel k = growTree(c, 60 + i); finishSkel(k, 0.006f, 2.3f); Mesh* m = new Mesh; Rng q(700 + i); skelMesh(k, *m, BARK, q, 10); foliage(k, *m, LEAF, q, 7, 0.085f, 0.022f, 0.30f, 0.25f); lf[i] = s.w.addMesh(m); }
  for (int i = 0; i < 5; i++) { Mesh* m = new Mesh; Rng q(900 + i); farConifer(*m, 17 + i * 1.5f, 2.5f + 0.25f * i, 26, BARK, FARN, q); fc[i] = s.w.addMesh(m); }
  auto con1 = [&](float x, float z, float top) { int k = r.i(5); float g0 = ground(x, z), sc = (top - g0) / (20 + 1.5f * k); s.w.place(con[k], V3(x, g0 - 0.3f, z), r.r(0, 7), sc, r.f(), norm(V3(r.g() * 0.02f, 1, r.g() * 0.02f)), r.f() < 0.5f); };
  auto lf1 = [&](float x, float z, float H) { int k = r.i(4); s.w.place(lf[k], V3(x, ground(x, z) - 0.2f, z), r.r(0, 7), H / (11 + k), r.f(), norm(V3(r.g() * 0.04f, 1, r.g() * 0.04f)), r.f() < 0.5f); };
  con1(-8.5f, -21, 8.5f); con1(-12, -29, 13); con1(-9.5f, -37, 11); con1(-16, -36, 15); con1(-7.2f, -46, 9); con1(-13, -52, 19); con1(9.5f, -40, 8.0f); con1(13.5f, -47, 14); con1(8.6f, -54, 13.5f); con1(17, -54, 19); con1(-20, -48, 19); con1(22, -46, 15);
  lf1(-6.4f, -14, 13.5f); lf1(8.2f, -26, 15.5f); lf1(6.9f, -48, 9.5f); lf1(-5.8f, -53, 9); lf1(4.7f, -57, 8.0f); lf1(-3.8f, -63, 7.6f); lf1(12, -33, 15); lf1(-11, -44, 14);
  for (int i = 0; i < 1500; i++) { float z = -r.r(52, 330), x = r.r(-0.62f, 0.62f) * (14 - z); float c = std::fabs(x) / (0.10f * -z + 1.0f); if (z > -70 && std::fabs(x) < 3) continue; float tall = mix(8.5f, 23, smooth(0.5f, 2.6f, c)); if (r.f() < mix(0.75f, 0.30f, smooth(0.6f, 2.2f, c)) * smooth(-240, -120, z)) lf1(x, z, std::min(tall, 14.f) * r.r(0.75f, 1.05f)); else con1(x, z, ground(x, z) + tall * r.r(0.65f, 1.1f)); }
  for (int i = 0; i < 1500; i++) { float z = -r.r(8, 130), x = r.r(-0.62f, 0.62f) * (16 - z); if (z < -46 && std::fabs(x) < 1.6f && z > -75) continue; if (z > -48 && std::fabs(x) < 3.5f) continue; lf1(x, z, r.r(1.3f, 3.6f)); }  // undergrowth
  for (int i = 0; i < 26000; i++) { float z = -std::exp(r.r(std::log(260.f), std::log(1500.f))), x = r.r(-0.56f, 0.56f) * -z; float y = z > -430 && std::fabs(x) < 150 && z > -300 ? ground(x, z) : hills(x, z); s.w.place(fc[r.i(5)], V3(x, y - 0.5f, z), r.r(0, 7), r.r(0.65f, 1.15f), r.f()); }
  s.eye = V3(0.10f, 1.60f + deckY(1.0f), 1.0f); s.at = s.eye + V3(-0.012f, -0.012f, -1); s.fov = 60; s.shiftY = -0.02f; s.focus = 7.0f; s.aperture = 0.0045f;
  s.sunDir = norm(V3(0.62f, 0.60f, -0.50f)); s.sunCol = V3(5.4f, 4.7f, 3.8f); s.sunRad = 0.006f; s.bounces = 5;
  s.fogD = 2.1e-4f; s.fogH = 900; s.fogY = 0; s.fogCol = [](V3 d) { float m = std::max(0.f, dot(d, norm(V3(0.62f, 0.2f, -0.50f)))); return mix(V3(0.52f, 0.63f, 0.78f), V3(0.95f, 0.88f, 0.78f), 0.45f * m * m * m) * 0.95f; };
  s.sky = [](V3 d) { float e = std::max(d.y, 0.f), k = 1 / (e + 0.12f); V3 c = mix(V3(0.86f, 0.92f, 0.96f), V3(0.30f, 0.50f, 0.86f), std::pow(smooth(0, 0.75f, e), 0.8f)); float w = fbm2(d.x * k * 0.5f, d.z * k * 0.5f, 3, 0.5f, 2), n = fbm2(d.x * k * 0.7f + w, d.z * k * 1.0f + 5, 6, 0.55f, 14); c = mix(c, V3(1.02f, 1.0f, 0.98f), 0.72f * smooth(0.0f, 0.42f, n + 0.08f)); float m = std::max(0.f, dot(d, norm(V3(0.62f, 0.60f, -0.50f)))); return c + V3(1.0f, 0.85f, 0.65f) * (0.6f * std::pow(m, 12.f)); };
  s.shade = [](Surf& q) {
    switch (q.mat) {
      case DECK: { shadeWood(q, WoodLook{V3(0.385f, 0.345f, 0.295f), V3(0.185f, 0.160f, 0.130f), V3(0.115f, 0.088f, 0.066f), 1.7f}); float x = std::fabs(q.p.x), n = fbm2(q.p.x * 3, q.p.z * 3, 4, 0.5f, 5); q.alb *= mix(1.10f, 0.78f, smooth(0.25f, 0.85f, x + 0.35f * n));
        for (float nx : {-0.70f, 0.70f}) { float d = std::fabs(q.p.x - nx); q.alb = mix(q.alb, q.alb * V3(0.42f, 0.30f, 0.24f), 0.85f * std::exp(-sq(d / 0.030f)) * std::exp(-sq((std::fabs(q.t.z) - 0.036f) / 0.009f)) * (0.4f + 0.6f * seedf(q.seed, 5))); }
        float ms = smooth(0.18f, 0.5f, n + 0.35f * smooth(0.5f, 0.9f, x) + 0.25f * (seedf(q.seed, 6) - 0.5f)); q.alb = mix(q.alb, V3(0.075f, 0.085f, 0.035f), 0.55f * ms * smooth(0.45f, 0.8f, x)); q.rough = mix(0.60f, 0.45f, sat(0.5f + n)); break; }
      case RAIL: { shadeWood(q, WoodLook{V3(0.285f, 0.245f, 0.20f), V3(0.125f, 0.100f, 0.078f), V3(0.080f, 0.060f, 0.044f), 1.4f}); float n = fbm(q.p * 2.3f, 4); q.alb = mix(q.alb, V3(0.10f, 0.115f, 0.045f), 0.6f * smooth(0.10f, 0.42f, n + 0.15f * q.n.y)); break; }
      case TOWER: shadeWood(q, WoodLook{V3(0.24f, 0.20f, 0.165f), V3(0.13f, 0.105f, 0.08f), V3(0.08f, 0.06f, 0.045f), 1.5f}, 2); break;
      case STEEL: { float n = fbm(q.p * 9.f, 3); q.alb = mix(V3(0.10f, 0.095f, 0.09f), V3(0.14f, 0.075f, 0.045f), smooth(0, 0.4f, n)); q.spec = 0.25f; q.rough = 0.5f; break; }
      case NAIL: q.alb = V3(0.10f, 0.07f, 0.055f); q.spec = 0.2f; q.rough = 0.5f; break;
      case BARK: shadeBark(q, V3(0.055f, 0.043f, 0.034f), V3(0.19f, 0.165f, 0.14f)); break;
      case LEAF: { float k = 0.6f * q.seed + 0.4f * q.iseed; V3 c = mix(V3(0.075f, 0.125f, 0.022f), V3(0.185f, 0.215f, 0.035f), k); q.alb = c; q.trans = c * V3(1.25f, 1.35f, 0.7f); q.spec = 0.045f; q.rough = 0.42f; break; }
      case NEEDLE: { V3 c = mix(V3(0.022f, 0.040f, 0.016f), V3(0.055f, 0.080f, 0.026f), 0.55f * q.seed + 0.45f * q.iseed); c = mix(c, V3(0.09f, 0.115f, 0.035f), 0.25f * q.t.x); q.alb = c; q.trans = c * 0.65f; q.spec = 0.04f; q.rough = 0.45f; break; }
      case FARN: { V3 c = mix(V3(0.024f, 0.042f, 0.018f), V3(0.075f, 0.092f, 0.030f), q.iseed * 0.8f + 0.2f * q.seed); q.alb = c * mix(0.6f, 1.25f, q.t.x); q.trans = q.alb * 0.5f; q.spec = 0.02f; q.rough = 0.7f; break; }
      case GROUND: { float n = fbm2(q.p.x * 0.35f, q.p.z * 0.35f, 5); q.alb = mix(V3(0.055f, 0.070f, 0.022f), V3(0.13f, 0.115f, 0.055f), sat(0.5f + n)); q.spec = 0; break; }
      case LITTER: q.alb = mix(V3(0.20f, 0.12f, 0.05f), V3(0.34f, 0.24f, 0.08f), q.seed); q.trans = q.alb * 0.3f; break;
      default: { float h = q.p.y, sl = q.n.y, n = fbm2(q.p.x * 0.012f, q.p.z * 0.012f, 6, 0.55f, 2), f = fbm(q.p * 0.045f, 4); V3 rock = mix(V3(0.17f, 0.165f, 0.165f), V3(0.33f, 0.31f, 0.29f), sat(0.5f + 1.1f * f)); V3 wood = mix(V3(0.024f, 0.040f, 0.020f), V3(0.060f, 0.080f, 0.032f), sat(0.5f + 1.3f * f)), alp = V3(0.13f, 0.14f, 0.065f);
        V3 c = mix(alp, rock, smooth(0.86f, 0.66f, sl + 0.25f * n)); c = mix(wood, c, smooth(560, 760, h + 260 * n)); c = mix(c, V3(0.86f, 0.88f, 0.92f), smooth(900, 1080, h + 330 * n) * smooth(0.50f, 0.74f, sl + 0.22f * f)); q.alb = c; q.spec = 0; }
    }
  };
}
