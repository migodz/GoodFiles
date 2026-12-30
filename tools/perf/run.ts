// Measures the built application on Windows. See docs/architecture/performance.md.
//
//   pnpm perf                         measures target/release/goodfiles.exe
//   pnpm perf --base <exe>            also measures another build, in turns, and compares
//   pnpm perf --budgets               fails when a budget of the reference computer is missed
//
// Creates its files in a new folder under --work (default: the temporary folder) and removes
// that folder at the end.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import type { Page } from "@playwright/test";
import { appPath, launch } from "../host/launch.ts";
import { takePerfLock } from "./lock.ts";
import { budgets, compare, percentile, type Samples } from "./stats.ts";

const { values: options } = parseArgs({
  options: {
    app: { type: "string", default: appPath() },
    base: { type: "string" },
    budgets: { type: "boolean", default: false },
    out: { type: "string", default: "test-results/perf.json" },
    rounds: { type: "string", default: "5" },
    work: { type: "string", default: tmpdir() },
  },
});

interface Mark {
  name: string;
  atMs: number;
  durationMs?: number;
}

const add = (samples: Samples, name: string, ...values: (number | undefined)[]) => {
  samples[name] ??= [];
  samples[name].push(...values.filter((value) => value !== undefined));
};

/** One start of the application with everything measured in it. */
async function round(exe: string, files: string, data: string, samples: Samples) {
  const log = join(data, "perf.json");
  const app = await launch({ exe, data, folder: files, env: { GOODFILES_PERF_LOG: log } });
  try {
    const { page } = app;
    const rows = (count: number) => page.locator(`[role=grid][aria-rowcount="${count}"]`);
    await rows(2).waitFor();
    for (const [name, count] of [
      ["files-1k", 1000],
      ["files-100k", 100_000],
    ] as const) {
      await page.getByRole("row").getByText(name, { exact: true }).dblclick();
      await rows(count).locator("#folder-row-20").waitFor({ timeout: 20_000 });
      if (count === 100_000) {
        add(samples, "key to picture", ...(await keys(page)));
        add(samples, "scroll: frame interval", ...(await scroll(page)));
      }
      await page.keyboard.press("Alt+ArrowLeft");
      await rows(2).waitFor();
    }
    // The interface sends its marks once a second.
    await page.waitForTimeout(1200);
  } catch (error) {
    await app.close().catch(() => undefined);
    throw error;
  }
  await app.close();

  const marks: Mark[] = JSON.parse(readFileSync(log, "utf8"));
  const at = (name: string) => marks.find((mark) => mark.name === name)?.atMs;
  add(samples, "start: window", at("window:created"));
  const first = marks.find((mark) => mark.name === "folder:first-screen");
  if (first) add(samples, "start: usable", first.atMs + (first.durationMs ?? 0));
  const opened = marks.filter((mark) => mark.name === "folder:first-screen");
  // In the order opened: start, 1,000, back, 100,000, back.
  add(samples, "folder of 1,000: first screen", opened[1]?.durationMs);
  add(samples, "folder of 100,000: first screen", opened[3]?.durationMs);
}

/** From the key event until the frame that shows the new row is finished. */
async function keys(page: Page): Promise<number[]> {
  await page.getByRole("grid").focus();
  await page.evaluate(() => {
    const times: number[] = [];
    (globalThis as { keyTimes?: number[] }).keyTimes = times;
    addEventListener(
      "keydown",
      (event) =>
        requestAnimationFrame(() => {
          const channel = new MessageChannel();
          channel.port1.onmessage = () => times.push(performance.now() - event.timeStamp);
          channel.port2.postMessage(null);
        }),
      true,
    );
  });
  for (let i = 0; i < 40; i++) {
    await page.keyboard.press("ArrowDown");
    await page.waitForTimeout(15);
  }
  return page.evaluate(() => (globalThis as { keyTimes?: number[] }).keyTimes ?? []);
}

/** Frame intervals during three seconds of scrolling by browser gesture. */
async function scroll(page: Page): Promise<number[]> {
  const box = await page.getByRole("grid").locator("..").boundingBox();
  if (!box) throw new Error("The list is not visible");
  const session = await page.context().newCDPSession(page);
  await page.evaluate(() => {
    const times: number[] = [];
    const state = { times, running: true };
    (globalThis as { perfFrames?: typeof state }).perfFrames = state;
    const next = (time: number) => {
      times.push(time);
      if (state.running) requestAnimationFrame(next);
    };
    requestAnimationFrame(next);
  });
  await session.send("Input.synthesizeScrollGesture", {
    x: Math.round(box.x + box.width / 2),
    y: Math.round(box.y + box.height / 2),
    yDistance: -18_000,
    speed: 6000,
    gestureSourceType: "mouse",
  });
  const times = await page.evaluate(() => {
    const { perfFrames: frames } = globalThis as {
      perfFrames?: { times: number[]; running: boolean };
    };
    if (!frames) return [];
    frames.running = false;
    return frames.times;
  });
  await session.detach();
  return times.slice(1).map((time, i) => time - (times[i] ?? time));
}

function report(name: string, samples: Samples) {
  const rows = Object.entries(samples).map(([measure, values]) => {
    const budget = budgets[measure];
    const value = budget ? percentile(values, budget.p) : Number.NaN;
    return {
      measure,
      samples: values.length,
      median: percentile(values, 0.5).toFixed(1),
      p95: percentile(values, 0.95).toFixed(1),
      p99: percentile(values, 0.99).toFixed(1),
      budget: budget ? `p${budget.p * 100} <= ${budget.ms}` : "",
      met: budget ? value <= budget.ms : "",
    };
  });
  process.stdout.write(`\n${name}\n`);
  // biome-ignore lint/suspicious/noConsole: the table is the output of this tool
  console.table(rows);
  return rows.every((row) => row.met !== false);
}

const release = await takePerfLock(120_000);
mkdirSync(options.work, { recursive: true });
const work = mkdtempSync(join(options.work, "goodfiles-perf-"));
try {
  const files = join(work, "files");
  execFileSync(
    "cargo",
    [
      "run",
      "-q",
      "--release",
      "-p",
      "gf-devtools",
      "--",
      "dataset",
      files,
      "--files-1k",
      "--files-100k",
    ],
    { stdio: "inherit" },
  );
  const builds = [
    { name: "candidate", exe: options.app, samples: {} as Samples },
    ...(options.base ? [{ name: "base", exe: options.base, samples: {} as Samples }] : []),
  ];
  // The first start of each build fills the caches and is not counted.
  for (let i = 0; i <= Number(options.rounds); i++) {
    for (const build of builds) {
      const data = join(work, build.name);
      mkdirSync(data, { recursive: true });
      await round(build.exe, files, data, i === 0 ? {} : build.samples);
    }
  }
  const [candidate, base] = builds;
  if (!candidate) throw new Error("Nothing was measured");
  const met = report(candidate.name, candidate.samples);
  let failed = options.budgets && !met;
  if (base) {
    report(base.name, base.samples);
    const changes = compare(base.samples, candidate.samples);
    // biome-ignore lint/suspicious/noConsole: the table is the output of this tool
    console.table(changes);
    failed ||= changes.some((change) => change.worse);
  }
  mkdirSync(join(options.out, ".."), { recursive: true });
  writeFileSync(
    options.out,
    JSON.stringify(Object.fromEntries(builds.map((b) => [b.name, b.samples])), null, 2),
  );
  process.exitCode = failed ? 1 : 0;
} finally {
  rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
  release();
}
