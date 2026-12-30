"""Develops a raw render into a photograph: exposure, halation, film curve, split toning, vignette, grain."""
import numpy as np
from PIL import Image

def load(path):
    with open(path, 'rb') as f:
        w, h = np.fromfile(f, np.int32, 2); d = np.fromfile(f, np.float32).reshape(h, w, 16)
    return (d[..., 0:3] + d[..., 3:6]) * 0.5, d[..., 6:9], d

def blur(img, sigma):
    """Gaussian blur through the FFT with mirrored borders."""
    if sigma <= 0: return img
    p = min(int(sigma * 3.5) + 2, min(img.shape[:2]) - 1); a = np.pad(img, ((p, p), (p, p), (0, 0)), 'reflect')
    fy, fx = np.fft.fftfreq(a.shape[0])[:, None], np.fft.rfftfreq(a.shape[1])[None]
    g = np.exp(-2 * (np.pi * sigma) ** 2 * (fx * fx + fy * fy))[..., None]
    return np.fft.irfft2(np.fft.rfft2(a, axes=(0, 1)) * g, s=a.shape[:2], axes=(0, 1))[p:-p, p:-p].astype(np.float32)

LUM = np.array([0.2126, 0.7152, 0.0722], np.float32)

def develop(raw, ev=0.0, wb=(1, 1, 1), contrast=1.0, toe=0.0, sat=1.0, mixing=0.10, bloom=0.05, soft=0.45, vignette=0.25,
            shadows=(0, 0, 0), highs=(0, 0, 0), grain=0.006, volblur=1.5, black=-9, ca=0.0004, seed=1, volgain=1.0, sharpen=0.0):
    col, vol, _ = load(raw); h, w, _ = col.shape; s = w / 900
    x = np.maximum(col + volgain * blur(vol, volblur * s), 0) * 2.0 ** ev * np.array(wb, np.float32)
    # cos^4-like falloff
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32); r2 = ((xx - w / 2) ** 2 + (yy - h / 2) ** 2) / (w * w / 4 + h * h / 4); x *= (1 - vignette * r2 ** 1.3)[..., None]
    if ca:  # lateral colour: scale red out and blue in by a fraction of a pixel
        for c, k in ((0, 1 - ca), (2, 1 + ca)):
            sx, sy = np.clip((xx - w / 2) * k + w / 2, 0, w - 1.001), np.clip((yy - h / 2) * k + h / 2, 0, h - 1.001); ix, iy = sx.astype(int), sy.astype(int); fx, fy = sx - ix, sy - iy; a = x[..., c]
            x[..., c] = (a[iy, ix] * (1 - fx) + a[iy, ix + 1] * fx) * (1 - fy) + (a[iy + 1, ix] * (1 - fx) + a[iy + 1, ix + 1] * fx) * fy
    hi = np.minimum(x, 12.0); halo = 0.55 * blur(hi, 0.008 * w) + 0.45 * blur(hi, 0.035 * w); x = x * (1 - bloom) + halo * bloom * np.array([1.06, 1.0, 0.94], np.float32)
    x = blur(x, soft * max(s, 0.5)); x = np.maximum(x, 0)
    if sharpen: x = np.maximum(x + sharpen * (x - blur(x, 1.2 * s)), 0)
    # film response: slight channel cross-talk, log exposure, smooth S-curve
    m = np.full((3, 3), mixing / 3, np.float32) + np.eye(3, dtype=np.float32) * (1 - mixing); y = x @ m.T
    t = np.log2(np.maximum(y, 1e-6) / 0.18); t = np.clip(t, black, None)
    mid = 0.46; k = 0.17 * contrast; up = 1 - mid  # slope in display units per stop at mid grey
    z = np.where(t > 0, mid + up * np.tanh(k * np.maximum(t, 0) / up) / 0.985, mid * np.exp(np.minimum(t, 0) * k / mid)); z = (z - 0.018 - toe) / (1 - 0.018 - toe)
    im = np.linalg.inv(np.full((3, 3), mixing * 0.55 / 3) + np.eye(3) * (1 - mixing * 0.55)).astype(np.float32); z = np.clip(z, 0, 1.2) @ im.T
    g = (z @ LUM)[..., None]; z = g + (z - g) * sat; g = np.clip(g, 0, 1)
    z = z + np.array(shadows, np.float32) * (1 - g) ** 2.5 + np.array(highs, np.float32) * g ** 1.5
    rng = np.random.default_rng(seed); n = blur(rng.standard_normal((h, w, 1)).astype(np.float32), 0.55 * max(s, 0.6)); n /= n.std(); nc = rng.standard_normal((h, w, 3)).astype(np.float32)
    z = z + (n * 0.9 + nc * 0.3) * grain * (0.35 + 2.6 * g * (1 - g)); return np.clip(z, 0, 1)

def save(z, path, quality=86):
    Image.fromarray((z * 255 + 0.5).astype(np.uint8), 'RGB').save(path, quality=quality, subsampling=0, optimize=True, progressive=True)
