// 输出原型中各元素的位置、尺寸和文字样式，供实现时核对。
// node measure.cjs [--set .|en|1280x720] <id ...>
const { chromium } = require('playwright');
const fs = require('fs'), path = require('path');
const args = process.argv.slice(2);
const at = args.indexOf('--set');
const set = at < 0 ? '.' : args.splice(at, 2)[1];
if (!args.length) { console.error('请指定页面，例如 browse-list'); process.exit(1); }
(async () => {
  const browser = await chromium.launch();
  for (const id of args) {
    const file = path.join(__dirname, '../prototypes', set, `${id}.html`);
    const [, width, height] = fs.readFileSync(file, 'utf8').match(/data-width="(\d+)" data-height="(\d+)"/);
    const page = await browser.newPage({ viewport: { width: +width, height: +height } });
    await page.goto(`file://${file}`);
    await page.evaluate(() => document.fonts.ready);
    const rows = await page.evaluate(() => [...document.body.querySelectorAll('[class]')]
      .filter(e => typeof e.className === 'string' && e.className)
      .map(e => {
        const r = e.getBoundingClientRect(), s = getComputedStyle(e), n = v => Math.round(v * 10) / 10;
        return [e.className, `${n(r.x)}, ${n(r.y)}`, `${n(r.width)} × ${n(r.height)}`,
          `${s.fontSize} / ${s.lineHeight} / ${s.fontWeight}`,
          (e.innerText || e.getAttribute('aria-label') || '').replace(/\s+/g, ' ').slice(0, 30)].join(' | ');
      }));
    console.log(`\n${id}\n类名 | 位置 | 尺寸 | 字号 / 行高 / 字重 | 文字`);
    for (const row of new Set(rows)) console.log(row);
    await page.close();
  }
  await browser.close();
})();
