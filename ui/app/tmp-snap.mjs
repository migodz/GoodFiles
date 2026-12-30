import { chromium } from "@playwright/test";
import { preview } from "vite";
const server = await preview({ root: import.meta.dirname, build: { outDir: "dist-mock" }, preview: { port: 5999 } });
const b = await chromium.launch({ executablePath: "/opt/pw-browsers/chromium" });
const shots = JSON.parse(process.argv[2]);
await Promise.all(shots.map(async ({ name, q, w = 1440, h = 900, s = 1, forced, act }) => {
  const c = await b.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: s, forcedColors: forced ? "active" : "none" });
  const p = await c.newPage();
  await p.goto(`http://localhost:5999/?${new URLSearchParams({ lang: "zh-CN", theme: "light", now: "2026-12-30T11:00", ...q })}`);
  await p.waitForTimeout(2200);
  if (act) { await p.evaluate(act); await p.waitForTimeout(400); }
  await p.screenshot({ path: `/tmp/gf/shots/${name}.png` });
}));
await b.close(); await server.close(); process.exit(0);
