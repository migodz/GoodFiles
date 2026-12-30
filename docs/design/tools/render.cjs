// 将 prototypes 渲染为参考截图。用法见 ../README.md
// node render.cjs --out <目录> [--theme light,dark] [--set .|en|1280x720] [--scale 1] [--type png|jpeg] [id ...]
const { chromium } = require('playwright');
const fs = require('fs'), path = require('path');
const a = process.argv.slice(2), o = { out: 'out', theme: 'light,dark', set: '.', scale: '1', jobs: '6' }, ids = [];
for (let i = 0; i < a.length; i++) a[i].startsWith('--') ? (o[a[i].slice(2)] = a[++i]) : ids.push(a[i]);
const root = path.join(__dirname, '../prototypes', o.set);
const list = ids.length ? ids : fs.readdirSync(root).filter(f => f.endsWith('.html')).map(f => f.slice(0, -5));
(async () => {
  const b = await chromium.launch(); fs.mkdirSync(o.out, { recursive: true });
  const q = list.flatMap(id => o.theme.split(',').map(t => [id, t])); let bad = 0;
  const work = async () => {
    for (let j; (j = q.shift());) {
      const [id, t] = j, f = path.join(root, id + '.html'), h = fs.readFileSync(f, 'utf8');
      const [, w, ht] = h.match(/data-width="(\d+)" data-height="(\d+)"/);
      const c = await b.newContext({ viewport: { width: +w, height: +ht }, deviceScaleFactor: +o.scale });
      const p = await c.newPage(); p.on('requestfailed', r => { bad++; console.error('加载失败', id, r.url()); });
      await p.goto('file://' + f + '?theme=' + t, { waitUntil: 'networkidle' }); await p.evaluate(() => document.fonts.ready);
      await p.screenshot({ path: path.join(o.out, `${id}-${t}.png`) }); await c.close();
    }
  };
  await Promise.all(Array.from({ length: +o.jobs }, work)); await b.close();
  console.log('完成', list.length * o.theme.split(',').length, '张，加载失败', bad); process.exit(bad ? 1 : 0);
})();
