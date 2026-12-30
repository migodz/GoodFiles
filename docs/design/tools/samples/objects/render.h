// Path tracer: thin-lens camera, sun + procedural sky, layered BSDF with thin
// translucency (leaves, petals), height fog and single-scattered light shafts.
#pragma once
#include "bvh.h"
#include <atomic>
#include <thread>

struct Surf {
  V3 p, ng, n, t, wo, po;       // world position, geometric + shading normal, texture coordinate, view dir, object position
  V3 tx, ty, du, dv;            // world tangents and the texture-space change per metre along them
  float seed, iseed, dist; int mat, bounce;
  V3 alb{0.5f}, trans{0.f}, emit{0.f}, tint{1.f};  // outputs: reflection, transmission, emission, specular tint
  float rough = 0.6f, spec = 0.04f;
};
struct Scene {
  World w;
  V3 eye{0, 1.6f, 0}, at{0, 1.6f, -1}, up{0, 1, 0};
  float fov = 45, aperture = 0, focus = 10, shiftX = 0, shiftY = 0;  // shift in units of half image height
  V3 sunDir{0, 1, 0}, sunCol{0.f}; float sunRad = 0.0047f;
  std::function<V3(V3)> sky, skyCam;                 // skyCam: optional detailed version for camera rays
  std::function<void(Surf&)> shade;
  bool fogSky = false; float fogD = 0, fogH = 1e9f, fogY = 0; V3 fogAmb{0.f}, fogAlb{1.f}; std::function<V3(V3)> fogCol; // height fog
  float shaft = 0, shaftG = 0.6f, shaftMax = 200; int shaftN = 1; std::function<float(V3)> fogMod;  // sun shafts
  int bounces = 5; bool bumpFirstOnly = false; float clampv = 20, eps = 1e-4f;
};

inline float opticalDepth(const Scene& s, V3 o, V3 d, float t) {
  if (s.fogD <= 0) return 0;
  float k = d.y / s.fogH, e = s.fogD * std::exp(clampf(-(o.y - s.fogY) / s.fogH, -20, 20)), x = k * t;
  return std::fabs(x) < 1e-4f ? e * t : e * (1 - std::exp(clampf(-x, -40, 40))) / k;
}
inline float ggxG1(float c, float a2) { return 2 * c / (c + std::sqrt(a2 + (1 - a2) * c * c)); }
inline float fresnel(const Surf& s, float c) { float m = std::max(1 - s.rough, s.spec), f = 1 - sat(c), f2 = f * f; return s.spec + (m - s.spec) * f2 * f2 * f; }
inline V3 evalBsdf(const Surf& s, V3 wi) {  // times cosine
  float side = dot(wi, s.ng), c = dot(wi, s.n), v = std::max(dot(s.wo, s.n), 1e-3f);
  if (side < 0) return c < 0 ? s.trans * (-c / PI) : V3(0);
  if (c <= 0) return V3(0);
  V3 r = s.alb * (c / PI * (1 - fresnel(s, v)));
  if (s.spec > 0) {
    V3 h = norm(wi + s.wo); float a = std::max(s.rough * s.rough, 0.002f), a2 = a * a, nh = dot(h, s.n), q = nh * nh * (a2 - 1) + 1;
    r += s.tint * (a2 / (PI * q * q) * ggxG1(c, a2) * ggxG1(v, a2) * fresnel(s, dot(h, s.wo)) / (4 * v));
  }
  return r;
}
inline V3 coneSample(V3 d, float rad, float a, float b) { Frame f = frameZ(d); float r = std::sqrt(a) * rad, p = 2 * PI * b; return norm(d + f.x * (r * std::cos(p)) + f.y * (r * std::sin(p))); }

struct Pixel { V3 col[2], vol, alb, nrm; float depth = 0; };

inline V3 clampL(V3 v, float m) { float l = maxc(v); if (!(l < 1e20f)) return V3(0); return l > m ? v * (m / l) : v; }

inline void tracePath(const Scene& sc, Sampler& smp, V3 o, V3 d, Pixel& px, int half) {
  V3 L(0), beta(1); bool sharp = true; 
  for (int b = 0;; b++) {
    Hit h; bool hit = sc.w.trace<false>(o, d, h); float t = hit ? h.t : 1e5f;
    if (sc.fogD > 0) {
      if (b == 0 && sc.shaft > 0) {  // single scattering of direct sun along the camera ray
        float tm = std::min(t, sc.shaftMax); V3 acc(0);
        float mu = dot(d, sc.sunDir), g = sc.shaftG, ph = (1 - g * g) / (4 * PI * std::pow(1 + g * g - 2 * g * mu, 1.5f));
        for (int i = 0; i < sc.shaftN; i++) {
          float x, y; smp.get2(x, y); float s = (i + x) / sc.shaftN; float ts = tm * s; V3 q = o + d * ts;
          float dens = sc.fogD * std::exp(clampf(-(q.y - sc.fogY) / sc.fogH, -20, 20)) * (sc.fogMod ? sc.fogMod(q) : 1);
          V3 l = coneSample(sc.sunDir, sc.sunRad, y, smp.get1()); Hit sh; if (sc.w.trace<true>(q, l, sh)) continue;
          acc += sc.sunCol * (dens * ph * tm / sc.shaftN * std::exp(-opticalDepth(sc, o, d, ts) - opticalDepth(sc, q, sc.sunDir, 1e4f)));
        }
        px.vol += acc * sc.shaft;
      }
      float T = hit || sc.fogSky ? std::exp(-opticalDepth(sc, o, d, t)) : 1; L += beta * (sc.fogCol ? sc.fogCol(d) : sc.fogAmb) * (1 - T); beta *= T;
    }
    if (!hit) {
      V3 e = b == 0 && sc.skyCam ? sc.skyCam(d) : sc.sky(d);
      if (sharp && b > 0 && dot(d, sc.sunDir) > std::cos(sc.sunRad)) e += sc.sunCol / (PI * sq(sc.sunRad));
      L += b ? clampL(beta * e, sc.clampv) : beta * e;
      if (b == 0) { px.alb += V3(1); px.depth += 1e4f; }
      break;
    }
    const Inst& in = sc.w.inst[h.inst]; const Mesh& m = *sc.w.meshes[in.mesh]; const Tri& f = m.F[h.tri];
    float w0 = 1 - h.u - h.v; Surf s; s.wo = -d; s.mat = f.mat; s.seed = f.seed; s.iseed = in.seed; s.dist = h.t; s.bounce = b;
    s.p = o + d * h.t; s.po = m.P[f.v[0]] * w0 + m.P[f.v[1]] * h.u + m.P[f.v[2]] * h.v;
    s.t = m.T[f.v[0]] * w0 + m.T[f.v[1]] * h.u + m.T[f.v[2]] * h.v;
    s.ng = in.nrm(cross(m.P[f.v[1]] - m.P[f.v[0]], m.P[f.v[2]] - m.P[f.v[0]]));
    s.n = in.nrm(m.N[f.v[0]] * w0 + m.N[f.v[1]] * h.u + m.N[f.v[2]] * h.v);
    if (dot(s.ng, s.wo) < 0) s.ng = -s.ng;
    if (b == 0 || !sc.bumpFirstOnly) {
      V3 E1 = in.f.vec(m.P[f.v[1]] - m.P[f.v[0]]), E2 = in.f.vec(m.P[f.v[2]] - m.P[f.v[0]]), T1 = m.T[f.v[1]] - m.T[f.v[0]], T2 = m.T[f.v[2]] - m.T[f.v[0]];
      Frame fr = frameZ(s.ng); s.tx = fr.x; s.ty = fr.y; float a = dot(E1, E1), g = dot(E1, E2), c = dot(E2, E2), det = std::max(a * c - g * g, 1e-24f);
      auto map = [&](V3 x) { float p = dot(x, E1), q = dot(x, E2); return T1 * ((c * p - g * q) / det) + T2 * ((a * q - g * p) / det); }; s.du = map(s.tx); s.dv = map(s.ty);
    }
    if (dot(s.n, s.ng) < 0) s.n = -s.n;
    sc.shade(s);
    float nv = dot(s.n, s.wo); if (nv < 0.02f) s.n = norm(s.n + s.wo * (0.02f - nv));
    if (b == 0) { px.alb += s.alb + s.trans; px.nrm += s.n; px.depth += h.t; }
    L += beta * s.emit;
    float e = sc.eps + 2e-6f * (std::fabs(s.p.x) + std::fabs(s.p.y) + std::fabs(s.p.z));
    bool mirror = s.rough < 0.08f;
    if (maxc(sc.sunCol) > 0) {
      float x, y; smp.get2(x, y); V3 l = coneSample(sc.sunDir, sc.sunRad, x, y);
      Surf q = s; if (mirror) q.spec = 0;
      V3 fr = evalBsdf(q, l); if (mirror) fr *= 1 - fresnel(s, dot(s.n, s.wo));
      if (maxc(fr) > 0) { Hit sh; if (!sc.w.trace<true>(s.p + s.ng * (dot(l, s.ng) > 0 ? e : -e), l, sh)) {
        V3 c = beta * fr * sc.sunCol; if (sc.fogD > 0) c *= std::exp(-opticalDepth(sc, s.p, l, 1e4f)); L += b ? clampL(c, sc.clampv) : c; } }
    }
    if (b >= sc.bounces) break;
    float F = fresnel(s, dot(s.n, s.wo)), wd = lum(s.alb) * (1 - F), wt = lum(s.trans), ws = s.spec > 0 ? F * lum(s.tint) : 0, sum = wd + wt + ws;
    if (sum < 1e-5f) break;
    if (ws > 0) { ws = std::max(ws, 0.1f * sum); sum = wd + wt + ws; }
    float x, y, pick = smp.get1() * sum; smp.get2(x, y); V3 wi;
    if (pick < ws) {
      float a = std::max(s.rough * s.rough, 0.001f), a2 = a * a; Frame fr = frameZ(s.n); V3 v(dot(s.wo, fr.x), dot(s.wo, fr.y), dot(s.wo, fr.z));
      V3 vh = norm(V3(a * v.x, a * v.y, v.z)); float lx = sq(vh.x) + sq(vh.y); V3 t1 = lx > 1e-9f ? V3(-vh.y, vh.x, 0) / std::sqrt(lx) : V3(1, 0, 0), t2 = cross(vh, t1);
      float r = std::sqrt(x), ph = 2 * PI * y, p1 = r * std::cos(ph), p2 = r * std::sin(ph), k = 0.5f * (1 + vh.z); p2 = (1 - k) * std::sqrt(std::max(0.f, 1 - p1 * p1)) + k * p2;
      V3 nh = t1 * p1 + t2 * p2 + vh * std::sqrt(std::max(0.f, 1 - p1 * p1 - p2 * p2)); V3 hl = norm(V3(a * nh.x, a * nh.y, std::max(1e-6f, nh.z)));
      V3 hv = fr.vec(hl); wi = norm(hv * (2 * dot(s.wo, hv)) - s.wo); float c = dot(wi, s.n); if (c <= 0) break;
      if (dot(wi, s.ng) < 0) wi = norm(wi - s.ng * (1.02f * dot(wi, s.ng)));
      beta *= s.tint * (fresnel(s, dot(hv, s.wo)) * ggxG1(c, a2) * sum / ws); sharp = mirror; o = s.p + s.ng * e;
    } else {
      float r = std::sqrt(x), ph = 2 * PI * y; Frame fr = frameZ(s.n); wi = norm(fr.vec(V3(r * std::cos(ph), r * std::sin(ph), std::sqrt(std::max(0.f, 1 - x)))));
      sharp = false;
      if (pick < ws + wd) { if (dot(wi, s.ng) < 0) wi = norm(wi - s.ng * (1.02f * dot(wi, s.ng))); beta *= s.alb * ((1 - F) * sum / wd); o = s.p + s.ng * e; }
      else { wi = -wi; if (dot(wi, s.ng) > 0) wi = norm(wi - s.ng * (1.02f * dot(wi, s.ng))); beta *= s.trans * (sum / wt); o = s.p - s.ng * e; }
    }
    d = wi;
    if (b >= 2) { float p = std::min(0.95f, maxc(beta)); if (smp.get1() >= p) break; beta = beta / p; }
  }
  px.col[half] += L;
}

inline std::vector<Pixel> renderImage(const Scene& sc, int W, int H, int spp, int threads, int x0, int y0, int x1, int y1, uint32_t seed) {
  int w = x1 - x0, h = y1 - y0; std::vector<Pixel> img(size_t(w) * h);
  Frame c; c.z = norm(sc.eye - sc.at); c.x = norm(cross(sc.up, c.z)); c.y = cross(c.z, c.x); c.o = sc.eye;
  float th = std::tan(sc.fov * PI / 360), asp = float(W) / H; const int TS = 16; std::atomic<int> next(0); int tx = (w + TS - 1) / TS, ty = (h + TS - 1) / TS;
  auto job = [&]() {
    for (int k; (k = next++) < tx * ty;) for (int y = (k / tx) * TS; y < std::min(h, (k / tx + 1) * TS); y++) for (int x = (k % tx) * TS; x < std::min(w, (k % tx + 1) * TS); x++) {
      Pixel& px = img[size_t(y) * w + x]; uint32_t sd = hcomb(hcomb(uint32_t(x + x0), uint32_t(y + y0)), seed);
      for (int s = 0; s < spp; s++) {
        Sampler smp(uint32_t(s), sd); float a, b, u, v; smp.get2(a, b); smp.get2(u, v);
        // gaussian-like pixel filter through a tent warp
        auto tent = [](float q) { return q < 0.5f ? std::sqrt(2 * q) - 1 : 1 - std::sqrt(2 - 2 * q); };
        float X = ((x + x0 + 0.5f + tent(a) * 0.85f) / W * 2 - 1) * asp, Y = 1 - (y + y0 + 0.5f + tent(b) * 0.85f) / H * 2;
        V3 dl((X + sc.shiftX) * th, (Y + sc.shiftY) * th, -1), fp = dl * sc.focus; float r = std::sqrt(u) * sc.aperture, ph = 2 * PI * v; V3 lp(r * std::cos(ph), r * std::sin(ph), 0);
        tracePath(sc, smp, c.pt(lp), norm(c.vec(fp - lp)), px, s & 1);
      }
      float i2 = 2.f / spp, i1 = 1.f / spp; px.col[0] *= i2; px.col[1] *= i2; px.vol *= i1; px.alb *= i1; px.nrm *= i1; px.depth *= i1;
    }
  };
  std::vector<std::thread> ts; for (int i = 0; i < threads; i++) ts.emplace_back(job); for (auto& t : ts) t.join();
  return img;
}
