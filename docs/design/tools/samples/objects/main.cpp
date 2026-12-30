// Command line: render <scene> <width> <height> <samples> <out.raw> [threads] [x0 y0 x1 y1]
// The raw file holds two half-sample colour buffers plus features; film.py develops it.
#include "scenes.h"
#include <chrono>

int main(int argc, char** argv) {
  if (argc < 6) { std::fprintf(stderr, "usage: render scene w h spp out [threads] [x0 y0 x1 y1]\n"); return 1; }
  std::string k = argv[1]; int W = atoi(argv[2]), H = atoi(argv[3]), spp = atoi(argv[4]), th = argc > 6 ? atoi(argv[6]) : 2; int c[4] = {0, 0, W, H};
  for (int i = 0; i < 4 && argc > 10; i++) c[i] = atoi(argv[7 + i]);
  auto now = [] { return std::chrono::duration<double>(std::chrono::steady_clock::now().time_since_epoch()).count(); };
  double t0 = now(); Scene* s = new Scene; if (!buildScene(k, *s)) { std::fprintf(stderr, "unknown scene %s\n", k.c_str()); return 1; }
  s->w.build(); size_t tris = 0, itr = 0; for (auto m : s->w.meshes) tris += m->F.size(); for (auto& i : s->w.inst) itr += s->w.meshes[i.mesh]->F.size();
  double t1 = now(); auto img = renderImage(*s, W, H, spp, th, c[0], c[1], c[2], c[3], 7); double t2 = now();
  std::fprintf(stderr, "%s: %zu tris, %zu instances (%.1fM tris), build %.1fs, render %.1fs\n", k.c_str(), tris, s->w.inst.size(), itr / 1e6, t1 - t0, t2 - t1);
  int hd[2] = {c[2] - c[0], c[3] - c[1]}; FILE* f = std::fopen(argv[5], "wb"); std::fwrite(hd, 4, 2, f); std::fwrite(img.data(), sizeof(Pixel), img.size(), f); std::fclose(f); return 0;
}
