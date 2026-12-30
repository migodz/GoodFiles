// Ox-eye daisies in a summer meadow, close up. Units: centimetres.
#include "plants.h"
#include "scenes.h"
enum { PETAL, DISC, GREEN, GRASS, SOIL };

// One ray floret along +x of frame f, with grooves, blunt notched tip, curl and twist.
static void rayFloret(Mesh& m, const Frame& f, float L, float W, float pitch, float curl, float bend, float twist, Rng& r) {
  float sd = r.f(), q = r.r(0, 99), n1 = r.r(0.02f, 0.07f), n2 = r.r(0.02f, 0.07f), cup = r.r(-0.05f, 0.16f), ph = r.r(-0.12f, 0.12f), wv = r.r(0.02f, 0.07f);
  auto fn = [&](float u, float v0) {
    float v = v0 * 2 - 1, ln = 1 - 0.10f * v * v - 0.10f * std::pow(std::fabs(v), 6.f) - n1 * std::exp(-sq((v - 0.30f - ph) / 0.10f)) - n2 * std::exp(-sq((v + 0.34f - ph) / 0.10f)), t = u * ln;
    float w = W * 0.5f * (0.42f + 0.58f * smooth(0, 0.5f, t)) * (1 - 0.20f * smooth(0.72f, 1.0f, t));
    float a = pitch + curl * t, x = std::fabs(curl) > 1e-3f ? (std::sin(a) - std::sin(pitch)) / curl : std::cos(pitch) * t, y = std::fabs(curl) > 1e-3f ? -(std::cos(a) - std::cos(pitch)) / curl : std::sin(pitch) * t;
    float fade = smooth(0, 0.15f, t), ridge = 0.028f * W * std::cos(v * PI * 3) * fade * (1 - 0.6f * smooth(0.8f, 1, t)) + cup * W * v * v * fade + wv * fbm(V3(t * 3.1f, v * 1.2f, q), 3);
    float tw = twist * t * t, z = v * w, sx = z * std::cos(tw) , sy = ridge + z * std::sin(tw); V3 up(-std::sin(a), std::cos(a), 0);
    return f.pt(V3(x * L, y * L, sx + bend * t * t * L) + up * sy);
  };
  addGrid(m, 22, 14, PETAL, sd, fn, [&](float u, float v) { return V3(u, v * 2 - 1, q); });
}
static void disc(Mesh& m, float R, Rng& r) {  // phyllotactic florets on a dimpled dome
  int n = 330; auto dome = [&](float q) { return R * (0.42f * std::sqrt(std::max(0.f, 1 - 0.92f * q * q)) - 0.085f * std::exp(-q * q * 8)); };
  addGrid(m, 24, 40, DISC, 0.5f, [&](float u, float v) { float a = -v * 2 * PI, q = u; return V3(std::cos(a) * q * R, dome(q) - 0.05f, std::sin(a) * q * R); }, [](float u, float) { return V3(u, 0, 0); });
  for (int i = 0; i < n; i++) {
    float q = std::sqrt((i + 0.5f) / n), a = i * 2.399963f + r.g() * 0.03f; V3 p(std::cos(a) * q * R, dome(q) - 0.04f, std::sin(a) * q * R); float e = 0.02f; float sl = (dome(std::min(q + e, 1.f)) - dome(q)) / (e * R); V3 nr = norm(V3(-sl * std::cos(a) * 0.8f, 1, -sl * std::sin(a) * 0.8f) + V3(r.g(), r.g(), r.g()) * 0.07f);
    Frame f = frameZ(nr); float open = smooth(0.42f, 0.62f, q + r.g() * 0.04f), h = mix(0.055f, 0.13f, open) * r.r(0.85f, 1.15f), w = R * 0.052f * r.r(0.9f, 1.1f), sd = r.f();
    std::vector<V3> pp{p, p + nr * (h * 0.5f), p + nr * (h * 0.85f), p + nr * h}; std::vector<float> rr{w * 0.8f, w, w * (open > 0.5f ? 1.0f : 0.75f), w * (open > 0.5f ? 0.8f : 0.2f)}; addTube(m, pp, rr, 7, DISC, sd, true, V3(q, 0, 0) - V3(0));
    for (size_t k = m.T.size() - (4 * 7 + 16); k < m.T.size(); k++) m.T[k] = V3(q, sat(dot(m.P[k] - p, nr) / h), 0);
    if (open > 0.5f) { for (int k = 0; k < 5; k++) { float b = k * 2 * PI / 5 + sd * 6; V3 d = f.x * std::cos(b) + f.y * std::sin(b), s = cross(nr, d), c = p + nr * h; uint32_t v0 = m.vert(c + d * w * 0.5f - s * w * 0.55f, nr, V3(q, 1, 0)), v1 = m.vert(c + d * w * 0.5f + s * w * 0.55f, nr, V3(q, 1, 0)), v2 = m.vert(c + d * w * 1.65f - nr * w * 0.35f, norm(nr + d), V3(q, 1.1f, 0)); m.tri(v0, v2, v1, DISC, sd); }
      if (r.f() < 0.75f) { V3 c = p + nr * (h * 1.0f); addTube(m, {c, c + nr * (w * 1.1f), c + nr * (w * 1.6f)}, {w * 0.32f, w * 0.38f, w * 0.12f}, 5, DISC, sd, true); for (size_t k = m.T.size() - (3 * 5 + 12); k < m.T.size(); k++) m.T[k] = V3(q, 1.4f, 0); } }
  }
}
static Mesh* daisy(uint64_t seed, int petals, float rise, float mess) {
  Rng r(seed); Mesh* m = new Mesh; float R = 0.86f; disc(*m, R, r);
  for (int i = 0; i < petals; i++) { bool low = i % 2; float a = (i + r.g() * 0.22f) * 2 * PI / petals; V3 h(std::cos(a), 0, std::sin(a)); Frame f{h, V3(0, 1, 0), V3(-h.z, 0, h.x), h * (R * 0.80f) + V3(0, low ? -0.06f : 0.0f, 0)};
    float L = 2.45f * r.r(0.90f, 1.06f), odd = r.f() < 0.12f * mess ? r.r(-0.5f, 0.5f) : 0; rayFloret(*m, f, L, 0.66f * r.r(0.85f, 1.12f), rise + (low ? -0.10f : 0.06f) + r.g() * 0.06f * mess + odd * 0.3f, -0.34f + r.g() * 0.20f * mess + odd, r.g() * 0.05f * mess, r.g() * 0.28f * mess, r); }
  // involucre and stem
  addGrid(*m, 10, 24, GREEN, 0.3f, [&](float u, float v) { float a = v * 2 * PI; return V3(std::cos(a) * u * R * 0.98f, -0.10f - 0.30f * (1 - u * u), std::sin(a) * u * R * 0.98f); }, [](float u, float v) { return V3(u, v * 8, 0); });
  for (int k = 0; k < 40; k++) { float a = k * 2 * PI / 40 * 2.4f; V3 h(std::cos(a), 0, std::sin(a)); Frame f{norm(h + V3(0, 0.35f, 0)), norm(V3(0, -1, 0) + h * 0.35f), V3(-h.z, 0, h.x), h * (0.35f + 0.25f * (k % 3) * 0.5f) + V3(0, -0.36f + 0.05f * (k % 3), 0)}; addLeaf(*m, f, 0.5f, 0.2f, 0.1f, -0.2f, GREEN, r.f()); }
  std::vector<V3> p; std::vector<float> rd; V3 q(0, -0.36f, 0), d = norm(V3(r.g() * 0.1f, -1, r.g() * 0.1f)); for (int i = 0; i < 26; i++) { p.push_back(q); rd.push_back(0.115f - 0.0005f * i); d = norm(d + V3(r.g(), 0, r.g()) * 0.035f + V3(0, -0.05f, 0)); q += d * 1.3f; } addTube(*m, p, rd, 10, GREEN, 0.4f);
  return m;
}
void sceneDaisy(Scene& s) {
  Rng r(3); s.eps = 4e-4f; int fl[4]; fl[0] = s.w.addMesh(daisy(21, 31, 0.20f, 0.9f)); fl[1] = s.w.addMesh(daisy(5, 27, 0.32f, 1.2f)); fl[2] = s.w.addMesh(daisy(9, 29, 0.05f, 1.3f)); fl[3] = s.w.addMesh(daisy(14, 24, 0.75f, 1.0f));
  auto put = [&](int k, V3 p, float yaw, V3 up, float sc) { s.w.place(fl[k], p, yaw, sc, r.f(), norm(up)); };
  s.eye = V3(0, 13.0f, 27); s.at = V3(0, -0.8f, 0); s.fov = 25; s.focus = 30.0f; s.aperture = 0.62f;
  put(0, V3(1.15f, -0.9f, 0.4f), 0.4f, V3(-0.10f, 1, 0.62f), 1.16f);
  put(1, V3(-3.9f, 0.9f, -5.2f), 1.4f, V3(0.28f, 1, 0.42f), 1.05f);
  put(2, V3(4.9f, 0.8f, -10.5f), 2.2f, V3(-0.35f, 1, 0.25f), 1.0f);
  put(3, V3(-4.6f, -4.4f, 2.2f), 0.9f, V3(-0.35f, 1, 0.35f), 0.80f);
  for (int i = 0; i < 260; i++) { float z = -r.r(14, 150), x = r.r(-0.6f, 0.6f) * (30 - z); put(r.i(3), V3(x, -5.5f + r.g() * 2.2f - 0.02f * -z, z), r.r(0, 7), V3(r.g() * 0.25f, 1, 0.2f + r.g() * 0.25f), r.r(0.8f, 1.1f)); }
  Mesh* g = new Mesh; grassPatch(*g, 14, 520, 17, 0.42f, 0.9f, GRASS, r, 6); int gi = s.w.addMesh(g);
  Mesh* lf = new Mesh; for (int i = 0; i < 160; i++) { float a = r.r(0, 7), e = r.r(0.3f, 1.1f); Frame f = randFrame(r, V3(std::cos(a) * std::cos(e), std::sin(e), std::sin(a) * std::cos(e))); if (f.y.y < 0) { f.y = -f.y; f.z = -f.z; } f.o = V3(r.r(-7, 7), r.r(0, 9), r.r(-7, 7)); addLeaf(*lf, f, r.r(3, 6), r.r(0.8f, 1.7f), 0.25f, -r.r(0.3f, 1.2f), GRASS, r.f(), 6, 0.8f); } int li = s.w.addMesh(lf);
  for (int iz = -14; iz < 3; iz++) for (int ix = -9; ix <= 9; ix++) { V3 p(ix * 11.f + r.g() * 2, -25.f - r.f() * 2, iz * 11.f + r.g() * 2); s.w.place(gi, p, r.r(0, 7), r.r(0.75f, 1.12f), r.f()); s.w.place(li, p, r.r(0, 7), r.r(0.8f, 1.2f), r.f()); }
  Mesh* so = new Mesh; addTerrain(*so, -300, -300, 300, 100, 4, 4, SOIL, [](float, float) { return -25.f; }); s.w.add(s.w.addMesh(so), Frame{V3(1, 0, 0), V3(0, 1, 0), V3(0, 0, 1), V3(0)});
  s.sunDir = norm(V3(-0.62f, 0.80f, -0.30f)); s.sunCol = V3(5.2f, 4.75f, 4.0f); s.sunRad = 0.03f; s.bounces = 6;
  s.sky = [](V3 d) { return mix(V3(0.62f, 0.74f, 0.72f), V3(0.42f, 0.62f, 0.95f), smooth(0, 0.7f, d.y)) * 0.85f; };
  s.shade = [](Surf& q) {
    if (q.mat == PETAL) {
      float t = q.t.x, v = q.t.y, vein = fbm2(v * 9 + q.t.z, t * 0.8f, 3, 0.6f, q.t.z), fine = noise(V3(v * 46, t * 2.2f, q.t.z)); V3 c = mix(V3(0.60f, 0.605f, 0.58f), V3(0.56f, 0.57f, 0.56f), sat(0.5f + vein)); c *= 1 - 0.05f * sat(fine);
      c = mix(V3(0.46f, 0.50f, 0.22f), c, smooth(0.0f, 0.16f, t)); q.alb = c; q.trans = c * V3(0.50f, 0.50f, 0.42f); q.spec = 0.035f; q.rough = 0.48f;
      bump(q, [](V3 p) { return 0.0035f * noise(V3(p.y * 30, p.x * 1.6f, p.z)) + 0.0016f * noise(V3(p.y * 70, p.x * 6, p.z)); }, 0.006f, 1.0f);
    } else if (q.mat == DISC) {
      float a = q.t.x, h = q.t.y; V3 c = mix(hex(0xb7a02a), hex(0xeeb30e), smooth(0.12f, 0.5f, a)); c = mix(c, hex(0xf6c21a), sat(h - 0.4f)); c = mix(c, hex(0xffd34a), smooth(1.2f, 1.4f, h)); c = mix(c, hex(0xb8740a), 0.65f * smooth(0.55f, 0.0f, h)); q.alb = c * (0.82f + 0.3f * q.seed); q.trans = q.alb * 0.12f; q.spec = 0.03f; q.rough = 0.6f;
    } else if (q.mat == GREEN) { V3 c = mix(hex(0x5d7a34), hex(0x7d9448), q.seed); q.alb = c * (0.85f + 0.3f * noise(V3(q.t.x * 2, q.t.y * 60, q.t.z * 60))); q.trans = c * 0.15f; q.rough = 0.5f; }
    else if (q.mat == GRASS) { float k = q.seed * 0.7f + q.iseed * 0.3f; V3 c = mix(hex(0x445c24), hex(0x7b9040), k); c = mix(c, hex(0xa9a45a), smooth(0.9f, 1.0f, q.seed)); q.alb = c * 0.8f; q.trans = c * V3(0.85f, 0.95f, 0.35f); q.spec = 0.04f; q.rough = 0.42f; }
    else { q.alb = hex(0x2f2a1c); q.spec = 0; }
  };
}
