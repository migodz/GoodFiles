// Temporary: frames while a long list is scrolled as soon as it can be seen after the start.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { launch } from "../host/launch.ts";
import { prepareRaise } from "../host/windows.ts";
import { checkDrawing, scroll } from "./measures.ts";
import { percentile } from "./stats.ts";

const [base, candidate] = process.argv.slice(2) as [string, string];
const work = mkdtempSync(join(tmpdir(), "goodfiles-perf-"));
const files = join(work, "files");
execFileSync(
  "cargo",
  ["run", "-q", "--release", "-p", "gf-devtools", "--", "dataset", files, "--files-1k", "--files-100k"],
  { stdio: "inherit" },
);
const intervals: Record<string, number[]> = { base: [], candidate: [] };
const loads: Record<string, number[]> = { base: [], candidate: [] };
const longest: Record<string, number[]> = { base: [], candidate: [] };
for (let i = -1; i < 12; i++) {
  const builds = [["base", base], ["candidate", candidate]] as const;
  for (const [name, exe] of i % 2 ? builds : builds.toReversed()) {
    const data = join(work, name);
    mkdirSync(data, { recursive: true });
    const helper = await prepareRaise();
    const app = await launch({
      exe, data, folder: join(files, "files-100k"), onSpawn: helper.raise,
    });
    const { page } = app;
    await page.locator('[role=grid][aria-rowcount="100000"] #folder-row-20').waitFor();
    const { intervals: found } = await scroll(page);
    const parts = await page.evaluate(() =>
      performance.getEntriesByType("resource")
        .filter(({ name }) => /\/body-[^/]*\.js/.test(name))
        .map(({ responseEnd }) => responseEnd));
    await helper.finished;
    helper.stop();
    await checkDrawing(page);
    await app.close();
    if (i < 0) continue;
    intervals[name]?.push(...found);
    longest[name]?.push(Math.max(...found));
    loads[name]?.push(...parts);
  }
}
for (const [name, all] of Object.entries(intervals)) {
  const p = (at: number) => percentile(all, at).toFixed(1);
  const over = all.filter((ms) => ms > 25).length;
  process.stdout.write(
    `RESULT ${name}: ${all.length} frames, p50 ${p(0.5)}, p95 ${p(0.95)}, p99 ${p(0.99)}, max ${p(1)}, ` +
      `over 25 ms ${over} (${((100 * over) / all.length).toFixed(2)} %), longest of each start ` +
      `${longest[name]?.map((ms) => ms.toFixed(0)).join(" ")}, body read at ${loads[name]?.map((ms) => ms.toFixed(0)).join(" ")}\n`,
  );
}
mkdirSync("test-results", { recursive: true });
writeFileSync("test-results/after-start.json", JSON.stringify(intervals));
process.exit(0);
