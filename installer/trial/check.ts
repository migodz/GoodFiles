// Goes through what the trial is offered for, and leaves pictures in test-results/trial.
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect } from "@playwright/test";
import { appPath, launch, newDataFolder, removeFolder, request } from "../../tools/host/launch.ts";

const out = "test-results/trial";
mkdirSync(out, { recursive: true });
const data = newDataFolder();
const folder = mkdtempSync(join(tmpdir(), "goodfiles-trial-"));
mkdirSync(join(folder, "旅行照片"));
for (const name of ["项目计划书.docx", "预算 2026.xlsx", "readme.md"]) {
  writeFileSync(join(folder, name), "sample");
}

const app = await launch({ exe: appPath(), folder, data });
try {
  const { page } = app;
  await expect(page.getByRole("grid")).toContainText("旅行照片");
  await page.screenshot({ path: `${out}/folder.png` });

  // The whole disk of a build server takes long to read, this folder does not.
  await request(page, "search.setLocations", {
    locations: [{ path: folder, enabled: true }],
    excluded: [],
  });
  await page.keyboard.press("Control+K");
  const field = page.getByRole("combobox");
  await expect(async () => {
    await field.fill("");
    await field.fill("xmjhs");
    await expect(page.getByRole("listbox")).toContainText("项目计划书", { timeout: 1000 });
  }).toPass({ timeout: 60_000 });
  await page.screenshot({ path: `${out}/search.png` });
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");

  await page.keyboard.press("Control+,");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.screenshot({ path: `${out}/settings.png` });
  // What a person sees, for the log.
  process.stdout.write(`${await page.locator("body").ariaSnapshot()}\n`);
} finally {
  await app.close();
  for (const path of [folder, data]) await removeFolder(path);
}
