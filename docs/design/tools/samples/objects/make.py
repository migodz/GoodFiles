#!/usr/bin/env python3
"""Re-creates the sample pictures. Everything is procedural: no image, model or texture is read.

  python3 make.py bridge tree      final size into ../../../assets/samples
  python3 make.py --all
  python3 make.py tree --width 400 --spp 48 --out /some/dir   quick preview

Needs a C++17 compiler, numpy and Pillow. THREADS (default 2) sets the number of render threads.
Seeds are fixed, so a rebuild repeats the picture. The shipped files were made with g++; another compiler
may evaluate function arguments in a different order and then place leaves and trees differently.
"""
import argparse, os, pathlib, subprocess, sys, tempfile, time
sys.dont_write_bytecode = True
import film

HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE.parents[2] / 'assets' / 'samples'
# key: width, height, samples per pixel, denoise strength, film settings
SHOTS = {
    'bridge':   (1050, 1400, 160, 0.45, dict(ev=0.66, contrast=1.24, sat=1.02, wb=(1.03, 1.0, 0.97), toe=0.015, sharpen=0.3)),
    'road':     (648, 900, 128, 0.45, dict(ev=0.95, contrast=1.18, sat=1.03, toe=0.01, sharpen=0.2)),
    'beam':     (900, 600, 160, 0.45, dict(ev=0.72, volblur=2.0, contrast=1.26, toe=0.02)),
    'boats':    (720, 900, 144, 0.45, dict(ev=0.3, contrast=1.12, sharpen=0.2)),
    'tree':     (900, 692, 128, 0.0, dict(ev=-0.12, contrast=1.14, sat=0.90, toe=0.02)),
    'windmill': (900, 643, 128, 0.45, dict(ev=0.45, contrast=1.16, sharpen=0.2)),
    'poppy':    (900, 643, 160, 0.45, dict(ev=0.35, contrast=1.12, mixing=0.07)),
    'daisy':    (900, 900, 128, 0.45, dict(ev=-0.05, contrast=1.08)),
    'bird':     (900, 692, 160, 0.45, dict(ev=0.45, contrast=1.1, sat=0.95, sharpen=0.2)),
}

def build(tmp):
    """Compile changed sources only; objects live in the scratch folder."""
    cxx = os.environ.get('CXX', 'g++'); flags = ['-std=c++17', '-O3', '-march=native', '-fno-math-errno', '-fno-trapping-math', '-Wno-psabi', '-pthread']
    hdr = max(p.stat().st_mtime for p in HERE.glob('*.h')); procs = []; objs = []
    for src in sorted(HERE.glob('*.cpp')):
        o = tmp / (src.stem + '.o'); stamp = max(hdr, src.stat().st_mtime)
        if src.stem != 'denoise': objs.append(str(o))
        if not o.exists() or o.stat().st_mtime < stamp:
            procs.append(subprocess.Popen([cxx, *flags, '-c', str(src), '-o', str(o)]))
            if len(procs) >= 2 and procs.pop(0).wait(): raise SystemExit('compile error')
    if any(p.wait() for p in procs): raise SystemExit('compile error')
    subprocess.check_call([cxx, '-pthread', *objs, '-o', str(tmp / 'render')]); subprocess.check_call([cxx, '-pthread', str(tmp / 'denoise.o'), '-o', str(tmp / 'denoise')])

def main():
    a = argparse.ArgumentParser(); a.add_argument('keys', nargs='*'); a.add_argument('--all', action='store_true'); a.add_argument('--width', type=int); a.add_argument('--spp', type=int)
    a.add_argument('--out', type=pathlib.Path, default=OUT); a.add_argument('--work', type=pathlib.Path, default=pathlib.Path(tempfile.gettempdir()) / 'samples-objects'); a.add_argument('--film-only', action='store_true'); a.add_argument('--crop', type=int, nargs=4)
    a = a.parse_args(); a.work.mkdir(parents=True, exist_ok=True); a.out.mkdir(parents=True, exist_ok=True)
    if not a.film_only: build(a.work)
    for k in SHOTS if a.all else a.keys:
        w, h, spp, dn, look = SHOTS[k]; look = dict(look)
        if a.width: h = round(h * a.width / w); w = a.width
        raw, t = a.work / f'{k}.raw', time.time(); tag = ''
        if a.crop: raw = a.work / f'{k}-crop.raw'; tag = '-crop'
        if not a.film_only:
            subprocess.check_call([str(a.work / 'render'), k, str(w), str(h), str(a.spp or spp), str(raw), os.environ.get('THREADS', '2'), *map(str, a.crop or [])])
            if dn: subprocess.check_call([str(a.work / 'denoise'), str(raw), str(raw), str(dn)])
        film.save(film.develop(str(raw), **look), a.out / f'{k}{tag}.jpg'); print(f'{k}: {time.time() - t:.0f} s')

if __name__ == '__main__': main()
