// Changes that other programs make in the open folder show without a refresh.
import { mkdirSync, mkdtempSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { appPath, launch, type RunningApp, removeFolder } from "./launch";

const OUT = "test-results/host";
let folder: string;
let app: RunningApp;

const grid = () => app.page.getByRole("grid");
const row = (name: string) => grid().locator("[id^='folder-row-']", { hasText: name });

test.beforeAll(async () => {
  mkdirSync(OUT, { recursive: true });
  folder = mkdtempSync(join(tmpdir(), "goodfiles-watched-"));
  mkdirSync(join(folder, "素材"));
  for (const name of ["合同.docx", "报价.xlsx", "封面.png"]) writeFileSync(join(folder, name), "");
  app = await launch({ exe: appPath(), folder });
  await expect(grid()).toHaveAttribute("aria-rowcount", "4");
});

test.afterAll(async () => {
  try {
    await app?.close();
  } finally {
    await removeFolder(folder);
  }
});

test("a new file appears in its place", async () => {
  writeFileSync(join(folder, "0 目录.txt"), "sample");
  await expect(grid()).toHaveAttribute("aria-rowcount", "5");
  // Below the folder and above the other files.
  await expect(app.page.locator("#folder-row-1")).toContainText("0 目录.txt");
});

test("a file that is renamed stays selected", async () => {
  await row("报价.xlsx").click();
  await expect(row("报价.xlsx")).toHaveAttribute("aria-selected", "true");
  renameSync(join(folder, "报价.xlsx"), join(folder, "00 报价 终稿.xlsx"));
  await expect(row("00 报价 终稿.xlsx")).toHaveAttribute("aria-selected", "true");
  await expect(row("报价.xlsx")).toHaveCount(0);
  await expect(grid().locator("[aria-selected='true']")).toHaveCount(1);
  await expect(grid()).toHaveAttribute("aria-rowcount", "5");
  await app.page.screenshot({ path: `${OUT}/watched.png` });
});

test("a file that is deleted goes, and the selection stays", async () => {
  rmSync(join(folder, "封面.png"));
  await expect(grid()).toHaveAttribute("aria-rowcount", "4");
  await expect(row("封面.png")).toHaveCount(0);
  await expect(row("00 报价 终稿.xlsx")).toHaveAttribute("aria-selected", "true");
});

test("a folder that is deleted says so", async () => {
  await removeFolder(folder);
  const alert = app.page.getByRole("alert");
  // Windows reports it at once; otherwise it is noticed within five seconds.
  await expect(alert).toBeVisible({ timeout: 10_000 });
  await expect(alert).toContainText(/找不到此文件夹|Can’t find this folder|Folder not found/);
  await app.page.screenshot({ path: `${OUT}/watched-gone.png` });
});
