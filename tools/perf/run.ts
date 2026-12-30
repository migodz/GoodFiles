// Measures the built application on Windows. See docs/architecture/performance.md.
//
//   pnpm perf                         measures target/release/goodfiles.exe
//   pnpm perf --base <exe>            also measures another build, in turns, and compares;
//                                     measures again what seems worse before it says so
//   pnpm perf --budgets               fails when a budget of the reference computer is missed
//   pnpm perf --memory                shows only the memory, step by step and by process
//   pnpm perf --rounds 20             starts of each build; an acceptance run needs 20
//
// Creates its files in a new folder under --work (default: the temporary folder) and removes
// that folder at the end.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import {
  appPath,
  type LaunchOptions,
  launch,
  type RunningApp,
  removeFolder,
} from "../host/launch.ts";
import { type Memory, prepareRaise, privateMemory, windowState } from "../host/windows.ts";
import { searchOf, whileIndexing } from "./indexing.ts";
import { takePerfLock } from "./lock.ts";
import {
  checkDrawing,
  dragMissing,
  dragScrollBar,
  dragWithRests,
  keys,
  refresh,
  scroll,
  scrollMissing,
  selectAll,
  sort,
} from "./measures.ts";
import { budgets, judge, type Parts, partsFor, percentile, type Samples } from "./stats.ts";

const { values: options } = parseArgs({
  options: {
    app: { type: "string", default: appPath() },
    base: { type: "string" },
    budgets: { type: "boolean", default: false },
    memory: { type: "boolean", default: false },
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

if (options.memory && options.budgets) {
  throw new Error("--memory shows how the memory is used and checks no budget");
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

/** What is shown but not compared: which process uses the memory. */
interface Build {
  name: string;
  exe: string;
  samples: Samples;
  memory: Samples;
}

/** Builds without an index: their numbers "while indexing" are those of ordinary use. */
const without = new Set<string>();

function addMemory(memory: Samples, step: string, { total, kinds }: Memory) {
  add(memory, `${step}: total`, total);
  for (const [kind, size] of Object.entries(kinds)) add(memory, `${step}: ${kind}`, size);
}

/** One start of the application with everything measured in it. */
async function round({ name, exe, samples, memory }: Build, files: string, data: string) {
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
    for (const [folder, count] of [
      ["files-1k", 1000],
      ["files-100k", 100_000],
    ] as const) {
      await page.getByRole("row").getByText(folder, { exact: true }).dblclick();
      await rows(count).locator("#folder-row-20").waitFor({ timeout: 20_000 });
      if (count === 100_000) {
        add(samples, "key to picture", ...(await keys(page)));
        const scrolled = await scroll(page);
        add(samples, "scroll: frame interval", ...scrolled.intervals);
        add(samples, "scroll: work per frame", scrolled.work);
        // Directly after the gesture, which is the hardest moment for the browser.
        const dragged = await dragScrollBar(page);
        add(samples, "scroll bar: frame interval", ...dragged.intervals);
        add(samples, "scroll bar: work per frame", dragged.work);
        add(samples, "select all", ...(await selectAll(page)));
        add(samples, "sort", ...(await sort(page)));
        await refresh(page);
        const used = privateMemory(app.pid);
        add(samples, "memory", used.total);
        addMemory(memory, "at the end", used);
        // Last, because it leaves behind what the measures above would notice.
        const { works } = await whileIndexing(searchOf(page), [files], async () => {
          add(samples, "key to picture while indexing", ...(await keys(page)));
          const { intervals, work } = await scroll(page);
          add(samples, "scroll while indexing: frame interval", ...intervals);
          add(samples, "scroll while indexing: work per frame", work);
        });
        if (!works) without.add(name);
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

/** Another start for what else can go wrong in a long list. Each start keeps its window short. */
async function lookAtRows({ exe, samples }: Build, files: string, data: string) {
  const app = await launchOnTop({ exe, data, folder: join(files, "files-100k") });
  try {
    const { page } = app;
    await page.locator('[role=grid][aria-rowcount="100000"] #folder-row-20').waitFor();
    uncover(app.pid);
    await page.bringToFront();
    await checkDrawing(page);
    const rests = await dragWithRests(page);
    add(samples, "scroll bar at rest: longest frame", ...rests.longest);
    add(samples, "scroll bar at rest: work", ...rests.work);
    add(samples, "scroll: missing rows", ...(await scrollMissing(page)));
    add(samples, "scroll bar: missing rows", ...(await dragMissing(page)));
  } catch (error) {
    await app.close().catch(() => undefined);
    throw error;
  }
  await app.close();
}

/**
 * Shows what fills the memory. The reading after some quiet seconds is lower mainly by what the
 * browser had not collected yet.
 */
async function memorySteps({ exe, memory }: Build, files: string, data: string) {
  const app = await launchOnTop({ exe, data, folder: files });
  try {
    const { page } = app;
    const read = (step: string) => addMemory(memory, step, privateMemory(app.pid));
    await page.locator('[role=grid][aria-rowcount="2"]').waitFor();
    uncover(app.pid);
    await page.bringToFront();
    await checkDrawing(page);
    read("1 started");
    await page.getByRole("row").getByText("files-100k", { exact: true }).dblclick();
    await page.locator('[role=grid][aria-rowcount="100000"] #folder-row-20').waitFor();
    read("2 opened 100,000");
    await dragScrollBar(page);
    read("3 dragged");
    await refresh(page);
    read("4 refreshed");
    await page.waitForTimeout(5000);
    read("5 quiet for 5 s");
  } catch (error) {
    await app.close().catch(() => undefined);
    throw error;
  }
  await app.close();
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
      max: percentile(values, 1).toFixed(1),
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
  // The full name, as the index uses it: the temporary folder can have a short one.
  const files = join(realpathSync.native(work), "files");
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
  const build = (name: string, exe: string): Build => ({ name, exe, samples: {}, memory: {} });
  const candidate = build("candidate", options.app);
  const base = options.base ? build("base", options.base) : undefined;
  const builds = base ? [candidate, base] : [candidate];
  const folderOf = ({ name }: Build) => join(work, name);
  const measure = async (parts: Parts) => {
    for (let i = 0; i < Number(options.rounds); i++) {
      for (const build of builds) {
        if (options.memory) await memorySteps(build, files, folderOf(build));
        else {
          if (parts.round) await round(build, files, folderOf(build));
          if (parts.rows) await lookAtRows(build, files, folderOf(build));
        }
      }
    }
  };
  /** Shows and stores everything measured so far, and says whether the budgets are met. */
  const showAll = () => {
    const met = options.memory || report(candidate.name, candidate.samples);
    if (base && !options.memory) report(base.name, base.samples);
    for (const { name, memory } of builds) report(`${name}: memory in MB by process`, memory);
    mkdirSync(join(options.out, ".."), { recursive: true });
    const memory = Object.fromEntries(builds.map((b) => [b.name, b.memory]));
    const samples = Object.fromEntries(builds.map((b) => [b.name, b.samples]));
    writeFileSync(options.out, JSON.stringify({ ...samples, memory }, null, 2));
    return met;
  };

  // The first start of each build fills the caches and is not counted.
  for (const build of builds) {
    // Without this, the application indexes all drives of the computer, whose files differ.
    const index = join(folderOf(build), "index");
    mkdirSync(index, { recursive: true });
    const locations = [{ path: files, enabled: true }];
    writeFileSync(join(index, "locations.json"), JSON.stringify({ locations }));
    const unused = { ...build, samples: {}, memory: {} };
    if (options.memory) await memorySteps(unused, files, folderOf(build));
    else await round(unused, files, folderOf(build));
  }
  if (!options.memory && without.size > 0) {
    const names = [...without].join(", ");
    process.stdout.write(`\nNo index in ${names}: measured "while indexing" without one.\n`);
  }
  await measure({ round: true, rows: true });
  // Before the comparison, so that the results are there even if measuring again fails.
  let met = showAll();
  let failed = false;
  if (base && !options.memory) {
    const { suspects, worse, changes } = await judge(
      base.samples,
      candidate.samples,
      async (names, first) => {
        // biome-ignore lint/suspicious/noConsole: the table is the output of this tool
        console.table(first);
        process.stdout.write(`\nPerhaps worse, so measured again: ${names.join(", ")}\n`);
        await measure(partsFor(names));
        // More samples may show that a budget is missed, but not excuse that it was.
        met = showAll() && met;
      },
    );
    // biome-ignore lint/suspicious/noConsole: the table is the output of this tool
    console.table(changes);
    if (suspects.length > 0) {
      const result = worse.length > 0 ? `worse: ${worse.join(", ")}` : "nothing is worse";
      process.stdout.write(`\nWith all samples of both measurements, ${result}\n`);
      const cleared = suspects.filter((name) => !worse.includes(name));
      if (cleared.length > 0 && process.env.GITHUB_ACTIONS) {
        const text = `Seemed worse, but not with twice the samples: ${cleared.join(", ")}`;
        process.stdout.write(`::warning title=Speed::${text}\n`);
      }
    }
    failed = worse.length > 0;
  }
  failed ||= options.budgets && !met;
  // Last, so that the other results are there all the same.
  const covered = builds.filter(
    ({ samples }) => !options.memory && !samples["start: usable"]?.length,
  );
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
  await removeFolder(work).finally(release);
}
