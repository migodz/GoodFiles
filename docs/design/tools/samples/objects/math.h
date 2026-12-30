// Vector maths, random numbers, low-discrepancy samples and procedural noise.
#pragma once
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <algorithm>
#include <functional>
#include <string>
#include <vector>

const float PI = 3.14159265f;
struct V3 {
  float x, y, z;
  V3() : x(0), y(0), z(0) {}
  V3(float a) : x(a), y(a), z(a) {}
  V3(float a, float b, float c) : x(a), y(b), z(c) {}
  float& operator[](int i) { return (&x)[i]; }
  float operator[](int i) const { return (&x)[i]; }
};
inline V3 operator+(V3 a, V3 b) { return {a.x + b.x, a.y + b.y, a.z + b.z}; }
inline V3 operator-(V3 a, V3 b) { return {a.x - b.x, a.y - b.y, a.z - b.z}; }
inline V3 operator*(V3 a, V3 b) { return {a.x * b.x, a.y * b.y, a.z * b.z}; }
inline V3 operator/(V3 a, V3 b) { return {a.x / b.x, a.y / b.y, a.z / b.z}; }
inline V3 operator*(V3 a, float b) { return {a.x * b, a.y * b, a.z * b}; }
inline V3 operator*(float b, V3 a) { return a * b; }
inline V3 operator/(V3 a, float b) { return a * (1.f / b); }
inline V3 operator-(V3 a) { return {-a.x, -a.y, -a.z}; }
inline V3& operator+=(V3& a, V3 b) { a = a + b; return a; }
inline V3& operator*=(V3& a, V3 b) { a = a * b; return a; }
inline V3& operator*=(V3& a, float b) { a = a * b; return a; }
inline float dot(V3 a, V3 b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
inline V3 cross(V3 a, V3 b) { return {a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x}; }
inline float len(V3 a) { return std::sqrt(dot(a, a)); }
inline V3 norm(V3 a) { float l = len(a); return l > 1e-20f ? a / l : V3(0, 1, 0); }
inline float clampf(float x, float a, float b) { return x < a ? a : x > b ? b : x; }
inline float sat(float x) { return clampf(x, 0, 1); }
inline float mix(float a, float b, float t) { return a + (b - a) * t; }
inline V3 mix(V3 a, V3 b, float t) { return a + (b - a) * t; }
inline float smooth(float a, float b, float x) { float t = sat((x - a) / (b - a)); return t * t * (3 - 2 * t); }
inline float sq(float x) { return x * x; }
inline float maxc(V3 a) { return std::max(a.x, std::max(a.y, a.z)); }
inline float lum(V3 a) { return 0.2126f * a.x + 0.7152f * a.y + 0.0722f * a.z; }
inline V3 vmin(V3 a, V3 b) { return {std::min(a.x, b.x), std::min(a.y, b.y), std::min(a.z, b.z)}; }
inline V3 vmax(V3 a, V3 b) { return {std::max(a.x, b.x), std::max(a.y, b.y), std::max(a.z, b.z)}; }
inline V3 vpow(V3 a, float p) { return {std::pow(a.x, p), std::pow(a.y, p), std::pow(a.z, p)}; }
// sRGB hex colour to linear, for picking plausible reflectances
inline V3 hex(uint32_t c) {
  auto f = [](float v) { return v <= 0.04045f ? v / 12.92f : std::pow((v + 0.055f) / 1.055f, 2.4f); };
  return {f(((c >> 16) & 255) / 255.f), f(((c >> 8) & 255) / 255.f), f((c & 255) / 255.f)};
}
inline V3 rotAxis(V3 v, V3 k, float a) {  // Rodrigues rotation
  float c = std::cos(a), s = std::sin(a);
  return v * c + cross(k, v) * s + k * (dot(k, v) * (1 - c));
}
struct Frame {
  V3 x, y, z, o;  // axes and origin
  V3 pt(V3 p) const { return o + x * p.x + y * p.y + z * p.z; }
  V3 vec(V3 p) const { return x * p.x + y * p.y + z * p.z; }
};
inline Frame frameZ(V3 n) {  // any frame with the given z axis
  V3 a = std::fabs(n.y) < 0.9f ? V3(0, 1, 0) : V3(1, 0, 0);
  Frame f; f.z = n; f.x = norm(cross(a, n)); f.y = cross(n, f.x); return f;
}

// ---------- random numbers ----------
inline uint32_t mix32(uint32_t x) {
  x ^= x >> 16; x *= 0x85ebca6bu; x ^= x >> 13; x *= 0xc2b2ae35u; x ^= x >> 16; return x;
}
inline uint32_t hcomb(uint32_t a, uint32_t b) { return mix32(a * 0x9e3779b9u + b + 0x7f4a7c15u); }
inline float u2f(uint32_t x) { return (x >> 8) * (1.f / 16777216.f); }
struct Rng {
  uint64_t s;
  Rng(uint64_t seed = 1) : s(seed * 0x9e3779b97f4a7c15ull + 0x1234567ull) { next(); next(); }
  uint32_t next() {
    s += 0x9e3779b97f4a7c15ull; uint64_t z = s;
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull; z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
    return uint32_t((z ^ (z >> 31)) >> 32);
  }
  float f() { return u2f(next()); }
  float r(float a, float b) { return a + (b - a) * f(); }
  float g() { return std::sqrt(-2 * std::log(1 - f())) * std::cos(2 * PI * f()); }
  int i(int n) { return int(next() % uint32_t(n)); }
};
// scrambled (0,2) sequence, padded per dimension pair
inline uint32_t rev32(uint32_t x) {
  x = (x << 16) | (x >> 16); x = ((x & 0x00ff00ffu) << 8) | ((x & 0xff00ff00u) >> 8);
  x = ((x & 0x0f0f0f0fu) << 4) | ((x & 0xf0f0f0f0u) >> 4); x = ((x & 0x33333333u) << 2) | ((x & 0xccccccccu) >> 2);
  return ((x & 0x55555555u) << 1) | ((x & 0xaaaaaaaau) >> 1);
}
inline uint32_t nestedScramble(uint32_t x, uint32_t seed) {
  x = rev32(x); x += seed; x ^= x * 0x6c50b47cu; x ^= x * 0xb82f1e52u; x ^= x * 0xc7afe638u; x ^= x * 0x8d22f6e6u; return rev32(x);
}
struct Sampler {
  uint32_t idx, seed; int dim; Rng rng;
  Sampler(uint32_t i, uint32_t sd) : idx(i), seed(sd), dim(0), rng((uint64_t(sd) << 32) | i) {}
  void get2(float& a, float& b) {
    if (dim > 16) { a = rng.f(); b = rng.f(); return; }
    uint32_t h = hcomb(seed, dim++), i = nestedScramble(idx, h);
    uint32_t x = rev32(i), y = 0;
    for (uint32_t v = 0x80000000u, k = i; k; k >>= 1, v ^= v >> 1) if (k & 1) y ^= v;
    a = u2f(nestedScramble(x, hcomb(h, 1))); b = u2f(nestedScramble(y, hcomb(h, 2)));
  }
  float get1() { return rng.f(); }
};

// ---------- noise ----------
inline uint32_t hash3(int x, int y, int z) { return mix32(uint32_t(x) * 73856093u ^ mix32(uint32_t(y) * 19349663u ^ mix32(uint32_t(z) * 83492791u))); }
inline float hashf(int x, int y = 0, int z = 0) { return u2f(hash3(x, y, z)); }
inline float seedf(float s, int k) { uint32_t u; std::memcpy(&u, &s, 4); return u2f(hcomb(u, k)); }  // k-th random value of a seed
inline float gradDot(uint32_t h, float x, float y, float z) {
  // gradient from hashed direction on a cube, cheap and isotropic enough
  float gx = ((h & 1023) / 511.5f) - 1, gy = (((h >> 10) & 1023) / 511.5f) - 1, gz = (((h >> 20) & 1023) / 511.5f) - 1;
  return gx * x + gy * y + gz * z;
}
inline float noise(V3 p) {  // gradient noise, about -1..1
  float fx = std::floor(p.x), fy = std::floor(p.y), fz = std::floor(p.z);
  int ix = int(fx), iy = int(fy), iz = int(fz);
  float x = p.x - fx, y = p.y - fy, z = p.z - fz;
  auto q = [](float t) { return t * t * t * (t * (t * 6 - 15) + 10); };
  float u = q(x), v = q(y), w = q(z), r[2];
  for (int k = 0; k < 2; k++) {
    float a = gradDot(hash3(ix, iy, iz + k), x, y, z - k), b = gradDot(hash3(ix + 1, iy, iz + k), x - 1, y, z - k);
    float c = gradDot(hash3(ix, iy + 1, iz + k), x, y - 1, z - k), d = gradDot(hash3(ix + 1, iy + 1, iz + k), x - 1, y - 1, z - k);
    r[k] = mix(mix(a, b, u), mix(c, d, u), v);
  }
  return mix(r[0], r[1], w) * 1.25f;
}
inline float fbm(V3 p, int oct = 5, float gain = 0.5f, float lac = 2.03f) {
  float a = 0.5f, s = 0;
  for (int i = 0; i < oct; i++) { s += a * noise(p); p = V3(p.z * lac + 13.7f, p.x * lac + 5.1f, p.y * lac + 9.3f); a *= gain; }
  return s;
}
inline float fbm2(float x, float y, int oct = 5, float gain = 0.5f, float seed = 0) {  // planar, keeps axes
  float a = 0.5f, s = 0;
  for (int i = 0; i < oct; i++) { s += a * noise(V3(x, y, seed + i * 7.31f)); float t = x * 1.62f - y * 1.21f; y = x * 1.21f + y * 1.62f; x = t; a *= gain; }
  return s;
}
inline float ridged(float x, float y, int oct, float seed) {
  float a = 0.5f, s = 0, w = 1;
  for (int i = 0; i < oct; i++) {
    float n = 1 - std::fabs(noise(V3(x, y, seed + i * 3.7f))) * 1.6f; n = n * n; s += a * n * w; w = sat(n * 1.4f);
    float t = x * 1.65f - y * 1.13f; y = x * 1.13f + y * 1.65f; x = t; a *= 0.5f;
  }
  return s;
}
struct Cell { float d1, d2; uint32_t id; };
inline Cell worley(V3 p) {
  int ix = int(std::floor(p.x)), iy = int(std::floor(p.y)), iz = int(std::floor(p.z)); Cell c{9, 9, 0};
  for (int k = -1; k <= 1; k++) for (int j = -1; j <= 1; j++) for (int i = -1; i <= 1; i++) {
    uint32_t h = hash3(ix + i, iy + j, iz + k);
    V3 q(ix + i + u2f(h), iy + j + u2f(mix32(h + 1)), iz + k + u2f(mix32(h + 2))); float d = len(q - p);
    if (d < c.d1) { c.d2 = c.d1; c.d1 = d; c.id = h; } else if (d < c.d2) c.d2 = d;
  }
  return c;
}
