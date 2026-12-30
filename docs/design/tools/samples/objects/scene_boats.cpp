// A clinker-built rowing boat on still green water, seen from above. Units: metres.
#include "plants.h"
#include "scenes.h"
#include "tex.h"
enum { WATER, PLANK, FRAME, SEAT, FLOOR, RAILW, OAR, BLADE, ROPE, METAL, DOCK, LEAFM, SPECK };
static const float LEN = 4.35f;
static float beamAt(float u) { return u > 0.42f ? 0.70f * std::pow(std::max(0.f, 1 - std::pow((u - 0.42f) / 0.58f, 2.3f)), 0.92f) + 0.012f : 0.70f - 0.22f * sq((0.42f - u) / 0.42f); }
static float keelAt(float u) { return 0.05f * sq(std::max(0.f, 0.35f - u) / 0.35f) + 0.60f * std::pow(std::max(0.f, u - 0.76f) / 0.24f, 2.7f); }
static float sheerAt(float u) { return 0.47f + 0.20f * sq(std::max(0.f, u - 0.4f) / 0.6f) + 0.05f * sq(std::max(0.f, 0.4f - u) / 0.4f); }
// hull skin point, v from keel to gunwale, side +-1, offset along the outward normal
static V3 hull(float u, float v, float sd, float off = 0) {
  auto pt = [&](float u, float v) { float B = beamAt(u), K = keelAt(u), S = sheerAt(u), a = v * PI / 2, k = smooth(0.62f, 1.0f, u), z = B * mix(std::pow(std::sin(a), 0.72f), v, k), y = K + (S - K) * mix(1 - std::cos(a), v, k * 0.8f + 0.10f); return V3((u - 0.5f) * LEN, y, z); };
  V3 p = pt(u, v); if (off != 0) { V3 du = pt(std::min(u + 0.01f, 1.f), v) - pt(std::max(u - 0.01f, 0.f), v), dv = pt(u, std::min(v + 0.02f, 1.f)) - pt(u, std::max(v - 0.02f, 0.02f)); V3 n = norm(cross(du, dv)); if (n.z < 0) n = -n; p += n * off; } p.z *= sd; return p;
}
// strap: rectangular strip swept along points with given normals
static void strap(Mesh& m, const std::vector<V3>& p, const std::vector<V3>& n, float hw, float hh, int mat, float seed, float texOff) {
  size_t N = p.size(); std::vector<float> L(N, 0); for (size_t i = 1; i < N; i++) L[i] = L[i - 1] + len(p[i] - p[i - 1]); const float cy[8] = {-1, 1, 1, 1, 1, -1, -1, -1}, cz[8] = {-1, -1, -1, 1, 1, 1, 1, -1}; const V3 fn[4] = {V3(0, 0, -1), V3(0, 1, 0), V3(0, 0, 1), V3(0, -1, 0)};
  for (int f = 0; f < 4; f++) { uint32_t b = uint32_t(m.P.size()); for (size_t i = 0; i < N; i++) { V3 t = norm(i == 0 ? p[1] - p[0] : i == N - 1 ? p[N - 1] - p[N - 2] : p[i + 1] - p[i - 1]), y = norm(n[i] - t * dot(n[i], t)), z = cross(t, y); for (int k = 0; k < 2; k++) { float a = cy[f * 2 + k] * hh, c = cz[f * 2 + k] * hw; m.vert(p[i] + y * a + z * c, norm(y * (fn[f].y + 0.25f * cy[f * 2 + k]) + z * (fn[f].z + 0.25f * cz[f * 2 + k])), V3(L[i] + texOff, a, c)); } }
    for (size_t i = 0; i + 1 < N; i++) m.quad(b + uint32_t(i * 2), b + uint32_t(i * 2 + 1), b + uint32_t(i * 2 + 3), b + uint32_t(i * 2 + 2), mat, seed); }
  for (int e = 0; e < 2; e++) { size_t i = e ? N - 1 : 0; V3 t = norm(e ? p[N - 1] - p[N - 2] : p[0] - p[1]), y = norm(n[i] - t * dot(n[i], t)), z = cross(t, y); uint32_t q[4]; const float sy[4] = {-1, 1, 1, -1}, sz[4] = {-1, -1, 1, 1}; for (int k = 0; k < 4; k++) q[k] = m.vert(p[i] + y * (sy[k] * hh) + z * (sz[k] * hw), t, V3(L[i] + texOff, sy[k] * hh, sz[k] * hw)); m.quad(q[0], q[1], q[2], q[3], mat, seed); }
}
static void rope(Mesh& m, const std::vector<V3>& p, float r, Rng& g) { std::vector<float> rr(p.size(), r); addTube(m, p, rr, 10, ROPE, g.f()); }
static std::vector<V3> spline(const std::vector<V3>& c, int n) { std::vector<V3> o; int S = int(c.size()) - 1; for (int i = 0; i < S; i++) { V3 a = c[std::max(i - 1, 0)], b = c[i], d = c[i + 1], e = c[std::min(i + 2, S)]; for (int k = 0; k < n; k++) { float t = float(k) / n, t2 = t * t, t3 = t2 * t; o.push_back((b * 2.f + (d - a) * t + (a * 2.f - b * 5.f + d * 4.f - e) * t2 + (b * 3.f - a - d * 3.f + e) * t3) * 0.5f); } } o.push_back(c.back()); return o; }

static Mesh* boat(Rng& r, bool oars) {
  Mesh* m = new Mesh; const int S = 7, NU = 70; const float th = 0.0065f;
  for (int sd = -1; sd <= 1; sd += 2) {
    for (int k = 0; k < S; k++) { float v0 = float(k) / S, v1 = float(k + 1) / S + (k < S - 1 ? 0.022f : 0); float sn = r.f(), to = r.r(-50, 50);
      for (int face = 0; face < 2; face++) addGrid(*m, NU, 4, PLANK, sn, [&](float u, float w) { float ww = (sd > 0) == (face == 0) ? w : 1 - w; float v = mix(v0, v1, ww); return hull(u, std::max(v, 0.004f), float(sd), (face ? -th : th) + 0.013f * (1 - ww)); }, [&](float u, float w) { float ww = (sd > 0) == (face == 0) ? w : 1 - w; return V3(u * LEN + to, face ? 0.01f : 0, ww * 0.12f); });
      addGrid(*m, NU, 1, PLANK, sn, [&](float u, float w) { return hull(u, v1, float(sd), mix(-th, th, w)); }, [&](float u, float w) { return V3(u * LEN + to, w * 0.012f, 0.12f); }); }
    std::vector<V3> p, n, p2, n2; for (int i = 0; i <= NU; i++) { float u = i / float(NU) * 0.985f; V3 h = hull(u, 1, float(sd), 0.022f); p.push_back(h + V3(0, -0.004f, 0)); n.push_back(V3(0, 1, 0)); V3 q = hull(u, 1, float(sd), -0.022f); p2.push_back(q + V3(0, -0.006f, 0)); n2.push_back(V3(0, 1, 0)); }
    strap(*m, p, n, 0.017f, 0.021f, RAILW, r.f(), r.r(-50, 50)); p2.resize(size_t(NU * 0.93f)); n2.resize(p2.size()); strap(*m, p2, n2, 0.012f, 0.017f, RAILW, r.f(), r.r(-50, 50));
    for (int k = 0; k < 13; k++) { float u = 0.06f + k * 0.069f; std::vector<V3> q, nn; for (int i = 0; i <= 18; i++) { float v = 0.03f + 0.95f * i / 18; q.push_back(hull(u, v, float(sd), -0.017f)); nn.push_back(norm(hull(u, v, float(sd), -0.05f) - hull(u, v, float(sd), 0))); } strap(*m, q, nn, 0.013f, 0.0085f, FRAME, r.f(), r.r(-50, 50)); }
    // rowlock and its block
    V3 c = hull(0.40f, 1, float(sd), 0.0f); addBeam(*m, c + V3(-0.11f, 0.021f, 0), c + V3(0.11f, 0.021f, 0), 0.026f, 0.009f, 0.004f, RAILW, r); std::vector<V3> uu; for (int i = 0; i <= 14; i++) { float a = PI * (1.12f - 1.24f * i / 14.f); uu.push_back(c + V3(std::cos(a) * 0.034f, 0.076f - std::sin(a) * 0.036f, 0)); } addTube(*m, uu, std::vector<float>(uu.size(), 0.0058f), 8, METAL, 0.5f, true); addTube(*m, {c + V3(0, 0.02f, 0), c + V3(0, 0.044f, 0)}, {0.007f, 0.007f}, 8, METAL, 0.5f);
  }
  // keelson, transom, stem
  { std::vector<V3> p, n; for (int i = 0; i <= 40; i++) { float u = 0.01f + 0.93f * i / 40; p.push_back(V3((u - 0.5f) * LEN, keelAt(u) + 0.018f, 0)); n.push_back(V3(0, 1, 0)); } strap(*m, p, n, 0.030f, 0.014f, FRAME, r.f(), 3); }
  for (int f = 0; f < 2; f++) addGrid(*m, 14, 12, RAILW, 0.37f, [&](float a, float v) { float s = a * 2 - 1; V3 h = hull(0.0f, std::max(v, 0.01f), 1); return V3(h.x + (f ? 0.012f : -0.012f), h.y + 0.012f * v, h.z * s); }, [&](float a, float v) { return V3(a * 1.0f + 7, f * 0.02f, v * 0.45f); });
  { std::vector<V3> p, n; for (int i = 0; i <= 12; i++) { float s = i / 6.f - 1; p.push_back(V3(-0.5f * LEN, sheerAt(0) + 0.022f - 0.02f * s * s, s * beamAt(0))); n.push_back(V3(0, 1, 0)); } strap(*m, p, n, 0.026f, 0.012f, RAILW, r.f(), 9); }
  { std::vector<V3> p, n; for (int i = 0; i <= 16; i++) { float t = i / 16.f; float u = 0.80f + 0.20f * t; p.push_back(V3((u - 0.5f) * LEN + 0.028f, keelAt(u) + 0.01f + 0.05f * t, 0)); n.push_back(norm(V3(1, -0.4f + 0.3f * t, 0))); } strap(*m, p, n, 0.020f, 0.022f, RAILW, r.f(), 5); }
  // floor boards, thwarts on risers, bow and stern sheets
  for (int k = -2; k <= 2; k++) { float z = k * 0.108f, u0 = 0.09f, u1 = 0.74f - 0.03f * std::abs(k); float y = 0.085f + 0.012f * k * k; addBeam(*m, V3((u0 - 0.5f) * LEN, y + 0.012f + r.g() * 0.0015f, z), V3((u1 - 0.5f) * LEN, y + 0.004f, z * 0.94f), 0.050f, 0.008f, 0.003f, FLOOR, r); }
  auto thwart = [&](float u, float w, int parts, float drop) { float y = sheerAt(u) - drop, z = beamAt(u) * 0.955f; for (int k = 0; k < parts; k++) { float x = (u - 0.5f) * LEN + (k - (parts - 1) * 0.5f) * w; addBeam(*m, V3(x + r.g() * 0.002f, y + r.g() * 0.001f, -z), V3(x + r.g() * 0.002f, y, z), w * 0.485f, 0.0125f, 0.004f, SEAT, r); for (int s = -1; s <= 1; s += 2) for (int q = -1; q <= 1; q += 2) { V3 c(x + q * w * 0.28f, y + 0.0122f, s * (z - 0.055f)); addTube(*m, {c, c + V3(0, 0.0012f, 0)}, {0.0052f, 0.0045f}, 9, METAL, r.f(), true); } } };
  thwart(0.115f, 0.115f, 3, 0.13f); thwart(0.45f, 0.125f, 2, 0.13f); thwart(0.69f, 0.115f, 2, 0.14f);
  for (int k = 0; k < 4; k++) { float u = 0.885f + 0.027f * k, y = sheerAt(u) - 0.020f, z = beamAt(u) * 0.93f; addBeam(*m, V3((u - 0.5f) * LEN, y, -z), V3((u - 0.5f) * LEN, y, z), 0.027f * LEN * 0.485f, 0.009f, 0.003f, SEAT, r); }
  for (int sd = -1; sd <= 1; sd += 2) { std::vector<V3> p, n; for (int i = 0; i <= 30; i++) { float u = 0.05f + 0.72f * i / 30; V3 h = hull(u, 0.80f, float(sd), -0.028f); h.y = sheerAt(u) - 0.155f; h.z = sd * beamAt(u) * 0.950f; p.push_back(h); n.push_back(V3(0, 0, float(-sd))); } strap(*m, p, n, 0.018f, 0.009f, FRAME, r.f(), 4); }
  if (oars) for (int sd = -1; sd <= 1; sd += 2) {  // oars laid along the thwarts
    V3 a(-1.42f, 0.425f, sd * 0.30f), b(1.12f, 0.452f, sd * (sd > 0 ? 0.13f : 0.24f)); V3 d = norm(b - a); std::vector<V3> p; std::vector<float> rr; for (int i = 0; i <= 20; i++) { float t = i / 20.f; p.push_back(mix(a, b, t * 0.80f)); rr.push_back(t < 0.06f ? 0.015f : mix(0.0225f, 0.0155f, t)); } addTube(*m, p, rr, 12, OAR, r.f(), true, V3(r.r(-9, 9), 0, 0));
    V3 s = norm(cross(d, V3(0, 1, 0))), up = cross(s, d); float sn = r.f(); for (int f = 0; f < 2; f++) addGrid(*m, 20, 8, BLADE, sn, [&](float u, float v0) { float v = (f ? 1 - v0 : v0) * 2 - 1, w = 0.016f + 0.050f * smooth(0, 0.45f, u) - 0.010f * smooth(0.93f, 1, u); float t = mix(0.0135f, 0.0035f, smooth(0, 0.5f, u)) * std::sqrt(std::max(0.f, 1 - v * v * 0.96f)); return mix(a, b, 0.79f) + d * (u * 0.56f) + s * (v * w) + up * ((f ? -t : t) + 0.010f * u * u); }, [&](float u, float v) { return V3(u * 0.56f, f * 0.01f, v * 0.12f); });
    addTube(*m, {mix(a, b, 0.300f), mix(a, b, 0.385f)}, {0.0255f, 0.0245f}, 14, ROPE, 0.2f, true); }
  return m;
}
static float wlHalf(float u, float wl) { float lo = 0, hi = 1; if (keelAt(u) > wl) return 0; for (int i = 0; i < 16; i++) { float v = (lo + hi) * 0.5f; (hull(u, v, 1).y < wl ? lo : hi) = v; } return hull(u, lo, 1).z; }

void sceneBoats(Scene& s) {
  Rng r(41); Frame I{V3(1, 0, 0), V3(0, 1, 0), V3(0, 0, 1), V3(0)}; const float WL = 0.115f;
  int b0 = s.w.addMesh(boat(r, true)); float yaw = -1.12f; V3 bx(std::cos(yaw), 0, std::sin(yaw)), bz(-bx.z, 0, bx.x), bo(0.34f, -WL, -0.52f); Frame bf{norm(bx + V3(0, 0.006f, 0)), V3(0, 1, 0), bz, bo}; bf.y = norm(cross(bf.z, bf.x)); if (bf.y.y < 0) bf.y = -bf.y; s.w.add(b0, bf, 0.3f);
  // water as a ring around the hull so that none shows inside
  Mesh* w = new Mesh; std::vector<V3> ol; const int H = 120; for (int i = 0; i <= H; i++) { float u = i / float(H) * 0.93f; ol.push_back(bf.pt(V3((u - 0.5f) * LEN, WL, wlHalf(u, WL) - 0.004f))); } for (int i = H; i >= 0; i--) { float u = i / float(H) * 0.93f; ol.push_back(bf.pt(V3((u - 0.5f) * LEN, WL, -wlHalf(u, WL) + 0.004f))); } ol.push_back(ol[0]); int no = int(ol.size()) - 1;
  addGrid(*w, no, 40, WATER, 0, [&](float u, float v) { V3 p = ol[int(u * no + 0.5f)], d = p - V3(bo.x, 0, bo.z); d.y = 0; V3 q = p + norm(d) * (std::pow(v, 3.f) * 60); q.y = 0; return q; }, [](float, float) { return V3(0); }); for (auto& n : w->N) n = V3(0, 1, 0); for (size_t i = 0; i < w->P.size(); i++) w->T[i] = w->P[i]; s.w.add(s.w.addMesh(w), I);
  // jetty in the lower left corner, with a mooring ring
  Mesh* d = new Mesh; float dy = 0.42f; Frame df; float da = -0.10f; df.x = V3(std::cos(da), 0, std::sin(da)); df.y = V3(0, 1, 0); df.z = cross(df.x, df.y); df.o = V3(-1.62f, dy, 1.86f);
  for (int i = 0; i < 16; i++) { Frame f = df; float x = 1.42f - i * 0.172f; f.o = df.pt(V3(x + r.g() * 0.002f, r.g() * 0.0025f, 1.0f + r.g() * 0.014f)); Frame g; float t = r.g() * 0.004f; g.x = norm(df.z + df.x * t); g.y = V3(0, 1, 0); g.z = cross(g.x, g.y); g.o = f.o; addBox(*d, g, V3(1.10f, 0.021f, 0.0805f), 0.006f, DOCK, r.f(), V3(r.r(-50, 50), 0, 0)); for (int q = -1; q <= 1; q += 2) { V3 c = g.pt(V3(0.98f, 0.0208f, q * 0.042f)); addTube(*d, {c, c + V3(0, 0.0015f, 0)}, {0.0065f, 0.0055f}, 9, METAL, r.f(), true); V3 c2 = g.pt(V3(-0.98f, 0.0208f, q * 0.042f)); addTube(*d, {c2, c2 + V3(0, 0.0015f, 0)}, {0.0065f, 0.0055f}, 9, METAL, r.f(), true); } }
  addBeam(*d, df.pt(V3(-1.6f, -0.12f, 0.10f)), df.pt(V3(1.5f, -0.12f, 0.10f)), 0.045f, 0.085f, 0.008f, DOCK, r); { V3 c = df.pt(V3(1.25f, 0, 0.02f)); addTube(*d, {c + V3(0, -1.2f, 0), c + V3(0, 0.0f, 0), c + V3(0, 0.24f, 0), c + V3(0, 0.262f, 0)}, {0.074f, 0.072f, 0.070f, 0.058f}, 24, DOCK, r.f(), true); }
  V3 pc = df.pt(V3(1.25f, 0.13f, 0.02f)); std::vector<V3> lp; for (int i = 0; i <= 60; i++) { float a = i / 60.f * 2 * PI * 2.6f; lp.push_back(pc + V3(std::cos(a) * 0.082f, -0.03f + 0.022f * i / 60.f * 2.6f, std::sin(a) * 0.082f)); }
  V3 st = bf.pt(V3(-0.47f * LEN, sheerAt(0.03f) + 0.02f, -beamAt(0.03f) + 0.03f)); V3 e = lp.back(); lp.pop_back(); auto sp = spline({e, e + V3(0.10f, -0.05f, -0.05f), mix(e, st, 0.45f) + V3(0, -0.17f, 0), st + (e - st) * 0.12f + V3(0, -0.01f, 0), st, st + bf.x * 0.16f + V3(0, -0.10f, 0.02f)}, 14); lp.insert(lp.end(), sp.begin(), sp.end()); rope(*d, lp, 0.0095f, r);
  { std::vector<V3> co; V3 k = bf.pt(V3(0.35f, 0.114f, 0.02f)); for (int i = 0; i <= 260; i++) { float t = i / 260.f, a = t * 2 * PI * 6.4f; float R = 0.155f - 0.05f * std::fmod(t * 2.4f, 1.f) + 0.006f * std::sin(a * 0.7f); co.push_back(k + V3(std::cos(a) * R, 0.010f + 0.034f * t + 0.003f * std::sin(a * 2.3f), std::sin(a) * R)); } rope(*d, co, 0.0095f, r); } s.w.add(s.w.addMesh(d), I);
  // a few floating leaves, and pollen specks
  Mesh* l = new Mesh; for (int i = 0; i < 34; i++) { V3 p(r.r(-2.4f, 2.4f), 0.0015f, r.r(-3.4f, 2.0f)); V3 q = p - bo; float lx = dot(q, bf.x), lz = std::fabs(dot(q, bf.z)); if (std::fabs(lx) < LEN * 0.53f && lz < 0.80f) continue; float a = r.r(0, 7); V3 dd(std::cos(a), 0.02f, std::sin(a)); Frame f; f.x = norm(dd); f.y = V3(0, 1, 0); f.z = cross(f.x, f.y); f.o = p; float L = r.r(0.03f, 0.06f); addLeaf(*l, f, L, L * 0.55f, 0.06f, r.r(-0.2f, 0.3f), LEAFM, r.f(), 5); }
  for (int i = 0; i < 9; i++) { V3 p = bf.pt(V3(r.r(-1.3f, 1.1f), 0.110f, r.r(-0.22f, 0.22f))); float a = r.r(0, 7); Frame f; f.x = norm(V3(std::cos(a), 0.05f, std::sin(a))); f.y = V3(0, 1, 0); f.z = cross(f.x, f.y); f.o = p; float L = r.r(0.03f, 0.055f); addLeaf(*l, f, L, L * 0.55f, 0.15f, 0.5f, LEAFM, r.f(), 5); }
  for (int i = 0; i < 700; i++) { V3 p(r.r(-3, 3), 0.001f, r.r(-5, 3)); if (noise(V3(p.x * 0.9f, p.z * 0.7f, 3)) < 0.08f) continue; V3 q = p - bo; if (std::fabs(dot(q, bf.x)) < LEN * 0.53f && std::fabs(dot(q, bf.z)) < 0.74f) continue; float R = r.r(0.0014f, 0.0038f); uint32_t c[3]; for (int k = 0; k < 3; k++) { float a = k * 2.09f + r.f(); c[k] = l->vert(p + V3(std::cos(a) * R, 0, std::sin(a) * R), V3(0, 1, 0), 0); } l->tri(c[0], c[2], c[1], SPECK, r.f()); } s.w.add(s.w.addMesh(l), I);
  s.eye = V3(0, 5.6f, 3.35f); s.at = V3(0, 0, -0.26f); s.fov = 41.5f; s.focus = 6.3f; s.aperture = 0.010f; s.bounces = 6;
  s.sunDir = norm(V3(-0.62f, 0.86f, -0.36f)); s.sunCol = V3(4.3f, 3.75f, 3.0f); s.sunRad = 0.012f;
  s.sky = [](V3 d) { float e = std::max(d.y, 0.f), az = std::atan2(d.x, -d.z), t = 0.62f + 0.16f * fbm2(az * 2.2f, 1, 5, 0.6f, 3); V3 sky = mix(V3(1.0f, 1.0f, 0.96f), V3(0.62f, 0.76f, 0.95f), smooth(0.4f, 1.0f, e)) * 1.15f; float n = fbm2(d.x * 5, d.z * 5, 5, 0.6f, 5); return mix(V3(0.10f, 0.13f, 0.045f), sky, smooth(t - 0.10f, t + 0.06f, e + 0.10f * n)); };
  s.shade = [](Surf& q) {
    auto paint = [&](V3 c, float amt, float sd) { float n = fbm(V3(q.t.x * 3, q.t.y * 9, q.t.z * 16 + sd * 9), 4), k = smooth(0.42f - amt, 0.52f - amt, 0.5f + n) ; q.alb = mix(q.alb, c * (0.88f + 0.25f * fbm(V3(q.t.x * 1.5f, q.t.z * 5, sd), 3)), 1 - k); q.rough = mix(0.45f, q.rough, k); };
    const WoodLook honey{V3(0.38f, 0.225f, 0.105f), V3(0.215f, 0.115f, 0.050f), V3(0.12f, 0.056f, 0.024f), 1.0f};
    switch (q.mat) {
      case WATER: { float x = q.p.x, z = q.p.z; auto h = [](float x, float z) { float a = 0.35f * noise(V3(x * 0.8f, z * 0.5f, 2)); return 0.036f * noise(V3(x * 0.9f + a, z * 1.7f, 1)) + 0.0105f * noise(V3(x * 2.6f, z * 5.0f + a, 4)) + 0.0011f * noise(V3(x * 8, z * 13, 7)); }; float e = 0.004f; float c = h(x, z); q.n = norm(V3(-(h(x + e, z) - c) / e, 1, -(h(x, z + e) - c) / e)); float b = fbm2(x * 0.35f, z * 0.35f, 4, 0.5f, 6); V3 body = mix(V3(0.060f, 0.070f, 0.0090f), V3(0.100f, 0.105f, 0.015f), sat(0.5f + b)); q.alb = body * 0.50f; q.emit = body * 0.42f; q.spec = 0.030f; q.rough = 0.03f; break; }
      case PLANK: { shadeWood(q, honey); q.alb = mix(q.alb, q.alb * V3(0.55f, 0.55f, 0.55f), smooth(0.0f, 0.5f, fbm(q.t * V3(2, 20, 12), 3) + 0.1f)); if (q.t.y < 0.005f) paint(V3(0.055f, 0.095f, 0.075f), 0.30f, q.seed); break; }
      case FRAME: shadeWood(q, WoodLook{V3(0.30f, 0.165f, 0.072f), V3(0.17f, 0.088f, 0.038f), V3(0.09f, 0.042f, 0.018f), 0.8f}); break;
      case SEAT: { shadeWood(q, WoodLook{V3(0.50f, 0.335f, 0.175f), V3(0.31f, 0.19f, 0.090f), V3(0.19f, 0.098f, 0.042f), 0.9f}); float n = fbm(q.t * V3(4, 10, 10), 4); q.alb = mix(q.alb, V3(0.36f, 0.33f, 0.29f) * (0.9f + 0.5f * n), 0.55f * smooth(-0.1f, 0.35f, n)); q.rough = 0.48f; break; }
      case FLOOR: { shadeWood(q, WoodLook{V3(0.33f, 0.265f, 0.19f), V3(0.19f, 0.145f, 0.10f), V3(0.11f, 0.075f, 0.048f), 1.2f}); break; }
      case RAILW: { shadeWood(q, WoodLook{V3(0.36f, 0.24f, 0.13f), V3(0.20f, 0.12f, 0.06f), V3(0.11f, 0.06f, 0.03f), 1.0f}); paint(V3(0.50f, 0.485f, 0.42f), 0.14f, q.seed); break; }
      case OAR: shadeWood(q, WoodLook{V3(0.56f, 0.40f, 0.22f), V3(0.40f, 0.26f, 0.13f), V3(0.26f, 0.15f, 0.07f), 0.5f}); q.rough = 0.4f; break;
      case BLADE: { shadeWood(q, WoodLook{V3(0.52f, 0.37f, 0.20f), V3(0.36f, 0.24f, 0.12f), V3(0.24f, 0.14f, 0.065f), 0.6f}); if (q.t.x > 0.30f) paint(V3(0.50f, 0.485f, 0.42f), 0.30f, q.seed); break; }
      case ROPE: { float a = std::atan2(q.t.z, q.t.y), tw = std::sin(a * 3 + q.t.x * 260), f = noise(V3(q.t.x * 400, a * 9, q.t.x * 90)); q.alb = mix(V3(0.19f, 0.145f, 0.085f), V3(0.44f, 0.36f, 0.235f), sat(0.55f + 0.45f * tw + 0.25f * f)); q.spec = 0.02f; q.rough = 0.8f; bump(q, [](V3 p) { float a = std::atan2(p.z, p.y); return 0.0016f * std::fabs(std::sin((a * 3 + p.x * 260) * 0.5f)); }, 0.0006f, 1); break; }
      case METAL: { float n = fbm(q.p * 60.f, 3); q.alb = mix(V3(0.12f, 0.115f, 0.11f), V3(0.15f, 0.075f, 0.040f), smooth(-0.1f, 0.3f, n)); q.spec = 0.35f; q.rough = 0.42f; break; }
      case DOCK: { shadeWood(q, GREY_WOOD); float n = fbm2(q.p.x * 4, q.p.z * 4, 4); q.alb = mix(q.alb, V3(0.08f, 0.09f, 0.04f), 0.45f * smooth(0.05f, 0.4f, n)); if (q.p.y < 0.22f) q.alb = mix(V3(0.035f, 0.045f, 0.018f), q.alb, smooth(0.08f, 0.22f, q.p.y)); break; }
      case LEAFM: { V3 c = mix(V3(0.42f, 0.29f, 0.05f), V3(0.30f, 0.13f, 0.035f), q.seed); q.alb = c; q.trans = c * 0.3f; q.spec = 0.05f; q.rough = 0.4f; break; }
      default: q.alb = V3(0.26f, 0.27f, 0.14f); q.spec = 0;
    }
  };
}
