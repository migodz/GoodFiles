// Red poppies above a blurred field, hills on the horizon. Units: centimetres.
#include "plants.h"
#include "scenes.h"
enum { PETAL, CORE, GREEN, HAIR, GRASS, SOIL, HILL, YELLOW, FARRED };

static void petal(Mesh& m, float yaw, float phiMax, float L, float p0, float curl, float ruffle, float lift, int res, Rng& r) {
  float q = r.r(0, 99), sd = r.f(), lean = r.g() * 0.10f, tear = r.r(-0.8f, 0.8f);
  auto fn = [&](float t, float v0) {
    float v = v0 * 2 - 1, ph = v * phiMax * (0.80f + 0.20f * smooth(0, 0.4f, t)), out = 1 - 0.20f * std::pow(std::fabs(v), 3.2f) + 0.10f * fbm2(v * 2.3f, q, 3) + 0.018f * noise(V3(v * 16, q, 1)) - 0.05f * std::exp(-sq((v - tear) / 0.05f));
    float s = t * out, dp = 0.42f * noise(V3(v * 1.15f, q, 7)) + lean * v, a0 = p0 + dp * 0.55f, cu = curl + 1.0f * ruffle * noise(V3(v * 2.1f, q, 3)) * (1 + 0.6f * ruffle);
    float x = 0, y = 0; const int K = 8; for (int k = 0; k < K; k++) { float w = s * (k + 0.5f) / K, a = a0 + cu * w * w; x += std::cos(a) * s / K; y += std::sin(a) * s / K; }
    float a = a0 + cu * s * s; V3 rd(std::cos(ph), 0, std::sin(ph)), nr = rd * -std::sin(a) + V3(0, std::cos(a), 0);
    // broad waves, then crinkles like tissue paper that fan out from the base
    float e = ruffle * 0.16f * s * s * noise(V3(v * 3.6f, s * 1.6f, q)); float c1 = 1 - std::fabs(noise(V3(v * 7.5f + 0.7f * noise(V3(v * 3, s * 5, q)), s * 2.0f, q + 5))) * 2, c2 = 1 - std::fabs(noise(V3(v * 17 + noise(V3(v * 6, s * 9, q)), s * 3.4f, q + 9))) * 2;
    e += (0.026f * c1 + 0.011f * c2) * smooth(0.05f, 0.5f, s) * (1.0f - 0.35f * smooth(0.8f, 1, s));
    V3 p = (rd * (x + 0.05f) + V3(0, y + lift, 0) + nr * e) * L; return rotAxis(p, V3(0, 1, 0), yaw);
  };
  addGrid(m, res, int(res * 1.4f), PETAL, sd, fn, [&](float t, float v) { return V3(t, v * 2 - 1, q); });
}
static void hairs(Mesh& m, const std::vector<V3>& p, const std::vector<float>& rad, int per, float L, Rng& r) {
  for (size_t i = 0; i + 1 < p.size(); i++) for (int k = 0; k < per; k++) { V3 d = norm(p[i + 1] - p[i]); Frame f = frameZ(d); float a = r.r(0, 7), t = r.f(); V3 s = f.x * std::cos(a) + f.y * std::sin(a), o = mix(p[i], p[i + 1], t) + s * (rad[i] * 0.95f), e = norm(s + V3(r.g(), r.g(), r.g()) * 0.22f + d * r.r(-0.2f, 0.35f)) * (L * r.r(0.5f, 1.2f)), w = norm(cross(e, V3(r.g(), r.g(), r.g()))) * 0.0085f; uint32_t v0 = m.vert(o - w, s, 0), v1 = m.vert(o + w, s, 0), v2 = m.vert(o + e, s, V3(1, 0, 0)); m.tri(v0, v1, v2, HAIR, r.f()); }
}
static void stem(Mesh& m, V3 from, V3 dir, float length, float sag, Rng& r, bool hair = true) {
  std::vector<V3> p; std::vector<float> rd; V3 q = from, d = norm(dir); int n = 34; for (int i = 0; i <= n; i++) { p.push_back(q); rd.push_back(0.105f + 0.0012f * i); d = norm(d + V3(r.g(), 0, r.g()) * 0.022f + V3(0, -sag, 0)); q += d * (length / n); } addTube(m, p, rd, 10, GREEN, r.f()); if (hair) hairs(m, p, rd, 26, 0.36f, r);
}
static Mesh* poppy(uint64_t seed, float open, float size, V3 stemDir) {
  Rng r(seed); Mesh* m = new Mesh; float p0 = mix(1.05f, 0.42f, open), cu = mix(-0.1f, -0.75f, open);
  for (int k = 0; k < 2; k++) petal(*m, k * PI + r.g() * 0.12f, 1.22f, size * r.r(0.97f, 1.06f), p0 - 0.10f, cu + r.g() * 0.18f, 1.0f, -0.02f, 72, r);
  for (int k = 0; k < 2; k++) petal(*m, PI / 2 + k * PI + r.g() * 0.12f, 1.05f, size * r.r(0.88f, 0.98f), p0 + 0.10f, cu + 0.15f + r.g() * 0.18f, 1.05f, 0.03f, 64, r);
  // ovary with a ribbed stigma disc, ringed by dark stamens
  addGrid(*m, 14, 24, CORE, 0.1f, [&](float u, float v) { float a = -v * 2 * PI, y = u * 0.95f, w = 0.36f * std::pow(std::sin(PI * (0.12f + 0.80f * u)), 0.7f); return V3(std::cos(a) * w, y, std::sin(a) * w); }, [](float u, float v) { return V3(0.5f, u, v); });
  addGrid(*m, 6, 48, CORE, 0.2f, [&](float u, float v) { float a = -v * 2 * PI, w = u * 0.42f; return V3(std::cos(a) * w, 0.97f - 0.12f * u * u + 0.03f * std::cos(a * 10) * u, std::sin(a) * w); }, [](float u, float v) { return V3(1.0f, u, v); });
  for (int i = 0; i < 150; i++) { float a = r.r(0, 7), e = r.r(0.35f, 1.35f), L = r.r(0.7f, 1.25f); V3 h(std::cos(a), 0, std::sin(a)), o = h * 0.24f + V3(0, 0.04f, 0), d = norm(h * std::cos(e) + V3(0, std::sin(e), 0)), t = o + d * L + V3(0, 0.12f * L, 0); addTube(*m, {o, o + d * (L * 0.5f), t}, {0.014f, 0.012f, 0.011f}, 4, CORE, 0.6f, false, V3(2, 0, 0)); for (int q = 0; q < 12; q++) m->T[m->T.size() - 1 - q] = V3(2, 0, 0);
    V3 ax = norm(V3(r.g(), r.g(), r.g())); addTube(*m, {t - ax * 0.075f, t - ax * 0.04f, t + ax * 0.04f, t + ax * 0.075f}, {0.018f, 0.044f, 0.044f, 0.016f}, 6, CORE, r.f(), false); for (int q = 0; q < 24; q++) m->T[m->T.size() - 1 - q] = V3(3, 0, 0); }
  stem(*m, V3(0, 0.02f, 0), stemDir, 46, 0.03f, r); return m;
}
static Mesh* bud(uint64_t seed, float stage) {  // nodding hairy bud, stage > 0 shows a red slit
  Rng r(seed); Mesh* m = new Mesh; std::vector<V3> p; std::vector<float> rd; V3 q(0, 0, 0), d = norm(V3(0.2f, 1, 0)); for (int i = 0; i < 12; i++) { p.push_back(q); rd.push_back(0.095f); float t = i / 11.f; d = norm(d + V3(0.42f, -0.02f - 0.30f * t, 0.02f)); q += d * 0.42f; } p.push_back(q + d * 0.06f); rd.push_back(0.11f);
  std::vector<V3> down; std::vector<float> rr; V3 z(0, 0, 0), e = norm(V3(-0.2f, -1, 0)); for (int i = 0; i < 34; i++) { down.push_back(z); rr.push_back(0.1f + 0.0012f * i); e = norm(e + V3(r.g(), 0, r.g()) * 0.02f + V3(0, -0.04f, 0)); z += e * 1.3f; } addTube(*m, down, rr, 9, GREEN, 0.4f); hairs(*m, down, rr, 26, 0.36f, r); addTube(*m, p, rd, 9, GREEN, 0.4f); hairs(*m, p, rd, 14, 0.34f, r);
  Frame f; f.z = d; f = frameZ(d); f.o = q; addGrid(*m, 26, 28, GREEN, 0.7f, [&](float u, float v) { float a = v * 2 * PI, w = 0.62f * std::pow(std::sin(PI * (0.04f + 0.93f * u)), 0.75f) * (1 + 0.05f * std::cos(2 * a)); return f.pt(V3(std::cos(a) * w, std::sin(a) * w, u * 1.9f - 0.05f)); }, [&](float u, float v) { return V3(u, std::fabs(v - 0.5f) < 0.045f * stage * std::sin(PI * u) ? 9.f : v * 8, 0); });
  std::vector<V3> bp; std::vector<float> br; for (int i = 0; i < 14; i++) { float u = (i + 0.5f) / 14; bp.push_back(f.pt(V3(0, 0, u * 1.9f - 0.05f))); br.push_back(0.60f * std::pow(std::sin(PI * (0.04f + 0.93f * u)), 0.75f)); } hairs(*m, bp, br, 42, 0.40f, r); return m;
}
static Mesh* farPoppy(uint64_t seed) { Rng r(seed); Mesh* m = new Mesh; for (int k = 0; k < 4; k++) petal(*m, k * PI / 2 + r.g() * 0.15f, 1.15f, 3.4f, r.r(0.45f, 0.95f), -0.4f, 1.0f, 0, 12, r); addTube(*m, {V3(0, 0, 0), V3(0, 0.9f, 0)}, {0.42f, 0.42f}, 7, CORE, 0.6f, true, V3(3, 0, 0)); stem(*m, V3(0), V3(0, -1, 0), 40, 0.03f, r, false); return m; }

void scenePoppy(Scene& s) {
  Rng r(8); s.eps = 5e-4f; const float G = -44;
  auto gnd = [=](float x, float z) { return G + 0.030f * std::max(0.f, -z - 60) * (1 - 0.5f * smooth(1500, 9000, -z)) + 3.0f * fbm2(x * 0.004f, z * 0.004f, 3) * smooth(100, 900, -z); };
  int a = s.w.addMesh(poppy(31, 0.80f, 4.1f, V3(0.05f, -1, 0.05f))), b = s.w.addMesh(poppy(12, 0.35f, 3.9f, V3(-0.05f, -1, 0))), c = s.w.addMesh(poppy(47, 1.0f, 4.0f, V3(0, -1, 0.1f))), bd = s.w.addMesh(bud(4, 1.0f)), bd2 = s.w.addMesh(bud(6, 0));
  s.eye = V3(0, 3.0f, 46); s.at = V3(0, 3.0f, 0); s.shiftY = 0.05f; s.fov = 27; s.focus = 42.6f; s.aperture = 0.62f;
  s.w.place(a, V3(4.1f, 2.2f, 2.2f), 0.55f, 1.42f, 0.2f, norm(V3(0.16f, 1, 0.62f)));
  s.w.place(b, V3(-8.4f, -3.0f, -5.5f), 1.9f, 1.12f, 0.5f, norm(V3(-0.25f, 1, 0.12f)));
  s.w.place(c, V3(-13.8f, -6.8f, -17), 2.9f, 1.0f, 0.7f, norm(V3(0.2f, 1, 0.45f)));
  s.w.place(bd, V3(-3.6f, 2.0f, -2.5f), 2.7f, 1.0f, 0.4f); s.w.place(bd2, V3(12.2f, -1.9f, -7), 0.4f, 0.95f, 0.6f);
  int fp[4]; for (int i = 0; i < 4; i++) fp[i] = s.w.addMesh(farPoppy(90 + i));
  for (int i = 0; i < 5200; i++) { float t = r.f(), z = -std::exp(mix(std::log(48.f), std::log(4200.f), std::pow(t, 0.8f))), x = r.r(-0.55f, 0.55f) * (46 - z); if (noise(V3(x * 0.006f, z * 0.0035f, 4)) + r.r(-0.5f, 0.5f) < -0.12f) continue; s.w.place(fp[r.i(4)], V3(x, gnd(x, z) + 34 + r.g() * 4.0f, z), r.r(0, 7), r.r(0.8f, 1.15f), r.f(), norm(V3(r.g() * 0.3f, 1, r.g() * 0.3f + 0.15f))); }
  Mesh* g = new Mesh; grassPatch(*g, 26, 900, 31, 0.42f, 0.7f, GRASS, r, 5); int gi = s.w.addMesh(g); Mesh* g2 = new Mesh; grassPatch(*g2, 90, 1500, 32, 0.9f, 0.7f, GRASS, r, 3); int gj = s.w.addMesh(g2);
  for (float z = 6; z > -420; z -= 21) for (float x = -0.52f * (60 - z) - 30; x < 0.52f * (60 - z) + 30; x += 21) s.w.place(gi, V3(x + r.g() * 4, gnd(x, z), z + r.g() * 4), r.r(0, 7), r.r(0.85f, 1.15f), r.f());
  for (float z = -420; z > -4200; z -= 70) for (float x = -0.52f * (60 - z) - 30; x < 0.52f * (60 - z) + 30; x += 70) s.w.place(gj, V3(x + r.g() * 9, gnd(x, z), z + r.g() * 9), r.r(0, 7), r.r(0.85f, 1.2f), r.f());
  Mesh* yl = new Mesh; for (int i = 0; i < 26; i++) { float an = r.r(0, 7), e = r.r(-0.1f, 0.9f); V3 h(std::cos(an) * std::cos(e), std::sin(e), std::sin(an) * std::cos(e)); Frame f = randFrame(r, h); f.o = h * 0.2f; addLeaf(*yl, f, 1.3f, 0.5f, 0.1f, 0.2f, YELLOW, r.f()); } stem(*yl, V3(0), V3(0, -1, 0), 40, 0.03f, r, false); int yi = s.w.addMesh(yl);
  for (int i = 0; i < 420; i++) { float z = -r.r(16, 700), x = r.r(-0.55f, 0.55f) * (46 - z); if (noise(V3(x * 0.012f, z * 0.008f, 9)) < 0.05f) continue; s.w.place(yi, V3(x, gnd(x, z) + 36 + r.g() * 4, z), r.r(0, 7), r.r(0.8f, 1.2f), r.f(), norm(V3(r.g() * 0.3f, 1, r.g() * 0.3f))); }
  Frame I{V3(1, 0, 0), V3(0, 1, 0), V3(0, 0, 1), V3(0)};
  Mesh* so = new Mesh; addTerrain(*so, -9000, -16000, 9000, 60, 60, 160, SOIL, [&](float x, float z) { return gnd(x, z) + (z < -4100 ? 26.f : 0.f); }); s.w.add(s.w.addMesh(so), I);
  // three ranges of soft hills with a tree belt in front
  Mesh* hl = new Mesh; const float ds[4] = {2.2e4f, 1.5e5f, 3.4e5f, 6.5e5f}, hs[4] = {520, 9.5e3f, 3.6e4f, 7.6e4f};
  for (int k = 0; k < 4; k++) { float D = ds[k]; addGrid(*hl, 700, 60, HILL, k / 4.f + 0.05f, [&](float u, float v) { float x = (u - 0.5f) * 1.3f * D, n = k ? 0.55f + 0.62f * fbm2(u * 4.6f + k * 5, 0.4f * v, 6, 0.47f, k * 3.f) + 0.25f * std::sin(u * 5 + k * 2.2f) : 0.45f + 0.5f * fbm2(u * 70, v, 5, 0.6f, 2) + 0.35f * smooth(0.1f, 0.35f, fbm2(u * 9, 0, 3, 0.5f, 6)); return V3(x, (std::max(n, 0.05f) * hs[k]) * (1 - v) - 60 + 0.012f * D * (k == 0 ? 0.6f : 0.2f), -D + v * D * 0.18f + (k ? fbm2(u * 9, v * 5, 4, 0.5f, k) * D * 0.05f : 0)); }, [&](float u, float v) { return V3(u * 60, v * 6, k); }); }
  s.w.add(s.w.addMesh(hl), I);
  s.sunDir = norm(V3(-0.70f, 0.72f, -0.42f)); s.sunCol = V3(4.4f, 4.0f, 3.4f); s.sunRad = 0.05f; s.bounces = 6; s.fogD = 1 / 6.5e5f; s.fogAmb = V3(0.60f, 0.68f, 0.76f) * 0.95f;
  s.sky = [](V3 d) { float e = std::max(d.y, 0.f), k = 1 / (e + 0.14f); float n = fbm2(d.x * k * 0.9f, d.z * k * 1.3f, 6, 0.5f, 4), n2 = fbm2(d.x * k * 0.9f - 0.05f, d.z * k * 1.3f + 0.09f, 5, 0.5f, 4); V3 c = mix(V3(0.80f, 0.84f, 0.86f), V3(0.52f, 0.62f, 0.76f), smooth(0, 0.45f, e)); V3 cl = mix(V3(0.60f, 0.65f, 0.70f), V3(0.98f, 0.98f, 0.96f), sat(0.55f + (n - n2) * 3)); return mix(c, cl, 0.8f * smooth(-0.12f, 0.25f, n)) * 1.05f; };
  s.shade = [](Surf& q) {
    if (q.mat == PETAL) {
      float t = q.t.x, v = q.t.y, ve = noise(V3(v * 26, t * 1.3f, q.t.z)), f = noise(V3(v * 60, t * 4, q.t.z)); V3 c = mix(V3(0.52f, 0.016f, 0.004f), V3(0.68f, 0.048f, 0.006f), sat(0.5f + 0.7f * fbm2(v * 2, t * 2, 3, 0.5f, q.t.z) + 0.25f * (q.seed - 0.5f))); c *= 1 - 0.12f * sat(ve) - 0.06f * f;
      float bl = smooth(0.30f, 0.20f, t + 0.06f * noise(V3(v * 5, q.t.z, 0)) + 0.10f * v * v); c = mix(c, V3(0.012f, 0.006f, 0.010f), bl * 0.96f); q.alb = c; q.trans = c * V3(1.05f, 1.6f, 1.1f) * mix(0.95f, 0.1f, bl); q.spec = 0.035f; q.rough = 0.42f; q.tint = V3(1, 0.75f, 0.65f);
      bump(q, [](V3 p) { return 0.006f * noise(V3(p.y * 34, p.x * 2.6f, p.z)) + 0.0022f * noise(V3(p.y * 80, p.x * 9, p.z)); }, 0.012f, 1);
    } else if (q.mat == CORE) { int k = int(q.t.x + 0.01f); if (k >= 2) { q.alb = k == 2 ? V3(0.02f, 0.012f, 0.02f) : mix(V3(0.035f, 0.03f, 0.035f), V3(0.10f, 0.09f, 0.07f), q.seed * q.seed); q.rough = 0.7f; } else if (k == 1) { q.alb = std::cos(q.t.z * 2 * PI * 10) > 0.35f ? V3(0.05f, 0.03f, 0.04f) : hex(0x8f9a55); } else q.alb = hex(0x7f9350) * (0.8f + 0.2f * std::cos(q.t.z * 2 * PI * 10)); }
    else if (q.mat == GREEN) { if (q.t.y > 8.5f) { q.alb = V3(0.6f, 0.03f, 0.01f); return; } V3 c = mix(hex(0x5f7a3c), hex(0x7f9450), q.seed); q.alb = c * 0.85f; q.trans = c * 0.12f; q.rough = 0.5f; }
    else if (q.mat == HAIR) { q.alb = hex(0xb9b79a) * 0.55f; q.trans = hex(0xc9c7a4) * 0.45f; q.spec = 0.05f; q.rough = 0.35f; }
    else if (q.mat == GRASS) { float k = q.seed * 0.7f + q.iseed * 0.3f; V3 c = mix(hex(0x476325), hex(0x7f9540), k); c = mix(c, hex(0xa39a5c), smooth(0.86f, 1.0f, q.seed)); q.alb = c * 0.8f; q.trans = c * V3(0.85f, 0.9f, 0.35f); q.rough = 0.45f; }
    else if (q.mat == YELLOW) { q.alb = hex(0xe8c21c) * 0.8f; q.trans = q.alb * 0.4f; }
    else if (q.mat == HILL) { float n = fbm2(q.t.x * 1.0f, q.t.y * 1.3f, 5, 0.55f, q.t.z), k = q.t.z; V3 c = k < 0.5f ? mix(hex(0x33432a), hex(0x4d5d33), sat(0.5f + n * 1.5f)) : mix(hex(0x44583c), hex(0x8c8d60), smooth(-0.15f, 0.3f, n)); q.alb = c * 0.8f; q.spec = 0; }
    else { float n = fbm2(q.p.x * 0.004f, q.p.z * 0.0012f, 4, 0.5f, 4), m = noise(V3(q.p.x * 0.05f, q.p.z * 0.012f, 3)); q.alb = -q.p.z > 4000 ? mix(hex(0x5f7434), V3(0.42f, 0.05f, 0.025f), smooth(-0.25f, 0.35f, n + 0.3f * m)) * 0.8f : hex(0x3a3a20) * 0.7f; q.spec = 0; }
  };
}
