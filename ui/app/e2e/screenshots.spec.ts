import { mkdirSync } from "node:fs";
import { test } from "@playwright/test";
import { states } from "./states";

const NOW = "2026-12-30T11:00:00";

/** What each state is photographed in: both themes, both languages, three scales. */
const looks = [
  { id: "light-zh-100", theme: "light", lang: "zh-CN", width: 1440, height: 900, scale: 1 },
  { id: "dark-zh-100", theme: "dark", lang: "zh-CN", width: 1440, height: 900, scale: 1 },
  { id: "light-en-125", theme: "light", lang: "en", width: 1536, height: 864, scale: 1.25 },
  { id: "dark-en-150", theme: "dark", lang: "en", width: 1280, height: 720, scale: 1.5 },
  { id: "light-zh-half", theme: "light", lang: "zh-CN", width: 960, height: 1040, scale: 1 },
];

mkdirSync("test-results/screenshots", { recursive: true });

for (const look of looks) {
  test.describe(look.id, () => {
    test.use({
      viewport: { width: look.width, height: look.height },
      deviceScaleFactor: look.scale,
    });
    for (const state of states) {
      test(state.name, async ({ page }) => {
        const query = { ...state.query, theme: look.theme, lang: look.lang, now: NOW };
        await page.goto(`/?${new URLSearchParams(query)}`);
        await page.getByRole("main").waitFor();
        await page.evaluate(() => document.fonts.ready);
        await page.screenshot({ path: `test-results/screenshots/${state.name}-${look.id}.png` });
      });
    }
  });
}
