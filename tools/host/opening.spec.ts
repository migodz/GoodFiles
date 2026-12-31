// How the application starts, and what it keeps, in the real application.
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { appPath, launch, newDataFolder, type RunningApp, request, startAgain } from "./launch";
import { appWindows, moveWindow } from "./windows";

const exe = appPath();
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
