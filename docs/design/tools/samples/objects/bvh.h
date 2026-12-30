// Triangle meshes, instances and an 8-wide bounding volume hierarchy
// (GCC/Clang vector extensions, so no architecture-specific intrinsics are required).
#pragma once
#include "math.h"
typedef float f8 __attribute__((vector_size(32)));
typedef int32_t i8 __attribute__((vector_size(32)));
inline f8 splat(float x) { return f8{x, x, x, x, x, x, x, x}; }
inline f8 min8(f8 a, f8 b) { return a < b ? a : b; }
inline f8 max8(f8 a, f8 b) { return a > b ? a : b; }
#ifdef __AVX__
#include <immintrin.h>
inline int mask8(i8 m) { return _mm256_movemask_ps((__m256)m); }
#else
inline int mask8(i8 m) { int r = 0; for (int i = 0; i < 8; i++) r |= (m[i] < 0) << i; return r; }
#endif

struct Box { V3 lo{1e30f}, hi{-1e30f};
  void add(V3 p) { lo = vmin(lo, p); hi = vmax(hi, p); }
  void add(const Box& b) { lo = vmin(lo, b.lo); hi = vmax(hi, b.hi); }
  float area() const { V3 d = hi - lo; return d.x < 0 ? 0 : d.x * d.y + d.y * d.z + d.z * d.x; } };
struct Tri { uint32_t v[3]; int mat; float seed; };
struct Node8 { f8 b[3][2]; uint32_t child[8]; };  // child: high bit = leaf, else node index
struct Pack { f8 v0[3], e1[3], e2[3]; uint32_t id[8]; };
const uint32_t LEAF_BIT = 0x80000000u, NO_HIT = 0xffffffffu;

struct Bvh {
  std::vector<Node8> nodes; std::vector<uint32_t> order; std::vector<std::pair<uint32_t, uint32_t>> leaves; Box box;
  struct Bin { Box b; int l, r; uint32_t s, n; };
  std::vector<Bin> tmp;
  int split(std::vector<Box>& pb, std::vector<V3>& c, uint32_t s, uint32_t n, uint32_t maxLeaf) {
    int me = int(tmp.size()); tmp.push_back({}); Box b, cb;
    for (uint32_t i = s; i < s + n; i++) { b.add(pb[order[i]]); cb.add(c[order[i]]); }
    tmp[me].b = b; tmp[me].s = s; tmp[me].n = n; tmp[me].l = -1;
    if (n <= 1) return me;
    const int B = 16; float best = 1e30f; int ba = -1, bs = 0;
    for (int a = 0; a < 3; a++) {
      float ext = cb.hi[a] - cb.lo[a]; if (ext < 1e-12f) continue;
      Box bb[B]; int cnt[B] = {}; float k = B * 0.9999f / ext;
      for (uint32_t i = s; i < s + n; i++) { int j = int((c[order[i]][a] - cb.lo[a]) * k); bb[j].add(pb[order[i]]); cnt[j]++; }
      float ra[B]; int rn[B]; Box r; int m = 0;
      for (int j = B - 1; j > 0; j--) { r.add(bb[j]); m += cnt[j]; ra[j] = r.area(); rn[j] = m; }
      Box l; m = 0;
      for (int j = 0; j < B - 1; j++) { l.add(bb[j]); m += cnt[j]; if (!m || !rn[j + 1]) continue;
        float cost = l.area() * m + ra[j + 1] * rn[j + 1]; if (cost < best) { best = cost; ba = a; bs = j; } }
    }
    if (n <= maxLeaf && (ba < 0 || best * 0.25f + b.area() >= b.area() * n * 0.25f)) return me;
    uint32_t mid;
    if (ba < 0) mid = s + n / 2;
    else {
      float ext = cb.hi[ba] - cb.lo[ba], k = B * 0.9999f / ext, lo = cb.lo[ba];
      mid = uint32_t(std::partition(order.begin() + s, order.begin() + s + n, [&](uint32_t i) { return int((c[i][ba] - lo) * k) <= bs; }) - order.begin());
      if (mid == s || mid == s + n) mid = s + n / 2;
    }
    int l = split(pb, c, s, mid - s, maxLeaf), r = split(pb, c, mid, s + n - mid, maxLeaf);
    tmp[me].l = l; tmp[me].r = r; return me;
  }
  uint32_t collapse(int t) {
    if (tmp[t].l < 0) { leaves.push_back({tmp[t].s, tmp[t].n}); return LEAF_BIT | uint32_t(leaves.size() - 1); }
    int kids[8], n = 2; kids[0] = tmp[t].l; kids[1] = tmp[t].r;
    while (n < 8) {
      int bi = -1; float ba = -1;
      for (int i = 0; i < n; i++) if (tmp[kids[i]].l >= 0 && tmp[kids[i]].b.area() > ba) { ba = tmp[kids[i]].b.area(); bi = i; }
      if (bi < 0) break;
      int k = kids[bi]; kids[bi] = tmp[k].l; kids[n++] = tmp[k].r;
    }
    uint32_t me = uint32_t(nodes.size()); nodes.push_back({});
    for (int i = 0; i < 8; i++) {
      Box b; uint32_t ch = NO_HIT; if (i < n) { b = tmp[kids[i]].b; ch = collapse(kids[i]); }
      for (int a = 0; a < 3; a++) { nodes[me].b[a][0][i] = b.lo[a]; nodes[me].b[a][1][i] = b.hi[a]; }
      nodes[me].child[i] = ch;
    }
    return me;
  }
  uint32_t root = 0;
  void build(std::vector<Box>& pb, uint32_t maxLeaf) {
    std::vector<V3> c(pb.size()); order.resize(pb.size());
    for (size_t i = 0; i < pb.size(); i++) { c[i] = (pb[i].lo + pb[i].hi) * 0.5f; order[i] = uint32_t(i); box.add(pb[i]); }
    if (pb.empty()) return;
    tmp.reserve(pb.size()); split(pb, c, 0, uint32_t(pb.size()), maxLeaf); root = collapse(0); std::vector<Bin>().swap(tmp);
  }
};

struct Ray { V3 o, d; float tmax; };
struct Hit { float t = 1e30f, u = 0, v = 0; uint32_t tri = NO_HIT; int inst = -1; };

struct RayK { f8 o[3], id[3]; int near[3]; };
inline RayK prep(V3 o, V3 d) {
  RayK k; for (int a = 0; a < 3; a++) { float x = d[a]; if (std::fabs(x) < 1e-18f) x = x < 0 ? -1e-18f : 1e-18f; k.o[a] = splat(o[a]); k.id[a] = splat(1 / x); k.near[a] = x < 0; }
  return k;
}
// returns hit mask and entry distances
inline int hitBoxes(const Node8& n, const RayK& k, float tmax, f8& tn) {
  tn = max8(max8((n.b[0][k.near[0]] - k.o[0]) * k.id[0], (n.b[1][k.near[1]] - k.o[1]) * k.id[1]), max8((n.b[2][k.near[2]] - k.o[2]) * k.id[2], splat(0)));
  f8 tf = min8(min8((n.b[0][1 - k.near[0]] - k.o[0]) * k.id[0], (n.b[1][1 - k.near[1]] - k.o[1]) * k.id[1]), min8((n.b[2][1 - k.near[2]] - k.o[2]) * k.id[2], splat(tmax)));
  return mask8(tn <= tf * splat(1.0000005f));
}

struct Mesh {
  std::vector<V3> P, N, T;  // position, normal, solid texture coordinate
  std::vector<Tri> F; Bvh bvh; std::vector<Pack> packs;
  uint32_t vert(V3 p, V3 n, V3 t) { P.push_back(p); N.push_back(n); T.push_back(t); return uint32_t(P.size() - 1); }
  void tri(uint32_t a, uint32_t b, uint32_t c, int m, float s) { F.push_back({{a, b, c}, m, s}); }
  void quad(uint32_t a, uint32_t b, uint32_t c, uint32_t d, int m, float s) { tri(a, b, c, m, s); tri(a, c, d, m, s); }
  void build() {
    std::vector<Box> pb(F.size());
    for (size_t i = 0; i < F.size(); i++) for (int k = 0; k < 3; k++) pb[i].add(P[F[i].v[k]]);
    bvh.build(pb, 8); packs.resize(bvh.leaves.size());
    for (size_t l = 0; l < packs.size(); l++) for (int i = 0; i < 8; i++) {
      Pack& p = packs[l]; bool ok = uint32_t(i) < bvh.leaves[l].second; uint32_t id = ok ? bvh.order[bvh.leaves[l].first + i] : NO_HIT; V3 a, e1, e2;
      if (ok) { a = P[F[id].v[0]]; e1 = P[F[id].v[1]] - a; e2 = P[F[id].v[2]] - a; }
      for (int k = 0; k < 3; k++) { p.v0[k][i] = a[k]; p.e1[k][i] = e1[k]; p.e2[k][i] = e2[k]; } p.id[i] = id;
    }
  }
  void computeNormals() {  // smooth normals from shared vertices
    for (auto& n : N) n = V3(0);
    for (auto& f : F) { V3 n = cross(P[f.v[1]] - P[f.v[0]], P[f.v[2]] - P[f.v[0]]); for (int k = 0; k < 3; k++) N[f.v[k]] += n; }
    for (auto& n : N) n = norm(n);
  }
  template <bool ANY> bool trace(V3 o, V3 d, Hit& h) const {
    if (packs.empty()) return false;
    RayK k = prep(o, d); uint32_t st[128]; float sd[128]; int sp = 0; st[sp] = bvh.root; sd[sp++] = 0; bool any = false;
    f8 ox = k.o[0], oy = k.o[1], oz = k.o[2], dx = splat(d.x), dy = splat(d.y), dz = splat(d.z);
    while (sp) {
      uint32_t n = st[--sp]; if (sd[sp] > h.t) continue;
      if (n & LEAF_BIT) {
        const Pack& p = packs[n & ~LEAF_BIT];
        f8 px = dy * p.e2[2] - dz * p.e2[1], py = dz * p.e2[0] - dx * p.e2[2], pz = dx * p.e2[1] - dy * p.e2[0];
        f8 inv = splat(1) / (p.e1[0] * px + p.e1[1] * py + p.e1[2] * pz);
        f8 tx = ox - p.v0[0], ty = oy - p.v0[1], tz = oz - p.v0[2]; f8 u = (tx * px + ty * py + tz * pz) * inv;
        f8 qx = ty * p.e1[2] - tz * p.e1[1], qy = tz * p.e1[0] - tx * p.e1[2], qz = tx * p.e1[1] - ty * p.e1[0];
        f8 v = (dx * qx + dy * qy + dz * qz) * inv, t = (p.e2[0] * qx + p.e2[1] * qy + p.e2[2] * qz) * inv; f8 z = splat(0);
        int m = mask8((u >= z) & (v >= z) & (u + v <= splat(1)) & (t > z) & (t < splat(h.t)));
        while (m) { int i = __builtin_ctz(m); m &= m - 1; if (t[i] < h.t && p.id[i] != NO_HIT) { h.t = t[i]; h.u = u[i]; h.v = v[i]; h.tri = p.id[i]; any = true; if (ANY) return true; } }
        continue;
      }
      const Node8& nd = bvh.nodes[n]; f8 tn; int m = hitBoxes(nd, k, h.t, tn); int base = sp;
      while (m) { int i = __builtin_ctz(m); m &= m - 1; if (nd.child[i] == NO_HIT) continue; float t = tn[i]; int j = sp++;
        if (!ANY) while (j > base && sd[j - 1] < t) { sd[j] = sd[j - 1]; st[j] = st[j - 1]; j--; }
        sd[j] = t; st[j] = nd.child[i]; }
    }
    return any;
  }
};

struct Inst {  // object to world: p' = o + x*p.x + y*p.y + z*p.z
  int mesh; Frame f; V3 ix, iy, iz; float seed;
  V3 toObj(V3 v) const { return {dot(ix, v), dot(iy, v), dot(iz, v)}; }
  V3 nrm(V3 n) const { return norm(ix * n.x + iy * n.y + iz * n.z); }
};
struct World {
  std::vector<Mesh*> meshes; std::vector<Inst> inst; Bvh top;
  int addMesh(Mesh* m) { m->build(); meshes.push_back(m); return int(meshes.size() - 1); }
  void add(int mesh, Frame f, float seed = 0) {
    Inst i; i.mesh = mesh; i.f = f; i.seed = seed;
    V3 cx = cross(f.y, f.z), cy = cross(f.z, f.x), cz = cross(f.x, f.y); float det = dot(f.x, cx);
    i.ix = cx / det; i.iy = cy / det; i.iz = cz / det; inst.push_back(i);
  }
  // upright placement: yaw, uniform scale, optional lean and mirrored variant
  void place(int mesh, V3 p, float yaw, float s, float seed, V3 up = V3(0, 1, 0), bool flip = false) {
    V3 x(std::cos(yaw), 0, std::sin(yaw)); V3 z = norm(cross(x, up)); x = cross(up, z);
    add(mesh, Frame{x * (flip ? -s : s), up * s, z * s, p}, seed);
  }
  void build() {
    std::vector<Box> pb(inst.size());
    for (size_t i = 0; i < inst.size(); i++) { const Box& b = meshes[inst[i].mesh]->bvh.box;
      for (int c = 0; c < 8; c++) pb[i].add(inst[i].f.pt({c & 1 ? b.hi.x : b.lo.x, c & 2 ? b.hi.y : b.lo.y, c & 4 ? b.hi.z : b.lo.z})); }
    top.build(pb, 1);
  }
  template <bool ANY> bool trace(V3 o, V3 d, Hit& h) const {
    if (inst.empty()) return false;
    RayK k = prep(o, d); uint32_t st[256]; float sd[256]; int sp = 0; st[sp] = top.root; sd[sp++] = 0; bool any = false;
    while (sp) {
      uint32_t n = st[--sp]; if (sd[sp] > h.t) continue;
      if (n & LEAF_BIT) {
        auto lf = top.leaves[n & ~LEAF_BIT];
        for (uint32_t j = 0; j < lf.second; j++) { int id = int(top.order[lf.first + j]); const Inst& in = inst[id];
          if (meshes[in.mesh]->trace<ANY>(in.toObj(o - in.f.o), in.toObj(d), h)) { h.inst = id; any = true; if (ANY) return true; } }
        continue;
      }
      const Node8& nd = top.nodes[n]; f8 tn; int m = hitBoxes(nd, k, h.t, tn); int base = sp;
      while (m) { int i = __builtin_ctz(m); m &= m - 1; if (nd.child[i] == NO_HIT) continue; float t = tn[i]; int j = sp++;
        if (!ANY) while (j > base && sd[j - 1] < t) { sd[j] = sd[j - 1]; st[j] = st[j - 1]; j--; }
        sd[j] = t; st[j] = nd.child[i]; }
    }
    return any;
  }
};
