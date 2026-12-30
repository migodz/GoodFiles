// Measures the built application on Windows. See docs/architecture/performance.md.
//
//   pnpm perf                         measures target/release/goodfiles.exe
//   pnpm perf --base <exe>            also measures another build, in turns, and compares
//   pnpm perf --budgets               fails when a budget of the reference computer is missed
//   pnpm perf --rounds 20             starts of each build; an acceptance run needs 20
//
// Creates its files in a new folder under --work (default: the temporary folder) and removes
// that folder at the end.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { appPath, type LaunchOptions, launch, type RunningApp } from "../host/launch.ts";
import { prepareRaise, privateMemory, windowState } from "../host/windows.ts";
import { takePerfLock } from "./lock.ts";
import { checkDrawing, dragScrollBar, keys, refresh, scroll, selectAll, sort } from "./measures.ts";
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

/** Starts the application and raises its window as soon as it appears. */
async function launchOnTop(options: LaunchOptions): Promise<RunningApp> {
  const helper = await prepareRaise();
  try {
    const app = await launch({ ...options, onSpawn: helper.raise });
    // Nothing else may run while the application is measured.
    await helper.finished;
    return app;
  } finally {
    helper.stop();
  }
}

/** Brings the window above others if one covers it, and says whether that was so. */
function uncover(pid: number): boolean {
  if (!windowState(pid).covered) return false;
  if (windowState(pid, true).covered) {
    throw new Error("Another window covers the application. Close or minimise it and start again.");
  }
  return true;
}

/** One start of the application with everything measured in it. */
async function round(exe: string, files: string, data: string, samples: Samples) {
  let covered = false;
  const log = join(data, "perf.json");
  const app = await launchOnTop({ exe, data, folder: files, env: { GOODFILES_PERF_LOG: log } });
  try {
    const { page } = app;
    const rows = (count: number) => page.locator(`[role=grid][aria-rowcount="${count}"]`);
    await rows(2).waitFor();
    covered = uncover(app.pid);
    await page.bringToFront();
    await checkDrawing(page);
    for (const [name, count] of [
      ["files-1k", 1000],
      ["files-100k", 100_000],
    ] as const) {
      await page.getByRole("row").getByText(name, { exact: true }).dblclick();
      await rows(count).locator("#folder-row-20").waitFor({ timeout: 20_000 });
      if (count === 100_000) {
        add(samples, "key to picture", ...(await keys(page)));
        add(samples, "scroll: frame interval", ...(await scroll(page)));
        add(samples, "scroll bar: frame interval", ...(await dragScrollBar(page)));
        add(samples, "select all", ...(await selectAll(page)));
        add(samples, "sort", ...(await sort(page)));
        await refresh(page);
        add(samples, "memory", privateMemory(app.pid));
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
  // Windows draws a covered window later, so such a start says nothing about the application.
  if (first && !covered) add(samples, "start: usable", first.atMs + (first.durationMs ?? 0));
  const refreshes = marks.filter((mark) => mark.name === "command:browse.refresh");
  add(samples, "refresh", ...refreshes.map((mark) => mark.durationMs));
  const opened = marks.filter((mark) => mark.name === "folder:first-screen");
  // In the order opened: start, 1,000, back, 100,000, back.
  add(samples, "folder of 1,000: first screen", opened[1]?.durationMs);
  add(samples, "folder of 100,000: first screen", opened[3]?.durationMs);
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
      budget: budget ? `p${budget.p * 100} <= ${budget.limit}` : "",
      met: budget ? value <= budget.limit : "",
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
  // Last, so that the other results are there all the same.
  const covered = builds.filter(({ samples }) => !samples["start: usable"]?.length);
  if (covered.length > 0) {
    const names = covered.map(({ name }) => name).join(", ");
    process.stderr.write(
      `\nNo valid start time (${names}): another window covered the application at every start.\n` +
        "Close or minimise it and start again.\n",
    );
    failed = true;
  }
  process.exitCode = failed ? 1 : 0;
} finally {
  rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
  release();
}
