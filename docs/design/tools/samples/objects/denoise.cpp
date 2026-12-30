// Dual-buffer non-local means: weights come from one half of the samples and are
// applied to the other half, guided by albedo, normal and depth. Usage: denoise in.raw out.raw strength
#include "render.h"
int main(int argc, char** argv) {
  if (argc < 4) return 1;
  FILE* f = std::fopen(argv[1], "rb"); int hd[2]; if (!f || std::fread(hd, 4, 2, f) != 2) return 1;
  int W = hd[0], H = hd[1]; std::vector<Pixel> p(size_t(W) * H), o; if (std::fread(p.data(), sizeof(Pixel), p.size(), f) != p.size()) return 1; std::fclose(f); o = p;
  float k = float(atof(argv[3])); const int R = 5, Q = 1; auto at = [&](int x, int y) { return size_t(clampf(y, 0, H - 1)) * W + size_t(clampf(x, 0, W - 1)); };
  // work in a compressed domain so that highlights do not dominate
  auto enc = [](V3 c) { return V3(std::sqrt(std::max(c.x, 0.f)), std::sqrt(std::max(c.y, 0.f)), std::sqrt(std::max(c.z, 0.f))); };
  std::vector<V3> e[2], var(p.size()), alb(p.size()); for (int h = 0; h < 2; h++) { e[h].resize(p.size()); for (size_t i = 0; i < p.size(); i++) e[h][i] = enc(p[i].col[h]); }
  for (size_t i = 0; i < p.size(); i++) alb[i] = enc(p[i].alb);
  for (int y = 0; y < H; y++) for (int x = 0; x < W; x++) { V3 v(0); for (int j = -2; j <= 2; j++) for (int i = -2; i <= 2; i++) { V3 d = e[0][at(x + i, y + j)] - e[1][at(x + i, y + j)]; v += d * d; } var[at(x, y)] = v * (0.5f / 25) + V3(1e-6f); }
  std::atomic<int> row(0);
  auto job = [&]() { for (int y; (y = row++) < H;) for (int x = 0; x < W; x++) {
    size_t c = at(x, y); V3 sum[2]; float ws[2] = {0, 0};
    for (int j = -R; j <= R; j++) for (int i = -R; i <= R; i++) {
      if (x + i < 0 || y + j < 0 || x + i >= W || y + j >= H) continue; size_t q = at(x + i, y + j);
      V3 da = alb[q] - alb[c], dn = p[q].nrm - p[c].nrm; float ft = dot(da, da) / 0.004f + dot(dn, dn) / 0.12f + sq((p[q].depth - p[c].depth) / (0.06f * p[c].depth + 1e-3f)); if (ft > 12) continue;
      for (int h = 0; h < 2; h++) {
        float d2 = 0; for (int b = -Q; b <= Q; b++) for (int a = -Q; a <= Q; a++) { size_t u = at(x + a, y + b), v = at(x + i + a, y + j + b); V3 d = e[h][u] - e[h][v], vr = var[u] + vmin(var[u], var[v]); d = (d * d - vr) / (V3(1e-7f) + (var[u] + var[v]) * (k * k)); d2 += d.x + d.y + d.z; }
        float w = std::exp(-std::max(0.f, d2 / 27) - ft); sum[1 - h] += p[q].col[1 - h] * w; ws[1 - h] += w; }
    }
    for (int h = 0; h < 2; h++) o[c].col[h] = sum[h] / ws[h];
  } };
  std::thread a(job), b(job); a.join(); b.join();
  f = std::fopen(argv[2], "wb"); std::fwrite(hd, 4, 2, f); std::fwrite(o.data(), sizeof(Pixel), o.size(), f); std::fclose(f); return 0;
}
