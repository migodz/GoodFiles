// Runs the real application on Windows: host, WebView2 and file system together.
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { appPath, launch, newDataFolder, type RunningApp, removeFolder, request } from "./launch";
import { windowState } from "./windows";

const OUT = "test-results/host";
// Playwright also loads this file to list the tests, so nothing is created here.
let data: string;
/** When each step of the first start was reached. It is by far the slowest one. */
let firstStart: string;
let folder: string;
let app: RunningApp;

test.beforeAll(async () => {
  mkdirSync(OUT, { recursive: true });
  data = newDataFolder();
  firstStart = join(data, "first-start.json");
  folder = mkdtempSync(join(tmpdir(), "goodfiles-files-"));
  mkdirSync(join(folder, "样片"));
  for (const name of ["项目计划书.docx", "画册版式 V3.pdf", "图片清单.json", "README"]) {
    writeFileSync(join(folder, name), "sample");
  }
  for (let i = 0; i < 300; i++) {
    writeFileSync(join(folder, `照片_${String(i).padStart(4, "0")}.jpg`), "");
  }
  app = await launch({ exe: appPath(), folder, data, env: { GOODFILES_PERF_LOG: firstStart } });
});

test.afterAll(async () => {
  try {
    await app?.close();
  } finally {
    for (const path of [folder, data]) await removeFolder(path);
  }
});

test("a folder given on the command line is shown and can be scrolled", async () => {
  const { page } = app;
  const grid = page.getByRole("grid");
  await expect(grid).toHaveAttribute("aria-rowcount", "305");
  await expect(page.locator("#folder-row-0")).toContainText("样片");
  await page.screenshot({ path: `${OUT}/folder.png` });

  await page.screencast.start({ path: `${OUT}/scroll.webm` });
  await grid.focus();
  for (let i = 0; i < 12; i++) await page.keyboard.press("PageDown");
  await page.keyboard.press("End");
  await expect(page.locator("#folder-row-304")).toBeInViewport();
  await page.keyboard.press("Home");
  await expect(page.locator("#folder-row-0")).toBeInViewport();
  await page.screencast.stop();
});

test("the interface begins at the top of the window, without a title bar of Windows", () => {
  expect(windowState(app.pid).titleBar).toBe(0);
});

test("the command bar finds files by their pinyin", async () => {
  const { page } = app;
  await page.keyboard.press("Control+k");
  await page.keyboard.type("xmjhs");
  const found = page.getByRole("option", { name: /项目计划书\.docx/ });
  await expect(found).toBeVisible();
  await page.screenshot({ path: `${OUT}/search.png` });
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("grid")).toBeFocused();
});

test("a file in place of a folder says why", async () => {
  const code = await request(app.page, "browse.open", {
    path: join(folder, "README"),
    view: {
      sort: "name",
      descending: false,
      foldersFirst: true,
      group: null,
      showHidden: false,
      showProtected: false,
      collation: "pinyin",
      filter: "",
      kinds: [],
      tags: [],
      modifiedAfterMs: null,
      modifiedBeforeMs: null,
    },
  }).catch((error: Error) => error.message);
  expect(code).toContain("notAFolder");
});

test("settings changed in quick succession keep their order", async () => {
  const { page } = app;
  // Sent without waiting; the last one must win.
  const sent = Array.from({ length: 50 }, (_, i) =>
    request(page, "settings.set", { values: { "test.last": i } }),
  );
  await Promise.all(sent);
  expect(await request(page, "settings.get", {})).toEqual({ values: { "test.last": 49 } });
  await request(page, "settings.reset", { keys: ["test.last"] });
});

test("refresh shows new files, and a folder that is gone says why", async () => {
  const { page } = app;
  const grid = page.getByRole("grid");
  writeFileSync(join(folder, "新文件.txt"), "");
  await page.keyboard.press("F5");
  await expect(grid).toHaveAttribute("aria-rowcount", "306");

  rmSync(join(folder, "样片"), { recursive: true });
  await page.locator("#folder-row-0").dblclick();
  await expect(page.getByRole("alert")).toBeVisible();
  await page.screenshot({ path: `${OUT}/folder-missing.png` });
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(grid).toHaveAttribute("aria-rowcount", "305");
});

test("settings are stored and survive a restart", async () => {
  const values = { "test.value": "中文" };
  await request(app.page, "settings.set", { values });
  expect(JSON.parse(readFileSync(join(data, "settings.json"), "utf8"))).toEqual({ values });
  await app.close();
  const marks: { name: string; atMs: number; durationMs?: number }[] = JSON.parse(
    readFileSync(firstStart, "utf8"),
  );
  const steps = marks.filter(({ name }) => /^(app|window|notice|webview:[ec]|ui):?/.test(name));
  // To compare with other runs. A start that fails leaves its step in error.log instead.
  for (const { name, atMs, durationMs = 0 } of steps.slice(0, 20)) {
    process.stdout.write(`first start: ${name} after ${Math.round(atMs + durationMs)} ms\n`);
  }
  app = await launch({ exe: appPath(), folder, data });
  expect(await request(app.page, "settings.get", {})).toEqual({ values });
});

test("refreshing a folder that was deleted says why", async () => {
  const { page } = app;
  await expect(page.getByRole("grid")).toBeVisible();
  rmSync(folder, { recursive: true });
  await page.keyboard.press("F5");
  await expect(page.getByRole("alert")).toBeVisible();
});
