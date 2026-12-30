// Renders the sample landscapes: node render.cjs [--width px] [--spp n] [--out dir] [--crop x,y,w,h] <key>... | all
// Terrain and plant data are simulated once and cached in the system temp folder.
'use strict';
const { chromium } = require('playwright');
const fs = require('fs'), path = require('path'), os = require('os'), crypto = require('crypto');
const scenes = require('./scenes.cjs');
const a = process.argv.slice(2), o = { out: path.join(__dirname, '../../../assets/samples') }, keys = [];
for (let i = 0; i < a.length; i++) a[i].startsWith('--') ? (o[a[i].slice(2)] = a[++i]) : keys.push(a[i]);
const list = keys.includes('all') || !keys.length ? Object.keys(scenes) : keys;
const read = f => fs.readFileSync(path.join(__dirname, f), 'utf8');
const cache = path.join(os.tmpdir(), 'sample-landscapes'); fs.mkdirSync(cache, { recursive: true });
function cached(name, src, make) {
  const f = path.join(cache, name + '-' + crypto.createHash('sha1').update(src).digest('hex').slice(0, 12) + '.bin');
  if (!fs.existsSync(f)) { const d = make(); fs.writeFileSync(f + '.tmp', Buffer.from(d.buffer, d.byteOffset, d.byteLength)); fs.renameSync(f + '.tmp', f); }
  return fs.readFileSync(f);
}
// Drops APPn segments after JFIF (Chromium embeds an sRGB profile) and comments; the image data is untouched.
function bare(b) {
  if (b[0] !== 0xff || b[1] !== 0xd8) return b; const keep = [b.subarray(0, 2)]; let i = 2;
  while (b[i + 1] !== 0xda) { const n = 2 + b.readUInt16BE(i + 2), m = b[i + 1]; if (!((m > 0xe0 && m <= 0xef) || m === 0xfe)) keep.push(b.subarray(i, i + n)); i += n; }
  return Buffer.concat([...keep, b.subarray(i)]);
}
const fnSource = x => typeof x === 'function' ? x.toString() : x && typeof x === 'object' ? Object.entries(x).map(([k, v]) => k + fnSource(v)).join() : String(x);

// Runs inside the page.
async function draw(j) {
  const cv = document.createElement('canvas'); cv.width = j.w; cv.height = j.h;
  const gl = cv.getContext('webgl2', { antialias: false, alpha: false, preserveDrawingBuffer: true });
  for (const e of ['EXT_color_buffer_float', 'OES_texture_float_linear', 'EXT_float_blend']) if (!gl.getExtension(e)) throw new Error('missing ' + e);
  const get = async u => (await fetch(u)).arrayBuffer();
  const program = fs => {
    const p = gl.createProgram();
    for (const [t, s] of [[gl.VERTEX_SHADER, '#version 300 es\nvoid main(){vec2 p=vec2(gl_VertexID&1,gl_VertexID>>1)*4.0-1.0;gl_Position=vec4(p,0,1);}'], [gl.FRAGMENT_SHADER, '#version 300 es\nprecision highp float;precision highp int;precision highp sampler2D;precision highp sampler3D;precision highp sampler2DArray;\n' + fs]]) {
      const x = gl.createShader(t); gl.shaderSource(x, s); gl.compileShader(x); if (!gl.getShaderParameter(x, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(x)); gl.attachShader(p, x);
    }
    gl.linkProgram(p); if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p)); gl.useProgram(p); return p;
  };
  const U = (p, n) => gl.getUniformLocation(p, n), sync = () => gl.readPixels(0, 0, 1, 1, gl.RGBA, fbType, new Float32Array(4)); let fbType = gl.FLOAT;
  const par = (t, min, mag, wrap) => { gl.texParameteri(t, gl.TEXTURE_MIN_FILTER, min); gl.texParameteri(t, gl.TEXTURE_MAG_FILTER, mag); for (const w of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T, gl.TEXTURE_WRAP_R]) if (w !== gl.TEXTURE_WRAP_R || t !== gl.TEXTURE_2D) gl.texParameteri(t, w, wrap); };
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  // cloud noise volume
  const fb = gl.createFramebuffer(), vol = gl.createTexture(); gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_3D, vol); gl.texStorage3D(gl.TEXTURE_3D, 1, gl.RGBA8, 128, 128, 128); par(gl.TEXTURE_3D, gl.LINEAR, gl.LINEAR, gl.REPEAT);
  if (j.volume) {
    const p = program(j.noise); gl.bindFramebuffer(gl.FRAMEBUFFER, fb); gl.viewport(0, 0, 128, 128);
    for (let z = 0; z < 128; z++) { gl.framebufferTextureLayer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, vol, 0, z); gl.uniform1f(U(p, 'uZ'), (z + 0.5) / 128); gl.drawArrays(gl.TRIANGLES, 0, 3); }
  }
  gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  if (j.terrain) { gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA32F, j.terrain.n, j.terrain.n); gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, j.terrain.n, j.terrain.n, gl.RGBA, gl.FLOAT, new Float32Array(await get('/terrain'))); }
  par(gl.TEXTURE_2D, gl.LINEAR, gl.LINEAR, gl.CLAMP_TO_EDGE);
  gl.activeTexture(gl.TEXTURE2); gl.bindTexture(gl.TEXTURE_2D_ARRAY, gl.createTexture());
  if (j.plants) { const q = j.plants; gl.texStorage3D(gl.TEXTURE_2D_ARRAY, q.levels, gl.RGBA8, q.w, q.h, q.layers); const d = new Uint8Array(await get('/plants')); let at = 0; for (let l = 0; l < q.levels; l++) { const w = q.w >> l, h = q.h >> l, s = w * h * 4 * q.layers; gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, l, 0, 0, 0, w, h, q.layers, gl.RGBA, gl.UNSIGNED_BYTE, d.subarray(at, at + s)); at += s; } }
  par(gl.TEXTURE_2D_ARRAY, j.plants ? gl.LINEAR_MIPMAP_LINEAR : gl.LINEAR, gl.LINEAR, gl.CLAMP_TO_EDGE);
  // linear light accumulation, tile by tile
  const hdr = gl.createTexture(), lv = Math.floor(Math.log2(Math.max(j.w, j.h))) + 1; gl.activeTexture(gl.TEXTURE3); gl.bindTexture(gl.TEXTURE_2D, hdr); gl.texStorage2D(gl.TEXTURE_2D, lv, gl.RGBA32F, j.w, j.h); par(gl.TEXTURE_2D, gl.LINEAR_MIPMAP_LINEAR, gl.LINEAR, gl.CLAMP_TO_EDGE);
  gl.bindFramebuffer(gl.FRAMEBUFFER, fb); gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, hdr, 0);
  // #define switches of the scene go first
  const p = program((j.scene.match(/^#define .*$/gm) || []).join('\n') + '\n' + j.common + j.scene.replace(/^#define .*$/gm, '')); gl.viewport(0, 0, j.w, j.h); gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT);
  gl.uniform2f(U(p, 'uRes'), j.w, j.h); gl.uniform1i(U(p, 'uSpp'), j.spp); gl.uniform1i(U(p, 'uTerr'), 0); gl.uniform1i(U(p, 'uVol'), 1); gl.uniform1i(U(p, 'uPlants'), 2);
  if (j.terrain) { gl.uniform1f(U(p, 'uTerrSize'), j.terrain.size); gl.uniform1f(U(p, 'uTerrN'), j.terrain.n); }
  gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE); gl.enable(gl.SCISSOR_TEST); const T = 160, c = j.crop || [0, 0, j.w, j.h];
  for (let y = c[1]; y < c[1] + c[3]; y += T) for (let x = c[0]; x < c[0] + c[2]; x += T) { gl.scissor(x, y, Math.min(T, c[0] + c[2] - x), Math.min(T, c[1] + c[3] - y)); for (let s = 0; s < j.spp; s++) { gl.uniform1i(U(p, 'uFrame'), s); gl.drawArrays(gl.TRIANGLES, 0, 3); sync(); } if (gl.isContextLost()) throw new Error('context lost at ' + x + ',' + y); }
  const err = gl.getError(); if (err) throw new Error('GL error ' + err);
  gl.disable(gl.BLEND); gl.disable(gl.SCISSOR_TEST); gl.activeTexture(gl.TEXTURE3); gl.generateMipmap(gl.TEXTURE_2D);
  // develop to 8 bit
  gl.bindFramebuffer(gl.FRAMEBUFFER, null); const d = program(j.post), L = j.look; gl.viewport(0, 0, j.w, j.h); gl.uniform1i(U(d, 'uHdr'), 3); gl.uniform2f(U(d, 'uRes'), j.w, j.h);
  gl.uniform4f(U(d, 'uTone'), L.exposure ?? 1, L.contrast ?? 1.25, L.saturation ?? 1, L.lift ?? 0.004); gl.uniform4f(U(d, 'uLook'), L.bloom ?? 0.05, L.vignette ?? 0.12, L.grain ?? 0.02, L.sharpen ?? 0.35);
  gl.uniform3fv(U(d, 'uWb'), L.wb ?? [1, 1, 1]); gl.uniform3fv(U(d, 'uShadow'), L.shadow ?? [1, 1, 1]); gl.uniform3fv(U(d, 'uHigh'), L.high ?? [1, 1, 1]); gl.drawArrays(gl.TRIANGLES, 0, 3);
  let out = cv; if (j.crop) { out = document.createElement('canvas'); out.width = c[2]; out.height = c[3]; out.getContext('2d').drawImage(cv, -c[0], -(j.h - c[1] - c[3])); }
  const b = await new Promise(r => out.toBlob(r, j.type, 0.86)), v = new Uint8Array(await b.arrayBuffer()); let s = ''; for (let i = 0; i < v.length; i += 32768) s += String.fromCharCode(...v.subarray(i, i + 32768)); return btoa(s);
}

(async () => {
  const browser = await chromium.launch({ args: ['--use-gl=angle', '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--disable-gpu-watchdog', '--ignore-gpu-blocklist'] });
  fs.mkdirSync(o.out, { recursive: true }); let bad = 0;
  for (const key of list) {
    const s = scenes[key], t0 = Date.now(), w = +(o.width || s.w), h = Math.round(s.h * w / s.w), blob = {};
    try {
      const j = { key, w, h, spp: +(o.spp || s.spp || 8), look: s.look || {}, volume: !!s.volume, common: read('common.glsl'), noise: read('noise3d.frag'), post: read('post.frag'), scene: read(key + '.frag'), type: o.png ? 'image/png' : 'image/jpeg' };
      if (o.crop) { const [x, y, cw, ch] = o.crop.split(',').map(Number); j.crop = [x, h - y - ch, cw, ch]; }
      if (s.terrain) { const n = s.terrain.n[s.terrain.n.length - 1]; j.terrain = { n, size: s.terrain.size }; blob.terrain = cached(s.terrain.name || key, read('terrain.cjs') + fnSource(s.terrain), () => require('./terrain.cjs').build(s.terrain).data); }
      if (s.plants) { const pl = require('./plants.cjs'); blob.plants = cached('plants', read('plants.cjs'), pl.build); j.plants = pl.info; }
      const t1 = Date.now(), page = await browser.newPage(); page.setDefaultTimeout(0); page.on('console', m => /GL Driver/.test(m.text()) || console.log('  ' + m.text()));
      await page.route('**/*', r => { const n = new URL(r.request().url()).pathname.slice(1); return r.fulfill(blob[n] ? { body: blob[n], contentType: 'application/octet-stream' } : { body: '<!doctype html>', contentType: 'text/html' }); });
      await page.goto('http://render.local/'); const out = bare(Buffer.from(await page.evaluate(draw, j), 'base64')); await page.close();
      fs.writeFileSync(path.join(o.out, key + (o.png ? '.png' : '.jpg')), out);
      console.log(`${key} ${w}x${h} x${j.spp}: data ${((t1 - t0) / 1000).toFixed(1)} s, render ${((Date.now() - t1) / 1000).toFixed(1)} s, ${(out.length / 1024).toFixed(0)} KB`);
    } catch (e) { bad++; console.error(key + ': ' + String(e.message).slice(0, 3000)); }
  }
  await browser.close(); process.exit(bad ? 1 : 0);
})();
