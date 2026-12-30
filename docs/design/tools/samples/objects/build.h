// Geometry builders: rounded boxes, tubes, grids and height fields.
#pragma once
#include "render.h"

// Rounded box; texture x runs along the local x axis (wood grain direction).
inline void addBox(Mesh& m, const Frame& f, V3 h, float bev, int mat, float seed, V3 texOff = V3(0)) {
  bev = std::min(bev, 0.98f * std::min(h.x, std::min(h.y, h.z)));
  for (int a = 0; a < 3; a++) for (int sgn = -1; sgn <= 1; sgn += 2) {
    int u = (a + 1) % 3, v = (a + 2) % 3; uint32_t id[4][4];
    for (int i = 0; i < 4; i++) for (int j = 0; j < 4; j++) {
      V3 p; p[a] = sgn * h[a]; const float cu[4] = {-h[u], -h[u] + bev, h[u] - bev, h[u]}, cv[4] = {-h[v], -h[v] + bev, h[v] - bev, h[v]}; p[u] = cu[i]; p[v] = cv[j];
      V3 in(clampf(p.x, -h.x + bev, h.x - bev), clampf(p.y, -h.y + bev, h.y - bev), clampf(p.z, -h.z + bev, h.z - bev)), n = norm(p - in); p = in + n * bev;
      id[i][j] = m.vert(f.pt(p), norm(f.vec(n)), p + texOff);
    }
    for (int i = 0; i < 3; i++) for (int j = 0; j < 3; j++) { if (sgn > 0) m.quad(id[i][j], id[i + 1][j], id[i + 1][j + 1], id[i][j + 1], mat, seed); else m.quad(id[i][j], id[i][j + 1], id[i + 1][j + 1], id[i + 1][j], mat, seed); }
  }
}
// Beam between two points; `up` hints the thickness (y) axis.
inline void addBeam(Mesh& m, V3 a, V3 b, float hw, float hh, float bev, int mat, Rng& r, V3 up = V3(0, 1, 0)) {
  Frame f; f.x = norm(b - a); f.z = norm(cross(f.x, up)); f.y = cross(f.z, f.x); f.o = (a + b) * 0.5f;
  addBox(m, f, V3(len(b - a) * 0.5f, hh, hw), bev, mat, r.f(), V3(r.r(-50, 50), 0, 0));
}
// Tube along a polyline with parallel-transported frames.
inline void addTube(Mesh& m, const std::vector<V3>& p, const std::vector<float>& rad, int sides, int mat, float seed, bool cap = false, V3 texOff = V3(0)) {
  size_t n = p.size(); if (n < 2) return; V3 t = norm(p[1] - p[0]); Frame f = frameZ(t); float L = 0; uint32_t base = uint32_t(m.P.size());
  for (size_t i = 0; i < n; i++) {
    V3 nt = norm(i == 0 ? p[1] - p[0] : i == n - 1 ? p[n - 1] - p[n - 2] : p[i + 1] - p[i - 1]);
    f.x = norm(f.x - nt * dot(f.x, nt)); f.y = cross(nt, f.x); if (i) L += len(p[i] - p[i - 1]);
    for (int k = 0; k < sides; k++) { float a = 2 * PI * k / sides, c = std::cos(a), s = std::sin(a); V3 d = f.x * c + f.y * s; m.vert(p[i] + d * rad[i], d, V3(L, rad[i] * c, rad[i] * s) + texOff); }
  }
  for (size_t i = 0; i + 1 < n; i++) for (int k = 0; k < sides; k++) { uint32_t a = base + uint32_t(i * sides + k), b = base + uint32_t(i * sides + (k + 1) % sides); m.quad(a, b, b + sides, a + sides, mat, seed); }
  if (cap) for (int e = 0; e < 2; e++) { size_t i = e ? n - 1 : 0; V3 nn = e ? norm(p[n - 1] - p[n - 2]) : norm(p[0] - p[1]); uint32_t c = m.vert(p[i], nn, V3(e ? L : 0, 0, 0) + texOff), s0 = uint32_t(m.P.size());
    for (int k = 0; k < sides; k++) { V3 q = m.P[base + i * sides + k], tx = m.T[base + i * sides + k]; m.vert(q, nn, tx); }
    for (int k = 0; k < sides; k++) m.tri(c, s0 + k, s0 + (k + 1) % sides, mat, seed); }
}
// Parametric grid: fn(u,v) -> position, tex(u,v) -> texture coordinate; smooth normals.
inline void addGrid(Mesh& m, int nu, int nv, int mat, float seed, const std::function<V3(float, float)>& fn, const std::function<V3(float, float)>& tex) {
  uint32_t base = uint32_t(m.P.size()); std::vector<V3> P(size_t(nu + 1) * (nv + 1)), N(P.size());
  for (int j = 0; j <= nv; j++) for (int i = 0; i <= nu; i++) P[j * (nu + 1) + i] = fn(float(i) / nu, float(j) / nv);
  auto id = [&](int i, int j) { return size_t(j) * (nu + 1) + i; };
  for (int j = 0; j < nv; j++) for (int i = 0; i < nu; i++) { V3 n = cross(P[id(i + 1, j + 1)] - P[id(i, j)], P[id(i, j + 1)] - P[id(i + 1, j)]); N[id(i, j)] += n; N[id(i + 1, j)] += n; N[id(i, j + 1)] += n; N[id(i + 1, j + 1)] += n; }
  for (int j = 0; j <= nv; j++) for (int i = 0; i <= nu; i++) m.vert(P[id(i, j)], norm(N[id(i, j)]), tex(float(i) / nu, float(j) / nv));
  for (int j = 0; j < nv; j++) for (int i = 0; i < nu; i++) m.quad(base + uint32_t(id(i, j)), base + uint32_t(id(i + 1, j)), base + uint32_t(id(i + 1, j + 1)), base + uint32_t(id(i, j + 1)), mat, seed);
}
// Terrain over a rectangle in x,z, texture coordinate = world position.
inline void addTerrain(Mesh& m, float x0, float z0, float x1, float z1, int nx, int nz, int mat, const std::function<float(float, float)>& h) {
  auto fn = [&](float u, float v) { float x = mix(x0, x1, u), z = mix(z0, z1, v); return V3(x, h(x, z), z); }; addGrid(m, nx, nz, mat, 0, fn, fn);
}
// Bend the shading normal by the slope of a height function h(texture point), in metres.
template <class H> inline void bump(Surf& s, const H& h, float e, float k = 1) {
  float c = h(s.t); V3 g = s.tx * ((h(s.t + s.du * e) - c) / e) + s.ty * ((h(s.t + s.dv * e) - c) / e);
  g = g - s.n * dot(g, s.n); s.n = norm(s.n - g * k);
}
