// A kingfisher on a twig in front of deep green shade. Units: centimetres.
// The plumage is groomed: tufts of fine barbs over a skin, bladed feathers on the wings.
#include "plants.h"
#include "scenes.h"
#include "tex.h"
enum { CROWN, ORANGE, WHITE, MALAR, AZURE, WINGC, FLIGHT, SKIN, BILL, EYE, LID, FOOT, TWIG, LEAFB, BARKB, GROUND, MOSSB };

static const V3 HC(0.70f, 9.75f, 0), BC(-0.35f, 5.75f, 0), AX = norm(V3(0.36f, 0.93f, 0)), FR(AX.y, -AX.x, 0);  // head, body, body axis, front
static float ell(V3 p, V3 c, V3 ax, V3 r) { V3 q = p - c; V3 fx(ax.y, -ax.x, 0); V3 l(dot(q, fx), dot(q, ax), q.z); V3 k = l / r; float a = len(k), b = len(k / r); return a * (a - 1) / std::max(b, 1e-4f); }
static float smin(float a, float b, float k) { float h = std::max(k - std::fabs(a - b), 0.f) / k; return std::min(a, b) - h * h * k * 0.25f; }
static float sdf(V3 p) {
  float h = ell(p, HC, norm(V3(-0.10f, 1, 0)), V3(1.98f, 1.62f, 1.62f)), b = ell(p, BC, AX, V3(2.62f, 3.45f, 2.48f)), br = ell(p, V3(0.62f, 7.0f, 0), AX, V3(2.15f, 2.0f, 2.10f)), nape = ell(p, V3(-0.55f, 8.5f, 0), AX, V3(1.55f, 1.9f, 1.75f)), rump = ell(p, V3(-1.75f, 2.7f, 0), norm(V3(0.5f, 0.87f, 0)), V3(1.15f, 2.0f, 1.15f));
  float face = ell(p, HC + V3(1.45f, -0.12f, 0), norm(V3(-0.1f, 1, 0)), V3(0.95f, 0.80f, 0.78f)); return smin(smin(smin(smin(h, nape, 0.9f), smin(b, br, 1.4f), 1.1f), rump, 1.0f), face, 0.6f);
}
static V3 grad(V3 p) { const float e = 0.02f; return norm(V3(sdf(p + V3(e, 0, 0)) - sdf(p - V3(e, 0, 0)), sdf(p + V3(0, e, 0)) - sdf(p - V3(0, e, 0)), sdf(p + V3(0, 0, e)) - sdf(p - V3(0, 0, e)))); }
static const V3 BILLB = HC + V3(2.10f, -0.10f, 0), EYEC = HC + V3(0.92f, 0.20f, 1.235f);
static int region(V3 p, float j) {  // plumage map in head and body coordinates, j jitters the borders
  V3 q = p - HC; float az = std::fabs(p.z);
  if (p.y > 7.6f) {
    float top = 0.40f + 0.06f * q.x + 0.05f * j, low = -0.46f + 0.05f * q.x + 0.06f * j;
    if (q.y > top || q.x < -1.45f + 0.08f * j) return CROWN;
    if (q.y > low && q.x > -0.80f + 0.12f * j) return ORANGE;                                    // lores and ear coverts
    if (q.x < -0.62f + 0.1f * j && q.y > -1.15f + 0.30f * (q.x + 1) + 0.06f * j && az > 0.6f) return WHITE;  // patch on the side of the neck
    if (q.y > -0.98f + 0.10f * q.x + 0.06f * j && q.x > -0.95f && az > 0.62f) return MALAR;
    if (q.x > -0.10f + 0.1f * j && q.y > -1.62f + 0.12f * j) return WHITE;                        // chin and throat
    if (dot(p - BC, FR) < -0.5f + 0.1f * j) return CROWN;
    return ORANGE;
  }
  return dot(p - BC, FR) < -0.55f + 0.12f * j - 0.10f * (BC.y - p.y) ? AZURE : ORANGE;
}
static void barb(Mesh& m, V3 o, V3 d, V3 n, float L, float w, float lift, int mat, float sd, float v) {
  V3 s = norm(cross(d, n)) * w; V3 a = o + d * (L * 0.5f) + n * lift, b = o + d * L + n * (lift * 0.75f); uint32_t i0 = m.vert(o - s, n, V3(0, v, sd)), i1 = m.vert(o + s, n, V3(0, v, sd)), i2 = m.vert(a - s * 0.9f, n, V3(0.5f, v, sd)), i3 = m.vert(a + s * 0.9f, n, V3(0.5f, v, sd)), i4 = m.vert(b, n, V3(1, v, sd)); m.quad(i0, i1, i3, i2, mat, sd); m.tri(i2, i3, i4, mat, sd);
}
static void tuft(Mesh& m, V3 p, V3 n, V3 f, float L, float W, float lift, int cnt, int mat, Rng& r) {
  V3 s = cross(n, f); float sd = r.f(); for (int i = 0; i < cnt; i++) { float v = cnt > 1 ? (i + r.r(0.1f, 0.9f)) / cnt * 2 - 1 : 0; V3 d = norm(f + s * (v * 0.42f) + V3(r.g(), r.g(), r.g()) * 0.05f), nn = norm(n + s * (v * 0.35f) + f * 0.12f); barb(m, p + s * (v * W * 0.45f), d, nn, L * (1 - 0.32f * v * v) * r.r(0.88f, 1.08f), 0.0135f, lift * r.r(0.6f, 1.5f), mat, sd, v); }
}
static float wingEdge(float l) { return mix(1.42f, 1.02f, smooth(-1.2f, 1.6f, l)); }  // front edge of the folded wing
static float axisR(float l, float base, float len2) { float k = 1 - sq(l / len2); return base * std::sqrt(std::max(k, 0.04f)); }
static Mesh* kingfisher() {
  Rng r(2024); Mesh* m = new Mesh;
  // skin below the plumage
  auto surf = [&](V3 o, V3 d) { float t = 0; for (int i = 0; i < 60; i++) { float q = sdf(o + d * t); t += std::max(-q, 0.f) * 0.8f; if (q > -0.004f) break; } return o + d * t; };
  auto spine = [](float u) { V3 a(-2.1f, 1.7f, 0), b(-0.4f, 5.9f, 0), c(0.4f, 9.0f, 0), d(1.9f, 10.3f, 0); float w = 1 - u; return a * (w * w * w) + b * (3 * w * w * u) + c * (3 * w * u * u) + d * (u * u * u); };
  addGrid(*m, 90, 60, SKIN, 0.5f, [&](float u, float v) { V3 o = spine(mix(0.02f, 0.99f, u)), t = norm(spine(std::min(u + 0.01f, 1.f)) - spine(std::max(u - 0.01f, 0.f))), y = norm(cross(V3(0, 0, 1), t)); float a = -v * 2 * PI; V3 d = norm(y * std::cos(a) + V3(0, 0, 1) * std::sin(a) + t * (u < 0.05f ? -1.5f + u * 20 : u > 0.94f ? (u - 0.94f) * 18 : 0)); V3 p = surf(o, d); return p - d * 0.06f; }, [](float u, float v) { return V3(u, v, 0); });
  { size_t n0 = m->F.size(); for (size_t i = 0; i < n0; i++) { V3 c = (m->P[m->F[i].v[0]] + m->P[m->F[i].v[1]] + m->P[m->F[i].v[2]]) / 3.f; m->F[i].seed = region(c, 0) / 16.f; } }
  // contour plumage
  int made = 0; while (made < 34000) {
    V3 p(r.r(-3.6f, 3.6f), r.r(0.4f, 12.0f), r.r(-2.9f, 2.9f)); float d = sdf(p); if (std::fabs(d) > 0.35f) continue; for (int i = 0; i < 3; i++) p = p - grad(p) * sdf(p); if (p.z < -1.2f && r.f() < 0.6f) continue; V3 n = grad(p); V3 q = p - HC;
    { V3 w = p - BC; float th = std::atan2(std::fabs(w.z) / 2.4f, dot(w, FR) / 2.55f), l = dot(w, AX); if (th > wingEdge(l) + 0.14f + r.g() * 0.05f && l < 2.05f + r.g() * 0.08f && l > -2.2f && th < 2.6f) continue; }  // covered by the wing
    if (len(p - BILLB) < 0.50f || len(p - EYEC) < 0.33f) continue; made++;
    float hd = smooth(7.2f, 8.9f, p.y); V3 fb = norm(-AX + V3(-0.12f, 0, 0)), fh = norm(p - (BILLB + V3(0.5f, 0, 0))); V3 f = fb * (1 - hd) + fh * hd; f = norm(f - n * dot(f, n) + V3(r.g(), r.g(), r.g()) * 0.07f); f = norm(f - n * dot(f, n)); int reg = region(p, r.g());
    float cl = noise(p * 1.5f), L = mix(1.05f, 0.40f, hd) * (1 + 0.3f * cl), W = mix(0.42f, 0.17f, hd), li = mix(0.11f, 0.045f, hd) * std::max(0.2f, 1 + 1.6f * cl); int cnt = hd > 0.5f ? 8 : 10; f = norm(f + cross(n, f) * (0.35f * noise(p * 1.1f + V3(5)) * (1 - hd))); if (reg == CROWN && q.y > -0.4f) { L = 0.34f; W = 0.19f; cnt = 9; li = 0.03f; } if (reg == AZURE) { L = 0.8f; li = 0.06f; } if (len(p - EYEC) < 0.6f || len(p - BILLB) < 0.85f) { L *= 0.55f; W *= 0.7f; li *= 0.5f; } if (reg == WHITE && p.y < 10) L *= 1.15f;
    tuft(*m, p - n * 0.05f, n, f, L * r.r(0.8f, 1.15f), W, li, cnt, reg, r); }
  // wings: rows of coverts over long flight feathers
  for (int sd = -1; sd <= 1; sd += 2) {
    auto wing = [&](float l, float th, float off) { float R1 = axisR(l + 0.4f, 2.42f, 5.6f) + off, R2 = axisR(l + 0.4f, 2.30f, 5.6f) + off; return BC + AX * l + FR * (std::cos(th) * R1) + V3(0, 0, sd * std::sin(th) * R2); };
    auto blade = [&](float l, float th, float L, float W, float off, float tilt, int mat, float back) { V3 o = wing(l, th, off), t = wing(l - 0.25f, th + back * 0.25f, off), n = norm(FR * std::cos(th) + V3(0, 0, sd * std::sin(th))); V3 d = norm(t - o + n * (tilt * 0.25f)); n = norm(n - d * dot(n, d)); Frame f{d, n, cross(d, n), o}; float sn = r.f();
      addGrid(*m, 12, 6, mat, sn, [&](float u, float v0) { float v = v0 * 2 - 1, w = W * 0.5f * std::pow(std::sin(PI * std::pow(mix(0.06f, 0.985f, u), 0.62f)), 0.55f) * (1 + 0.10f * noise(V3(u * 9, v > 0 ? 1.f : 5.f, sn * 60))); return f.pt(V3(u * L * (1 - 0.05f * v * v), -0.10f * W * v * v * 1.6f - 0.05f * u * u * L * 0.4f, v * w)); }, [&](float u, float v) { return V3(u, v * 2 - 1, L); }); };
    for (int k = 0; k < 9; k++) { float a = k / 8.f; blade(mix(-0.9f, 0.4f, a) - 0.4f, mix(1.62f, 2.55f, a), mix(4.7f, 3.3f, a), 0.62f, 0.20f + 0.012f * k, -0.01f, FLIGHT, 0.10f); }
    const int RW = 13; for (int row = 0; row < RW; row++) { float k = row / float(RW - 1), l = mix(-0.75f, 2.25f, std::pow(k, 0.85f)), w0 = wingEdge(l), w1 = mix(2.70f, 2.35f, k), sz = mix(1.45f, 0.44f, std::pow(k, 0.7f)); int n = int((w1 - w0) * 2.5f / (sz * 0.27f)); for (int i = 0; i <= n; i++) { float th = mix(w0, w1, (i + (row & 1) * 0.5f + r.g() * 0.12f) / n), fr = 0.25f + 0.75f * smooth(w0, w0 + 0.55f, th); blade(l + r.g() * 0.07f - 0.12f * std::cos((th - w0) * 2.1f), th, sz * r.r(0.88f, 1.12f), sz * 0.60f, (0.27f + 0.011f * row) * fr, 0.02f + r.g() * 0.012f, WINGC, 0.05f + r.g() * 0.05f); } }
  }
  // tail
  for (int i = 0; i < 7; i++) { float s = (i - 3) / 3.f; V3 d = norm(V3(-0.62f, -0.80f, s * 0.13f)), n = norm(V3(-0.8f, 0.62f, 0)); n = norm(n - d * dot(n, d)); Frame f{d, n, cross(d, n), V3(-2.1f, 2.1f, s * 0.35f) + n * (0.05f * (3 - std::abs(i - 3)))}; addGrid(*m, 10, 6, FLIGHT, 0.6f + 0.05f * i, [&](float u, float v0) { float v = v0 * 2 - 1; return f.pt(V3(u * 2.7f * (1 - 0.06f * v * v), -0.03f * v * v, v * 0.27f * std::pow(std::sin(PI * std::pow(mix(0.1f, 0.97f, u), 0.6f)), 0.4f))); }, [](float u, float v) { return V3(u, v * 2 - 1, 2.7f); }); }
  // bill
  for (int up = 0; up < 2; up++) addGrid(*m, 30, 20, BILL, up ? 0.8f : 0.2f, [&](float u, float v) { float a = -v * 2 * PI, t = std::pow(u, 1.0f), h = mix(0.46f, 0.014f, std::pow(t, 0.80f)), w = mix(0.40f, 0.012f, std::pow(t, 0.72f)); float y = up ? std::max(std::sin(a), -0.12f) * h : std::min(std::sin(a), 0.10f) * h * 0.82f; return BILLB + V3(-0.35f + t * 4.35f, 0.02f + y - 0.10f * t + (up ? 0.012f : -0.012f), std::cos(a) * w); }, [](float u, float v) { return V3(u, v, 0); });
  // eyes with a thin dark lid
  for (int sd = -1; sd <= 1; sd += 2) { V3 c(EYEC.x, EYEC.y, sd * EYEC.z); addGrid(*m, 24, 16, EYE, 0, [&](float u, float v) { float a = u * 2 * PI, b = (v - 0.5f) * PI; return c + V3(std::cos(a) * std::cos(b), std::sin(b), -std::sin(a) * std::cos(b)) * 0.31f; }, [](float u, float v) { return V3(u, v, 0); }); std::vector<V3> p; V3 n = norm(V3(0.22f, 0.06f, float(sd))); Frame f = frameZ(n); for (int i = 0; i <= 28; i++) { float a = i / 28.f * 2 * PI; p.push_back(c + n * 0.13f + f.x * (std::cos(a) * 0.282f) + f.y * (std::sin(a) * 0.272f)); } addTube(*m, p, std::vector<float>(p.size(), 0.035f), 8, LID, 0.4f); }
  return m;
}
void sceneBird(Scene& s) {
  Rng r(52); s.eps = 4e-4f; Frame I{V3(1, 0, 0), V3(0, 1, 0), V3(0, 0, 1), V3(0)};
  // twig through the feet, lower left to upper right
  auto twigY = [](float x) { return 0.95f + 0.115f * x + 0.25f * std::sin(x * 0.23f + 0.6f) + 0.05f * std::sin(x * 1.1f); }; std::vector<V3> tp; std::vector<float> tr; for (int i = 0; i <= 120; i++) { float x = mix(-22.f, 30.f, i / 120.f); tp.push_back(V3(x, twigY(x) - 0.5f, 0.35f * std::sin(x * 0.31f))); tr.push_back(mix(0.56f, 0.30f, i / 120.f) * (1 + 0.10f * noise(V3(x * 0.9f, 3, 3)) + 0.22f * std::exp(-sq((x - 9.2f) / 0.5f)) + 0.2f * std::exp(-sq((x + 10.4f) / 0.6f)))); }
  Mesh* t = new Mesh; addTube(*t, tp, tr, 22, TWIG, 0.3f); auto shoot = [&](V3 o, V3 d, float L, float R, float bend) { std::vector<V3> p; std::vector<float> rr; V3 q = o; d = norm(d); int n = 26; for (int i = 0; i <= n; i++) { float u = i / float(n); p.push_back(q); rr.push_back(R * (1 - 0.65f * u) * (1 + 0.25f * std::exp(-sq((u - 0.45f) / 0.03f)))); d = norm(d + V3(r.g() * 0.05f, bend + r.g() * 0.04f, r.g() * 0.04f)); q += d * (L / n); } addTube(*t, p, rr, 10, TWIG, r.f()); addTube(*t, {q, q + d * 0.18f, q + d * 0.42f, q + d * 0.55f}, {R * 0.35f, R * 0.7f, R * 0.5f, 0.01f}, 8, TWIG, r.f()); return p; };
  auto s1 = shoot(V3(9.2f, twigY(9.2f) - 0.45f, 0.1f), V3(0.75f, 0.75f, 0.15f), 8.5f, 0.17f, 0.012f); auto s2 = shoot(V3(-10.4f, twigY(-10.4f) - 0.4f, 0), V3(-0.5f, 0.85f, -0.3f), 7.0f, 0.19f, -0.01f); shoot(s1[12], V3(0.3f, 0.9f, -0.3f), 3.0f, 0.09f, 0.0f);
  for (int i = 0; i < 5; i++) { V3 o = i < 3 ? s1[8 + i * 6] : s2[10 + (i - 3) * 9]; Frame f = randFrame(r, V3(r.r(-0.3f, 0.9f), r.r(-0.5f, 0.3f), r.r(-0.5f, 0.6f))); if (f.y.y < 0) { f.y = -f.y; f.z = -f.z; } f.o = o; float L = r.r(1.5f, 2.6f); addLeaf(*t, f, L, L * 0.5f, 0.2f, -0.5f, LEAFB, r.f(), 9, 0.8f); }
  for (int i = 0; i < 9000; i++) { float x = r.r(-21, 29); if (noise(V3(x * 0.55f, 1, 1)) < 0.04f || std::fabs(x + 0.2f) < 1.3f) continue; float u = (x + 22) / 52 * 120; int k = std::min(int(u), 119); V3 c = mix(tp[k], tp[k + 1], u - k); float a = r.g() * 0.75f + PI / 2; V3 n(0, std::sin(a), std::cos(a)); barb(*t, c + n * (tr[k] * 0.96f), norm(n + V3(r.g(), r.g(), r.g()) * 0.5f), norm(V3(r.g(), r.g(), r.g())), r.r(0.08f, 0.22f), 0.016f, 0, MOSSB, r.f(), 0); }
  s.w.add(s.w.addMesh(t), I);
  Mesh* k = kingfisher();
  // short feet gripping the twig, set in world space so that the toes follow it
  float yaw = 0.50f; const float YT = 1.62f, bxo = -3.6f; Frame bf{V3(std::cos(yaw), 0, std::sin(yaw)), V3(0, 1, 0), V3(-std::sin(yaw), 0, std::cos(yaw)), V3(bxo, twigY(bxo) - 0.5f - YT, 0)}; s.w.add(s.w.addMesh(k), bf, 0.5f); Mesh* ft = new Mesh;
  for (int sd = -1; sd <= 1; sd += 2) { V3 hip = bf.pt(V3(0.05f, 2.9f, sd * 0.70f)); float fx = hip.x + 0.16f; float cy = twigY(fx) - 0.5f, cz = 0.35f * std::sin(fx * 0.31f); V3 an(fx, cy + 0.60f, cz + sd * 0.10f + 0.12f); addTube(*ft, {hip, mix(hip, an, 0.55f), an}, {0.19f, 0.15f, 0.15f}, 10, FOOT, 0.5f, true);
    for (int q = 0; q < 4; q++) { bool back = q == 3; float dx = back ? -0.05f : (q - 1) * 0.27f + 0.05f, dir = back ? 1.f : -1.f; std::vector<V3> p; std::vector<float> rr; for (int i = 0; i <= 14; i++) { float u = i / 14.f, a = PI / 2 + dir * (0.10f + 1.50f * u), R = 0.545f + 0.03f * std::sin(u * 9); p.push_back(V3(fx + dx * smooth(0, 0.7f, u) , cy + std::sin(a) * R, cz + std::cos(a) * R + 0.02f)); rr.push_back(i > 12 ? 0.035f : 0.092f * (1 + 0.14f * std::cos(i * 1.9f))); } addTube(*ft, p, rr, 9, FOOT, 0.5f, true); } }
  s.w.add(s.w.addMesh(ft), I);
  // far background: shaded shrubbery, only visible as soft tones
  Mesh* b = new Mesh; for (int i = 0; i < 2600; i++) { V3 o(r.g() * 22, r.g() * 22, r.g() * 14); Frame f = randFrame(r, V3(r.g(), r.g() - 0.4f, r.g())); f.o = o; float L = r.r(4, 9); addLeaf(*b, f, L, L * 0.55f, 0.2f, r.r(-0.5f, 0.2f), LEAFB, r.f(), 3); } for (int i = 0; i < 26; i++) { V3 o(r.g() * 24, r.g() * 24, r.g() * 10), d = norm(V3(r.g() * 0.6f, 1, r.g() * 0.3f)); addTube(*b, {o - d * 30.f, o, o + d * 30.f}, {0.9f, 0.8f, 0.6f}, 6, BARKB, r.f()); } int bi = s.w.addMesh(b);
  for (int i = 0; i < 95; i++) { float z = -r.r(130, 420), x = r.r(-0.42f, 0.42f) * (95 - z), y = r.r(-0.36f, 0.40f) * (95 - z); if (noise(V3(x * 0.012f, y * 0.012f, z * 0.01f)) < -0.12f) continue; s.w.place(bi, V3(x, y, z), r.r(0, 7), r.r(0.7f, 1.4f), r.f()); }
  Mesh* bk = new Mesh; addGrid(*bk, 4, 4, GROUND, 0, [](float u, float v) { return V3((u - 0.5f) * 1400, (v - 0.5f) * 1200, -470); }, [](float u, float v) { return V3(u, v, 0); }); s.w.add(s.w.addMesh(bk), I);
  s.eye = V3(1.5f, 8.0f, 92); s.at = V3(1.5f, 6.9f, 0); s.fov = 11.6f; s.focus = 91.2f; s.aperture = 1.9f; s.bounces = 6;
  s.sunDir = norm(V3(0.62f, 0.72f, 0.16f)); s.sunCol = V3(4.2f, 3.8f, 3.1f); s.sunRad = 0.08f;
  s.sky = [](V3 d) { float e = d.y; V3 c = mix(V3(0.16f, 0.21f, 0.12f), V3(0.72f, 0.82f, 0.92f), smooth(0.05f, 0.75f, e)); return c * 0.95f; };
  s.shade = [](Surf& q) {
    float t = q.t.x, v = q.t.y, sd = q.seed; q.spec = 0.03f; q.rough = 0.55f; float br = 0.85f + 0.3f * hashf(int(v * 500), int(sd * 9999));
    auto thin = [&](V3 c, float tr) { q.alb = c * br; q.trans = c * tr; };
    switch (q.mat) {
      case CROWN: { V3 c = mix(V3(0.012f, 0.030f, 0.070f), V3(0.020f, 0.085f, 0.170f), smooth(0.0f, 0.6f, t)); c = mix(c, V3(0.10f, 0.42f, 0.60f), smooth(0.62f, 0.80f, t) * smooth(0.85f, 0.35f, std::fabs(v)) * (0.35f + 0.65f * smooth(0.25f, 0.6f, sd))); thin(c, 0.15f); q.tint = V3(0.5f, 0.85f, 1.2f); q.spec = 0.06f; q.rough = 0.42f; break; }
      case MALAR: thin(mix(V3(0.012f, 0.045f, 0.095f), V3(0.040f, 0.20f, 0.33f), smooth(0.4f, 1, t) * (0.5f + 0.5f * sd)), 0.15f); break;
      case AZURE: thin(mix(V3(0.02f, 0.16f, 0.26f), V3(0.05f, 0.42f, 0.60f), smooth(0.2f, 1, t)), 0.2f); q.spec = 0.07f; q.rough = 0.4f; q.tint = V3(0.5f, 0.95f, 1.2f); break;
      case ORANGE: { V3 c = mix(V3(0.30f, 0.085f, 0.018f), V3(0.60f, 0.235f, 0.058f), sat(smooth(0.1f, 1, t) * 0.55f + 0.45f * sd + 0.35f * noise(q.po * 1.3f))); c = mix(c, V3(0.62f, 0.36f, 0.16f), 0.40f * smooth(5.5f, 3.0f, q.po.y) + 0.25f * smooth(6.8f, 8.2f, q.po.y) * smooth(9.0f, 8.0f, q.po.y)); thin(c, 0.35f); break; }
      case WHITE: thin(mix(V3(0.55f, 0.52f, 0.47f), V3(0.74f, 0.72f, 0.68f), sat(t + 0.3f * sd)), 0.25f); break;
      case WINGC: { float barbs = 0.75f + 0.4f * noise(V3((t * q.t.z * 3.0f - std::fabs(v) * 0.8f) * 16, v > 0 ? 3.f : 9.f, sd * 50)); V3 c = mix(V3(0.010f, 0.055f, 0.075f), V3(0.018f, 0.155f, 0.190f), smooth(0.1f, 0.8f, t)); c *= 0.75f + 0.5f * sd; c = mix(c, V3(0.075f, 0.36f, 0.46f), 0.75f * smooth(0.74f, 0.92f, t) * smooth(0.6f, 0.15f, std::fabs(v)) * smooth(1.1f, 0.7f, q.t.z) * smooth(0.25f, 0.6f, seedf(sd, 2))); c *= barbs; c *= 1 - 0.45f * smooth(0.05f, 0.0f, std::fabs(v)); q.alb = c; q.trans = c * 0.1f; q.spec = 0.06f; q.rough = 0.42f; q.tint = V3(0.5f, 1.0f, 1.1f); q.n = norm(q.n + q.tx * (0.25f * (barbs - 0.95f))); break; }
      case FLIGHT: { float barbs = 0.8f + 0.35f * noise(V3((t * q.t.z * 2.2f - std::fabs(v) * 0.6f) * 16, v > 0 ? 3.f : 9.f, sd * 50)); V3 c = mix(V3(0.020f, 0.026f, 0.034f), V3(0.018f, 0.135f, 0.200f), smooth(-0.1f, 0.7f, v)); q.alb = c * barbs; q.trans = c * 0.1f; q.spec = 0.05f; q.rough = 0.42f; q.tint = V3(0.7f, 1, 1.1f); break; }
      case SKIN: { int g = int(sd * 16 + 0.5f); q.alb = g == ORANGE ? V3(0.28f, 0.085f, 0.02f) : g == WHITE ? V3(0.42f, 0.38f, 0.33f) : V3(0.012f, 0.045f, 0.075f); q.spec = 0; break; }
      case BILL: q.alb = mix(V3(0.018f, 0.017f, 0.018f), V3(0.055f, 0.045f, 0.04f), 0.5f + 0.5f * fbm(q.po * 3.f, 3)); if (sd < 0.5f) q.alb = mix(V3(0.10f, 0.045f, 0.025f), q.alb, smooth(0.0f, 0.30f, t)); q.spec = 0.05f; q.rough = 0.30f; break;
      case EYE: q.alb = V3(0.008f, 0.005f, 0.004f); q.spec = 0.05f; q.rough = 0.05f; break;
      case LID: q.alb = V3(0.03f, 0.025f, 0.022f); q.rough = 0.6f; break;
      case FOOT: q.alb = V3(0.46f, 0.085f, 0.030f) * (0.75f + 0.4f * noise(q.po * 11.f)); q.trans = V3(0.05f, 0.005f, 0.002f); q.rough = 0.42f; break;
      case TWIG: { float n = fbm(q.t * V3(1.2f, 3, 3), 5), li = fbm(q.t * 1.7f + V3(7), 4); V3 c = mix(V3(0.075f, 0.055f, 0.036f), V3(0.20f, 0.165f, 0.115f), sat(0.5f + 1.2f * n)); c = mix(c, V3(0.27f, 0.30f, 0.21f), 0.75f * smooth(0.12f, 0.26f, li)); q.alb = c; q.rough = 0.75f; bump(q, [](V3 p) { return 0.05f * fbm(p * V3(2.0f, 5, 5), 4) + 0.03f * smooth(0.12f, 0.2f, fbm(p * 1.7f + V3(7), 4)); }, 0.02f); break; }
      case MOSSB: q.alb = mix(V3(0.060f, 0.085f, 0.018f), V3(0.15f, 0.18f, 0.045f), sd); q.trans = q.alb * 0.8f; break;
      case LEAFB: { V3 c = mix(V3(0.035f, 0.070f, 0.020f), V3(0.095f, 0.150f, 0.035f), 0.5f * sd + 0.5f * q.iseed); float av = std::fabs(v), rib = smooth(0.09f, 0.03f, av), vein = smooth(0.80f, 0.97f, std::sin((t - av * 0.16f) * 48)) * smooth(0.0f, 0.15f, av); c = c * (1 - 0.18f * fbm2(t * 6, v * 3, 3, 0.5f, sd * 40)) + V3(0.045f, 0.055f, 0.020f) * (rib + 0.45f * vein); q.alb = c; q.trans = c * 0.9f; q.spec = 0.045f; q.rough = 0.38f; break; }
      case BARKB: q.alb = V3(0.055f, 0.045f, 0.035f); break;
      default: q.alb = V3(0.008f, 0.014f, 0.006f); q.spec = 0;
    }
  };
}
