// Plant generators: branching trees by space colonisation, conifers, leaves and grass.
#pragma once
#include "build.h"
#include <unordered_map>

// ---------- broad-leaved tree skeleton (space colonisation) ----------
struct Skel { std::vector<V3> p; std::vector<int> par; std::vector<float> rad; std::vector<int> kids; std::vector<float> len; };
struct CrownOpt {
  float height = 14, trunk = 3.2f, rx = 6, ry = 5.5f; int points = 9000; float step = 0.22f, infl = 2.2f, kill = 0.55f, tip = 0.006f, expo = 2.35f, droop = 0.0f, wobble = 0.25f; int iters = 260, limbs = 0; float limbLo = 0.25f, gnarl = 0.5f, leader = 0.75f;
  std::function<bool(V3, Rng&)> shape;  // optional crown test in unit sphere space
};
inline Skel growTree(const CrownOpt& c, uint64_t seed) {
  Rng r(seed); Skel s; std::vector<V3> at; V3 ce(0, c.height - c.ry, 0);
  while (int(at.size()) < c.points) {
    V3 q(r.r(-1, 1), r.r(-1, 1), r.r(-1, 1)); float l = len(q); if (l > 1) continue;
    if (r.f() > 0.25f + 0.75f * l * l) continue;  // more growth towards the light
    float edge = 1 + 0.35f * fbm(norm(q) * 1.7f + V3(seed * 1.31f), 3); if (l > edge * 0.93f) continue;
    if (c.shape && !c.shape(q, r)) continue; at.push_back(ce + V3(q.x * c.rx, q.y * c.ry, q.z * c.rx)); }
  auto addN = [&](V3 p, int par) { s.p.push_back(p); s.par.push_back(par); return int(s.p.size() - 1); };
  int last = addN(V3(0, -0.4f, 0), -1); V3 pos(0, -0.4f, 0), dir(0, 1, 0);
  while (pos.y < c.trunk) { dir = norm(dir + V3(r.g(), 0, r.g()) * 0.05f + V3(0, 0.1f, 0)); pos += dir * c.step; last = addN(pos, last); }
  if (c.limbs) {  // wandering leader and main limbs, later filled in by colonisation
    std::vector<int> tr; int nn = int(s.p.size()); V3 top = ce + V3(r.g() * 0.1f * c.rx, c.ry * (2 * c.leader - 1), r.g() * 0.1f * c.rx); r.f(); tr.push_back(nn - 1);
    auto limb = [&](int from, V3 dir, V3 to, float gn, std::vector<int>* rec, float grav) { V3 p = s.p[from]; float L = len(to - p); int n = int(L * 1.08f / c.step); V3 d = norm(dir); float q = r.r(0, 99);
      for (int i = 0; i < n; i++) { float u = float(i) / n; V3 nz(noise(p * 0.55f + V3(q)), noise(p * 0.55f + V3(q + 31)), noise(p * 0.55f + V3(q + 67))), nh(noise(p * 1.9f + V3(q)), noise(p * 1.9f + V3(q + 11)), noise(p * 1.9f + V3(q + 47)));
        d = norm(d * 0.86f + norm(to - p) * (0.10f + 0.2f * u) + (nz * 0.16f + nh * 0.13f) * gn + V3(0, grav * (u - 0.35f), 0)); p += d * c.step; from = addN(p, from); if (rec) rec->push_back(from); } return from; };
    limb(nn - 1, V3(r.g() * 0.1f, 1, r.g() * 0.1f), top, c.gnarl * 0.8f, &tr, 0); float a = r.r(0, 7);
    for (int i = 0; i < c.limbs; i++) { float u = (i + r.r(0.1f, 0.9f)) / c.limbs; int at0 = tr[std::min(size_t(u * 0.86f * tr.size()), tr.size() - 1)]; a += 2.4f + r.g() * 0.35f; V3 h(std::cos(a), 0, std::sin(a));
      float el = mix(c.limbLo, 0.95f, std::pow(u, 1.1f)) + r.g() * 0.07f; float cy = std::sin(el * PI * 0.5f) * 2 - 1, cr = std::sqrt(std::max(0.05f, 1 - cy * cy * 0.9f)); V3 to = ce + V3(h.x * c.rx * cr, c.ry * cy * 0.9f, h.z * c.rx * cr) * r.r(0.62f, 0.9f);
      std::vector<int> lr; limb(at0, norm(h + V3(0, r.r(0.35f, 0.9f), 0)), to, c.gnarl, &lr, 0.05f);
      for (int j = 0; j < 2 + r.i(3); j++) { int f0 = lr[size_t((0.2f + 0.6f * r.f()) * lr.size())]; V3 o = s.p[f0], q(r.g(), r.g() * 0.8f + 0.1f, r.g()); limb(f0, norm(to - o) + norm(q) * 0.9f, o + norm(norm(to - o) + norm(q) * 0.8f) * (len(to - o) * r.r(0.6f, 1.0f)), c.gnarl * 1.2f, nullptr, 0.05f); } }
  }
  std::vector<char> dead(at.size(), 0); std::vector<int> nearest(at.size(), -1); std::vector<float> nd(at.size(), 1e30f); int done = 0;
  for (int it = 0; it < c.iters; it++) {
    int n = int(s.p.size());
    // incremental nearest-node update through a hash grid of the new nodes
    std::unordered_map<uint64_t, std::vector<int>> grid; auto key = [&](int x, int y, int z) { return (uint64_t(uint32_t(x + 512)) << 40) | (uint64_t(uint32_t(y + 512)) << 20) | uint32_t(z + 512); };
    float cs = c.infl; for (int i = done; i < n; i++) grid[key(int(std::floor(s.p[i].x / cs)), int(std::floor(s.p[i].y / cs)), int(std::floor(s.p[i].z / cs)))].push_back(i); done = n;
    std::vector<V3> pull(n, V3(0)); std::vector<int> cnt(n, 0); int alive = 0;
    for (size_t a = 0; a < at.size(); a++) { if (dead[a]) continue; int x = int(std::floor(at[a].x / cs)), y = int(std::floor(at[a].y / cs)), z = int(std::floor(at[a].z / cs));
      for (int k = -1; k <= 1; k++) for (int j = -1; j <= 1; j++) for (int i = -1; i <= 1; i++) { auto g = grid.find(key(x + i, y + j, z + k)); if (g == grid.end()) continue; for (int q : g->second) { float d = len(s.p[q] - at[a]); if (d < nd[a]) { nd[a] = d; nearest[a] = q; } } }
      if (nd[a] < c.kill) { dead[a] = 1; continue; } alive++; if (nd[a] < c.infl) { pull[nearest[a]] += norm(at[a] - s.p[nearest[a]]); cnt[nearest[a]]++; } }
    int grown = 0; if (!alive) break;
    for (int i = 0; i < n; i++) if (cnt[i]) { V3 prev = s.par[i] >= 0 ? norm(s.p[i] - s.p[s.par[i]]) : V3(0, 1, 0); V3 d = norm(norm(pull[i]) + prev * 0.55f + V3(r.g(), r.g(), r.g()) * c.wobble + V3(0, -c.droop, 0)); V3 np = s.p[i] + d * c.step; addN(np, i); grown++; }
    if (!grown) { if (it > 60) break; V3 np = s.p[last] + norm(V3(r.g() * 0.06f, 1, r.g() * 0.06f)) * c.step; last = addN(np, last); }
  }
  return s;
}
inline void finishSkel(Skel& s, float tip, float expo) {  // pipe-model radii and light smoothing
  int n = int(s.p.size()); s.kids.assign(n, 0); for (int i = 1; i < n; i++) s.kids[s.par[i]]++;
  for (int it = 0; it < 2; it++) { std::vector<V3> q = s.p, cs(n, V3(0)); for (int i = 1; i < n; i++) cs[s.par[i]] += s.p[i]; for (int i = 1; i < n; i++) if (s.kids[i]) q[i] = s.p[i] * 0.5f + s.p[s.par[i]] * 0.25f + cs[i] / float(s.kids[i]) * 0.25f; s.p = q; }
  std::vector<float> a(n, 0); for (int i = n - 1; i >= 0; i--) { if (a[i] == 0) a[i] = std::pow(tip, expo); if (s.par[i] >= 0) a[s.par[i]] += a[i]; }
  s.rad.resize(n); for (int i = 0; i < n; i++) s.rad[i] = std::pow(a[i], 1 / expo);
}
// Turn a skeleton into tubes, following the thickest child at every fork.
inline void skelMesh(const Skel& s, Mesh& m, int mat, Rng& r, int maxSides = 14, float flare = 0.6f) {
  int n = int(s.p.size()); std::vector<std::vector<int>> ch(n); for (int i = 1; i < n; i++) ch[s.par[i]].push_back(i);
  std::vector<std::pair<int, int>> st{{-1, 0}};
  while (!st.empty()) {
    auto [par, i] = st.back(); st.pop_back(); std::vector<V3> p; std::vector<float> rd; float rs = s.rad[i];
    if (par >= 0) { p.push_back(s.p[par]); rd.push_back(std::min(rs * 1.25f, s.rad[par])); }
    for (;;) { float q = s.rad[i]; if (par < 0) q *= 1 + flare * std::exp(-std::max(0.f, s.p[i].y) * 2.2f); p.push_back(s.p[i]); rd.push_back(q); if (ch[i].empty()) break; int b = ch[i][0]; for (int k : ch[i]) if (s.rad[k] > s.rad[b]) b = k; for (int k : ch[i]) if (k != b) st.push_back({i, k}); i = b; }
    rd.back() *= 0.6f; int sd = rs > 0.12f ? maxSides : rs > 0.04f ? 8 : rs > 0.015f ? 5 : 3; addTube(m, p, rd, sd, mat, r.f(), false, V3(r.r(0, 50), 0, 0));
  }
}

// ---------- leaves ----------
// Folded leaf blade of n segments along +x, width profile given; slight curl.
inline void addLeaf(Mesh& m, const Frame& f, float L, float W, float fold, float curl, int mat, float seed, int seg = 3, float pointy = 1.0f) {
  uint32_t prev[3] = {0, 0, 0};
  for (int i = 0; i <= seg; i++) {
    float t = float(i) / seg, w = W * 0.5f * std::pow(std::max(0.f, std::sin(PI * std::pow(t, 0.75f))), pointy) + (i == 0 ? W * 0.03f : 0); float a = curl * t; V3 c(L * (std::fabs(curl) > 1e-3f ? std::sin(a) / curl : t), L * (std::fabs(curl) > 1e-3f ? (1 - std::cos(a)) / curl : 0), 0);
    V3 up(-std::sin(a), std::cos(a), 0); uint32_t v[3]; V3 l = c + up * (w * fold);
    v[0] = m.vert(f.pt(l + V3(0, 0, -w)), norm(f.vec(norm(up + V3(0, 0, fold)))), V3(t, -1, w)); v[1] = m.vert(f.pt(c), norm(f.vec(up)), V3(t, 0, w)); v[2] = m.vert(f.pt(l + V3(0, 0, w)), norm(f.vec(norm(up + V3(0, 0, -fold)))), V3(t, 1, w));
    if (i) { m.quad(prev[0], v[0], v[1], prev[1], mat, seed); m.quad(prev[1], v[1], v[2], prev[2], mat, seed); } for (int k = 0; k < 3; k++) prev[k] = v[k];
  }
}
inline Frame randFrame(Rng& r, V3 x) { Frame f; f.x = norm(x); V3 a = norm(V3(r.g(), r.g(), r.g())); f.y = norm(a - f.x * dot(a, f.x)); f.z = cross(f.x, f.y); return f; }

// ---------- grass ----------
// Square patch of curved blades; tex.x = height fraction.
inline void grassPatch(Mesh& m, float size, int n, float h, float w, float bend, int mat, Rng& r, int seg = 3) {
  for (int i = 0; i < n; i++) {
    V3 p(r.r(-0.5f, 0.5f) * size, -0.02f, r.r(-0.5f, 0.5f) * size); float a = r.r(0, 2 * PI), H = h * (0.45f + 0.75f * std::pow(r.f(), 0.8f)), b = bend * r.r(0.2f, 1.3f), sd = r.f(); V3 d(std::cos(a), 0, std::sin(a)); float ta = a + PI / 2 + r.r(-0.6f, 0.6f); V3 s(std::cos(ta), 0, std::sin(ta)); uint32_t pv[2] = {0, 0}; float ww = w * r.r(0.6f, 1.3f);
    for (int k = 0; k <= seg; k++) { float t = float(k) / seg, an = b * t * 1.2f; V3 c = p + V3(0, 1, 0) * (H * std::sin(an) / std::max(b * 1.2f, 1e-3f)) + d * (H * (1 - std::cos(an)) / std::max(b * 1.2f, 1e-3f)); V3 nn = norm(cross(s, V3(0, std::cos(an), 0) + d * std::sin(an)));
      float hw = ww * 0.5f * (1 - std::pow(t, 1.8f) * 0.92f); uint32_t v0 = m.vert(c - s * hw, norm(nn - s * 0.35f), V3(t, 0, H)), v1 = m.vert(c + s * hw, norm(nn + s * 0.35f), V3(t, 1, H)); if (k) m.quad(pv[0], pv[1], v1, v0, mat, sd); pv[0] = v0; pv[1] = v1; }
  }
}

// ---------- conifers ----------
struct ConOpt { float H = 22, R = 3.5f, base = 0.10f; int whorls = 62; float droop = 0.5f, tipUp = 0.45f, needle = 0.055f, width = 0.0095f, perM = 85, gap = 0.13f, spray = 0.40f, irregular = 0.25f, trunkR = 0.20f, thin = 0.0f; };
// needles as thin blades around a twig
inline void needleTwig(Mesh& m, V3 a, V3 b, int n, float nl, float nw, int mat, float seed, Rng& r) {
  V3 d = b - a; float L = len(d); Frame f = frameZ(d / std::max(L, 1e-5f));
  for (int i = 0; i < n; i++) { float t = (i + r.f()) / n, an = r.r(0, 2 * PI); V3 s = f.x * std::cos(an) + f.y * std::sin(an), o = a + d * t, dir = norm(s * 0.9f + f.z * r.r(0.35f, 0.9f)), w = norm(cross(dir, V3(r.g(), r.g(), r.g()))); if (std::fabs(dot(w, d)) > 0.7f * L) w = norm(cross(dir, f.z)); float l = nl * r.r(0.7f, 1.15f) * (t > 0.93f ? 0.7f : 1);
    V3 nn = norm(cross(dir, w) + s * 0.8f); uint32_t v0 = m.vert(o - w * nw, nn, V3(0, t, 0)), v1 = m.vert(o + w * nw, nn, V3(0, t, 0)), v2 = m.vert(o + dir * l, nn, V3(1, t, 0)); m.tri(v0, v1, v2, mat, seed); }
}
inline void conifer(Mesh& m, const ConOpt& c, int barkMat, int needleMat, Rng& r) {
  std::vector<V3> tp; std::vector<float> tr; V3 lean(r.g() * 0.012f, 0, r.g() * 0.012f); int ts = 26; for (int i = 0; i <= ts; i++) { float t = float(i) / ts; tp.push_back(V3(0, t * c.H, 0) + lean * (t * t * c.H) + V3(r.g(), 0, r.g()) * (0.02f * (1 - t))); tr.push_back(c.trunkR * (std::pow(1 - t, 0.85f) + 0.03f) * (1 + 0.5f * std::exp(-t * c.H * 1.8f))); }
  addTube(m, tp, tr, 12, barkMat, r.f()); auto trunkAt = [&](float t) { float q = t * ts; int i = std::min(int(q), ts - 1); return mix(tp[i], tp[i + 1], q - i); };
  for (int w = 0; w < c.whorls; w++) {
    float t = c.base + (1 - c.base) * std::pow((w + 0.5f) / c.whorls, 0.92f); if (r.f() < 0.04f) continue; int nb = 4 + r.i(3); float prof = std::pow(1 - t, 0.78f) * (0.55f + 0.45f * smooth(c.base, c.base + 0.16f, t)), a0 = r.r(0, 7);
    for (int b = 0; b < nb; b++) {
      float L = c.R * prof * r.r(1 - c.irregular * 1.4f, 1 + c.irregular * 0.7f) + 0.18f, an = a0 + 2 * PI * b / nb + r.g() * 0.22f; V3 h(std::cos(an), 0, std::sin(an)), side(-h.z, 0, h.x); V3 o = trunkAt(std::min(t + r.r(-0.008f, 0.008f), 0.995f)); if (r.f() < 0.05f) L *= 0.45f;
      // branch axis: leaves the trunk at a slope, sags, then turns up at the tip; young top branches point upwards
      float up0 = mix(-0.15f - c.droop * 0.5f, 0.75f, smooth(0.45f, 1.0f, t)), sag = c.droop * (1 - t) * 0.55f; int bs = std::max(4, int(L / 0.28f)); std::vector<V3> bp; std::vector<float> br; V3 q = o; bp.push_back(q); br.push_back(0.012f + 0.012f * L);
      for (int i = 1; i <= bs; i++) { float u = float(i) / bs; V3 d = norm(h + side * (r.g() * 0.05f) + V3(0, up0 - sag * std::sin(u * PI * 0.8f) + c.tipUp * u * u * (1 - 0.5f * t), 0)); q += d * (L / bs); bp.push_back(q); br.push_back((0.012f + 0.012f * L) * (1 - 0.85f * u)); }
      addTube(m, bp, br, 4, barkMat, r.f()); float sd = r.f();
      // flat fans of side shoots, longest near the middle of the branch, hanging at their ends
      auto twig = [&](V3 a, V3 e) { needleTwig(m, a, e, std::max(4, int(len(e - a) * c.perM)), c.needle, c.width, needleMat, sat(sd + r.g() * 0.08f), r); };
      float start = L > 1 ? 0.14f + 0.14f * r.f() : 0.05f; int ns = std::max(3, int(L * (1 - start) / c.gap));
      for (int k = 0; k <= ns; k++) { float u = start + (1 - start) * (k + r.f() * 0.5f) / (ns + 0.5f), f = u * bs; int i = std::min(int(f), bs - 1); V3 p = mix(bp[i], bp[i + 1], f - i), ax = norm(bp[i + 1] - bp[i]);
        for (int sg = -1; sg <= 1; sg += 2) { if (r.f() < 0.06f + c.thin) continue; float sl = std::min(0.95f, (0.13f + c.spray * L * std::pow(1.02f - u, 0.75f) * smooth(-0.1f, 0.35f, u)) * r.r(0.6f, 1.2f)); V3 d = norm(ax * r.r(0.6f, 1.0f) + side * (sg * r.r(0.7f, 1.0f)) + V3(0, r.g() * 0.10f - 0.12f * c.droop, 0)), q0 = p; int sn = sl > 0.3f ? 3 : 2;
          for (int z = 0; z < sn; z++) { V3 q1 = q0 + d * (sl / sn); twig(q0, q1);
            int sub = sl > 0.22f ? int(sl / sn / 0.085f + r.f()) : 0; for (int y = 0; y < sub; y++) { V3 g = mix(q0, q1, r.f()), sv = norm(cross(d, V3(0, 1, 0))); float w = (y & 1) ? 1.f : -1.f, l = r.r(0.08f, 0.22f) * (1 - 0.45f * z / sn); twig(g, g + norm(d * 0.8f + sv * (w * r.r(0.5f, 1.0f)) + V3(0, -c.droop * r.r(0.0f, 0.9f), 0)) * l); }
            q0 = q1; d = norm(d + V3(0, -0.42f * c.droop, 0)); } } }
      twig(bp[bs - 1], bp[bs] + norm(bp[bs] - bp[bs - 1]) * 0.1f); if (bs > 2) twig(bp[bs - 2], bp[bs - 1]);
    }
  }
  V3 top = trunkAt(1); needleTwig(m, trunkAt(0.955f), top + V3(0, 0.25f, 0), 90, c.needle, c.width, needleMat, r.f(), r);
}

// ---------- trees with foliage ----------
inline void quickLeaf(Mesh& m, V3 o, V3 d, V3 side, float L, float W, int mat, float seed) {  // two folded triangles
  V3 n = norm(cross(side, d)), t = o + d * L, c = o + d * (L * 0.45f); uint32_t a = m.vert(o, n, V3(0, 0, 0)), b = m.vert(t, n, V3(1, 0, 0)), l = m.vert(c - side * (W * 0.5f) + n * (W * 0.12f), norm(n + side * 0.3f), V3(0.5f, -1, 0)), r = m.vert(c + side * (W * 0.5f) + n * (W * 0.12f), norm(n - side * 0.3f), V3(0.5f, 1, 0)); m.tri(a, l, b, mat, seed); m.tri(a, b, r, mat, seed);
}
// Leaves in small shoots along all thin branches of a skeleton.
inline void foliage(const Skel& s, Mesh& m, int mat, Rng& r, int perNode, float leaf, float maxRad, float spread = 0.22f, float hang = 0.3f, float keep = 1, float clump = 0) {
  float cs = r.r(0, 99); for (size_t i = 1; i < s.p.size(); i++) { if (s.rad[i] > maxRad || r.f() > keep) continue; if (clump > 0 && noise(s.p[i] * clump + V3(cs)) < 0.0f) continue;  // clumps leave gaps for the light
    V3 a = s.p[s.par[i]], b = s.p[i]; float sd = r.f();
    for (int k = 0; k < perNode; k++) { V3 o = mix(a, b, r.f()) + V3(r.g(), r.g() * 0.7f, r.g()) * spread * 0.5f; V3 d = norm(V3(r.g(), r.g() * 0.5f - hang, r.g()) + norm(b - a) * 0.6f), sv = norm(cross(d, norm(V3(r.g() * 0.7f, 1, r.g() * 0.7f)))); float L = leaf * r.r(0.65f, 1.2f); quickLeaf(m, o, d, sv, L, L * 0.62f, mat, sat(sd * 0.6f + r.f() * 0.4f)); } }
}
// Light-weight conifer for distant slopes: ragged drooping fans in whorls.
inline void farConifer(Mesh& m, float H, float R, int whorls, int bark, int needle, Rng& r) {
  addTube(m, {V3(0, -1, 0), V3(0, H * 0.5f, 0), V3(0, H, 0)}, {H * 0.012f, H * 0.007f, 0.01f}, 5, bark, r.f());
  for (int w = 0; w < whorls; w++) { float t = 0.08f + 0.92f * std::pow((w + r.f()) / whorls, 0.95f), y = t * H; int nb = 6 + r.i(3); float a0 = r.r(0, 7); for (int b = 0; b < nb; b++) { float a = a0 + 2 * PI * b / nb + r.g() * 0.2f, L = R * std::pow(1 - t, 0.8f) * r.r(0.55f, 1.15f) + 0.15f, wd = L * r.r(0.30f, 0.45f); V3 h(std::cos(a), 0, std::sin(a)), s(-h.z, 0, h.x); float dr = mix(0.55f, -0.5f, t); float sd = r.f();
      for (int k = 0; k < 4; k++) { float q = r.r(-0.9f, 0.9f), l = L * (1 - 0.45f * std::fabs(q)) * r.r(0.7f, 1.05f); V3 o(0, y, 0), e = o + h * l + s * (q * wd) + V3(0, -dr * l + 0.12f * l, 0), md = o + h * (l * 0.55f) + s * (q * wd * 0.6f) + V3(0, -dr * l * 0.35f + 0.04f * l, 0), ws = s * (wd * r.r(0.16f, 0.30f)) + V3(0, -0.10f * l, 0); V3 n = norm(V3(0, 1, 0) + h * 0.7f + s * q); uint32_t v0 = m.vert(o, n, 0), v1 = m.vert(md - ws, n, V3(0.5f, 0, 0)), v2 = m.vert(md + ws, n, V3(0.5f, 0, 0)), v3 = m.vert(e, n, V3(1, 0, 0)); m.tri(v0, v1, v2, needle, sd); m.tri(v1, v3, v2, needle, sd); } } }
}
