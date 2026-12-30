// Runs the real application on Windows: host, WebView2 and file system together.
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { appPath, launch, type RunningApp } from "./launch";

const OUT = "test-results/host";
let folder: string;
let app: RunningApp;

test.beforeAll(async () => {
  mkdirSync(OUT, { recursive: true });
  folder = mkdtempSync(join(tmpdir(), "goodfiles-files-"));
  mkdirSync(join(folder, "样片"));
  for (const name of ["项目计划书.docx", "画册版式 V3.pdf", "图片清单.json", "README"]) {
    writeFileSync(join(folder, name), "sample");
  }
  for (let i = 0; i < 300; i++) {
    writeFileSync(join(folder, `照片_${String(i).padStart(4, "0")}.jpg`), "");
  }
  app = await launch({ exe: appPath(), folder });
});

test.afterAll(async () => {
  await app?.close();
  rmSync(folder, { recursive: true, force: true });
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

test("settings are stored", async () => {
  const { page } = app;
  await page.keyboard.press("Control+b");
  await expect.poll(() => existsSync(join(app.data, "settings.json"))).toBe(true);
});
