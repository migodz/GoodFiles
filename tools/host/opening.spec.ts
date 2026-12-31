// How the application starts, what it keeps, and how it stays ready, in the real application.
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { appPath, launch, newDataFolder, type RunningApp, request, startAgain } from "./launch";
import { appWindows, childProcesses, moveWindow } from "./windows";

const exe = appPath();
/**
 * Finds a window that is not ready and has to load its page first. The budget of 50 ms is
 * stricter, but only a measurement on the reference computer can judge it: how busy a shared
 * runner is changes from one run to the next.
 */
const WAKE_LIMIT_MS = 250;
let data: string;
let folder: string;
let app: RunningApp | undefined;

test.beforeEach(() => {
  data = newDataFolder();
  folder = mkdtempSync(join(tmpdir(), "goodfiles-files-"));
  mkdirSync(join(folder, "资料"));
  writeFileSync(join(folder, "说明.txt"), "");
});

test.afterEach(async () => {
  try {
    await app?.close();
  } finally {
    app = undefined;
    for (const path of [folder, data]) {
      rmSync(path, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    }
  }
});

const visible = (pid: number) => appWindows(pid).filter((window) => window.visible);

const running = (pid: number): boolean => {
  try {
    return process.kill(pid, 0);
  } catch {
    return false;
  }
};

/** Collects the events of one name that reach a page. */
const listen = (page: Page, name: string) =>
  page.evaluate((wanted) => {
    const scope = globalThis as unknown as {
      chrome: { webview: EventTarget };
      heard: unknown[];
    };
    scope.heard = [];
    scope.chrome.webview.addEventListener("message", (event) => {
      const { data: message } = event as MessageEvent;
      if (message.event === wanted) scope.heard.push(message.data);
    });
  }, name);
const heard = (page: Page) =>
  page.evaluate(() => (globalThis as unknown as { heard: unknown[] }).heard);

test("a second start opens its folder in the running application", async () => {
  app = await launch({ exe, data });
  const opened = app.page.context().waitForEvent("page");
  expect(await startAgain(exe, data, [folder])).toBe(0);
  const page = await opened;
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "2");
  await expect.poll(() => visible(app?.pid ?? 0)).toHaveLength(2);
});

test("a page that has started hears about folders and files instead", async () => {
  app = await launch({ exe, data });
  const { page } = app;
  await listen(page, "app.openRequested");
  expect((await request(page, "app.start", {})).session).toBeNull();

  expect(await startAgain(exe, data, [join(folder, "说明.txt")])).toBe(0);
  const file = { path: folder, select: [join(folder, "说明.txt")], newTab: true };
  await expect.poll(() => heard(page)).toEqual([file]);
  expect(await startAgain(exe, data, [`/select,${join(folder, "资料")}`])).toBe(0);
  const selected = { path: folder, select: [join(folder, "资料")], newTab: true };
  await expect.poll(() => heard(page)).toEqual([file, selected]);
  expect(visible(app.pid)).toHaveLength(1);
});

test("windows come back at their place with their tabs", async () => {
  app = await launch({ exe, data });
  const [first] = visible(app.pid);
  if (!first) throw new Error("The application has no window");
  moveWindow(first.handle, 60, 40, 900, 620);
  const session = { tabs: [{ location: folder }] };
  await request(app.page, "app.start", {});
  await request(app.page, "app.saveSession", { session });
  await app.close();

  app = await launch({ exe, data });
  const [again] = visible(app.pid);
  expect(again).toMatchObject({ left: 60, top: 40, width: 900, height: 620, maximized: false });
  expect((await request(app.page, "app.start", {})).session).toEqual(session);

  await request(app.page, "app.windowAction", { action: "toggleMaximize" });
  await expect.poll(() => visible(app?.pid ?? 0)[0]?.maximized).toBe(true);
  await app.close();
  app = await launch({ exe, data });
  expect(visible(app.pid)[0]?.maximized).toBe(true);
  await request(app.page, "app.windowAction", { action: "toggleMaximize" });
  await expect
    .poll(() => visible(app?.pid ?? 0)[0])
    .toMatchObject({ left: 60, top: 40, width: 900, height: 620 });
});

test("windows come back with their tabs after the application was ended by force", async () => {
  app = await launch({ exe, data });
  const { page, pid } = app;
  const [first] = visible(pid);
  if (!first) throw new Error("The application has no window");
  await request(page, "app.start", {});
  moveWindow(first.handle, 60, 40, 900, 620);
  const session = { tabs: [{ location: folder }] };
  await request(page, "app.saveSession", { session });
  const stored = () => {
    try {
      return JSON.parse(readFileSync(join(data, "windows.json"), "utf8")).windows[0];
    } catch {
      return undefined;
    }
  };
  // Nothing closes in good order below, so it has to be on the disk already.
  const placement = { left: 60, top: 40, width: 900, height: 620 };
  await expect.poll(stored).toMatchObject({ session, placement });

  const parts = childProcesses(pid);
  expect(parts.length).toBeGreaterThan(0);
  process.kill(pid, "SIGKILL");
  app = undefined;
  // WebView2 lets go of its folder a moment later.
  await expect.poll(() => [pid, ...parts].filter(running), { timeout: 15_000 }).toEqual([]);

  app = await launch({ exe, data });
  expect(visible(app.pid)).toMatchObject([{ ...placement, maximized: false }]);
  expect((await request(app.page, "app.start", {})).session).toEqual(session);
});

test("after the last window closes, the next one appears from the background", async () => {
  const log = join(data, "perf.json");
  app = await launch({ exe, data, env: { GOODFILES_PERF_LOG: log } });
  const { page, pid } = app;
  const next = page.context().waitForEvent("page");
  await request(page, "app.windowAction", { action: "close" }).catch(() => undefined);
  const prepared = await next;
  await prepared.getByRole("main").waitFor({ state: "attached" });
  await expect.poll(() => appWindows(pid).map((window) => window.visible)).toEqual([false]);

  // The first frame that the page draws after it was hidden.
  await prepared.evaluate(() => {
    const scope = globalThis as unknown as { drawn: Promise<number> };
    scope.drawn = new Promise((resolve) => {
      document.addEventListener("visibilitychange", () => {
        if (document.visibilityState !== "visible") return;
        requestAnimationFrame(() => requestAnimationFrame(() => resolve(Date.now())));
      });
    });
  });
  const evaluate = await app.detach();
  await expect.poll(() => evaluate("document.visibilityState")).toBe("hidden");
  // It draws nothing while it waits.
  const frames = `new Promise((resolve) => {
    let count = 0;
    const draw = () => { count += 1; requestAnimationFrame(draw); };
    requestAnimationFrame(draw);
    setTimeout(() => resolve(count), 500);
  })`;
  expect(await evaluate(frames)).toBe(0);

  const asked = Date.now();
  expect(await startAgain(exe, data, [])).toBe(0);
  const total = Number(await evaluate("globalThis.drawn")) - asked;
  await expect.poll(() => visible(pid)).toHaveLength(1);
  expect(await evaluate("document.visibilityState")).toBe("visible");
  expect(await startAgain(exe, data, ["--quit"])).toBe(0);
  app = undefined;

  const marks: { name: string; atMs: number }[] = JSON.parse(readFileSync(log, "utf8"));
  const at = (name: string, from = 0) =>
    marks.find((mark) => mark.name === name && mark.atMs >= from)?.atMs ?? Number.NaN;
  // WebView2 has confirmed that the page is hidden and that it lets go of memory.
  const wake = at("window:wake");
  expect(at("window:resting")).toBeLessThan(wake);
  const inside = Math.round(at("window:shown", wake) - wake);
  expect(inside).toBeLessThan(WAKE_LIMIT_MS);
  process.stdout.write(
    `from the background: ${inside} ms from the request to the window, ` +
      `${total} ms from the start of the second process to its first frame\n`,
  );
});

test("a folder opened from the background keeps the tabs of the last window", async () => {
  app = await launch({ exe, data });
  const { page, pid } = app;
  const session = { tabs: [{ location: folder }] };
  await request(page, "app.saveSession", { session });
  const next = page.context().waitForEvent("page");
  await request(page, "app.windowAction", { action: "close" }).catch(() => undefined);
  await next;

  expect(await startAgain(exe, data, [join(folder, "资料")])).toBe(0);
  await expect.poll(() => appWindows(pid).map((window) => window.visible)).toEqual([true]);
  expect(await startAgain(exe, data, ["--quit"])).toBe(0);
  app = undefined;
  const saved = JSON.parse(readFileSync(join(data, "windows.json"), "utf8"));
  expect(saved.windows).toHaveLength(1);
  expect(saved.windows[0].session).toEqual(session);
});

test("the setting opens folders in windows, and a switch does so once", async () => {
  app = await launch({ exe, data });
  const { page, pid } = app;
  await request(page, "app.start", {});
  expect(await startAgain(exe, data, ["--new-window", folder])).toBe(0);
  await expect.poll(() => visible(pid)).toHaveLength(2);
  await request(page, "settings.set", { values: { "settings.openFoldersIn": "window" } });
  expect(await startAgain(exe, data, [folder])).toBe(0);
  await expect.poll(() => visible(pid)).toHaveLength(3);
});

test("without the background, closing the last window ends the application", async () => {
  writeFileSync(join(data, "settings.json"), '{"values":{"settings.runInBackground":false}}');
  app = await launch({ exe, data });
  const { page, pid } = app;
  await request(page, "app.windowAction", { action: "close" }).catch(() => undefined);
  await expect.poll(() => appWindows(pid)).toHaveLength(0);
  await expect.poll(() => running(pid)).toBe(false);
  app = undefined;
});

test("the uninstaller can take the registration back without a window", async () => {
  expect(await startAgain(exe, data, ["--remove-integration"])).toBe(0);
  // It has not started the application: nothing was stored, not even by WebView2.
  expect(readdirSync(data)).toEqual([]);
});
