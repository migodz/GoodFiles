// Trial only: where the time of a start goes.
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { appPath, launch } from "../host/launch.ts";
import { privateMemory } from "../host/windows.ts";

const variants: Record<string, string> = {
  plain: "",
  "in-process gpu": "--in-process-gpu",
  "no spare renderer": "--disable-features=SpareRendererForSitePerProcess",
};
const work = mkdtempSync(join(tmpdir(), "goodfiles-steps-"));
const files = join(work, "files");
mkdirSync(files);
for (let i = 0; i < 100; i++) writeFileSync(join(files, `file ${i}.txt`), "x");
const times: Record<string, Record<string, number[]>> = {};
const memory: Record<string, Record<string, number[]>> = {};
for (let round = 0; round < 9; round++) {
  for (const [name, extra] of Object.entries(variants)) {
    const data = join(work, name.replaceAll(" ", "-"));
    mkdirSync(data, { recursive: true });
    const log = join(data, "perf.json");
    process.env.GOODFILES_TRIAL_ARGUMENTS = extra;
    const app = await launch({ exe: appPath(), data, folder: files, env: { GOODFILES_PERF_LOG: log } });
    await app.page.locator("#folder-row-5").waitFor();
    await app.page.waitForTimeout(1500);
    const used = privateMemory(app.pid);
    await app.close();
    if (round === 0) continue;
    const marks: { name: string; atMs: number; durationMs?: number }[] = JSON.parse(readFileSync(log, "utf8"));
    const seen = new Set<string>();
    const t = (times[name] ??= {});
    for (const mark of marks) {
      if (seen.has(mark.name)) continue;
      seen.add(mark.name);
      (t[mark.name] ??= []).push(mark.atMs + (mark.name === "folder:first-screen" ? (mark.durationMs ?? 0) : 0));
    }
    const m = (memory[name] ??= {});
    (m.total ??= []).push(used.total);
    for (const [kind, size] of Object.entries(used.kinds)) (m[kind] ??= []).push(size);
  }
}
const median = (values: number[]) => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)] ?? 0;
for (const [title, all] of [["TIMES", times], ["MEMORY", memory]] as const) {
  for (const [name, values] of Object.entries(all)) {
    const list = Object.entries(values).map(([k, v]) => [k, median(v)] as const).sort((a, b) => a[1] - b[1]);
    for (const [k, v] of list) process.stdout.write(`${title} | ${name} | ${k} | ${v.toFixed(1)}\n`);
  }
}
