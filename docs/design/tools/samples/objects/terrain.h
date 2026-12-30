// Height maps with particle-based hydraulic erosion.
#pragma once
#include "build.h"
struct HMap {
  int W, H; float cell; std::vector<float> h;
  HMap(int w, int hh, float c) : W(w), H(hh), cell(c), h(size_t(w) * hh, 0) {}
  float& at(int x, int y) { return h[size_t(y) * W + x]; } float at(int x, int y) const { return h[size_t(clampf(y, 0, H - 1)) * W + size_t(clampf(x, 0, W - 1))]; }
  float get(float x, float y) const { x = clampf(x, 0, W - 1.001f); y = clampf(y, 0, H - 1.001f); int i = int(x), j = int(y); float u = x - i, v = y - j; return mix(mix(at(i, j), at(i + 1, j), u), mix(at(i, j + 1), at(i + 1, j + 1), u), v); }
  void erode(int drops, uint64_t seed, float strength = 1) {
    Rng r(seed); for (int n = 0; n < drops; n++) {
      float x = r.r(2, W - 3), y = r.r(2, H - 3), dx = 0, dy = 0, sp = 1, wa = 1, sed = 0;
      for (int k = 0; k < 90; k++) {
        int i = int(x), j = int(y); float u = x - i, v = y - j, a = at(i, j), b = at(i + 1, j), c = at(i, j + 1), d = at(i + 1, j + 1); float gx = ((b - a) * (1 - v) + (d - c) * v) / cell, gy = ((c - a) * (1 - u) + (d - b) * u) / cell, h0 = mix(mix(a, b, u), mix(c, d, u), v);
        dx = dx * 0.12f - gx * 0.88f; dy = dy * 0.12f - gy * 0.88f; float l = std::sqrt(dx * dx + dy * dy); if (l < 1e-6f) break; dx /= l; dy /= l; float nx = x + dx, ny = y + dy; if (nx < 1 || ny < 1 || nx > W - 3 || ny > H - 3) break;
        float dh = get(nx, ny) - h0, cap = std::max(-dh / cell, 0.01f) * sp * wa * 4.0f * cell * 0.25f, am;
        if (sed > cap || dh > 0) am = dh > 0 ? std::min(dh, sed) : (sed - cap) * 0.3f; else am = -std::min((cap - sed) * 0.3f * strength, -dh);
        sed -= am;
        if (am > 0) { at(i, j) += am * (1 - u) * (1 - v); at(i + 1, j) += am * u * (1 - v); at(i, j + 1) += am * (1 - u) * v; at(i + 1, j + 1) += am * u * v; }
        else { float ws = 0; const float R = 2.4f; for (int q = -2; q <= 3; q++) for (int p = -2; p <= 3; p++) ws += std::max(0.f, R - std::sqrt(sq(p - u) + sq(q - v))); for (int q = -2; q <= 3; q++) for (int p = -2; p <= 3; p++) { int X = i + p, Y = j + q; if (X < 0 || Y < 0 || X >= W || Y >= H) continue; at(X, Y) += am * std::max(0.f, R - std::sqrt(sq(p - u) + sq(q - v))) / ws; } }
        sp = std::sqrt(std::max(0.05f, sp * sp - dh / cell * 0.6f)); wa *= 0.985f; x = nx; y = ny;
      }
    }
  }
  // grid cell (0,0) sits at world (x0,z0); rows run towards -z
  void mesh(Mesh& m, float x0, float z0, float y0, int mat) const { addGrid(m, W - 1, H - 1, mat, 0, [&](float u, float v) { int i = int(u * (W - 1) + 0.5f), j = int(v * (H - 1) + 0.5f); return V3(x0 + i * cell, y0 + at(i, j), z0 - j * cell); }, [&](float u, float v) { int i = int(u * (W - 1) + 0.5f), j = int(v * (H - 1) + 0.5f); return V3(x0 + i * cell, at(i, j), z0 - j * cell); }); }
};
