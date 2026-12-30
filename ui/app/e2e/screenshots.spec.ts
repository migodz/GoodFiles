import { mkdirSync } from "node:fs";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { messageStart, states } from "./states";

type Role = Parameters<Page["getByRole"]>[0];

const NOW = "2026-12-30T11:00:00";

/** What each state is photographed in: themes, languages, scales and window widths. */
const looks = [
  { id: "light-zh-100", theme: "light", lang: "zh-CN", width: 1440, height: 900, scale: 1 },
  { id: "dark-zh-100", theme: "dark", lang: "zh-CN", width: 1440, height: 900, scale: 1 },
  { id: "light-en-125", theme: "light", lang: "en", width: 1536, height: 864, scale: 1.25 },
  { id: "dark-en-150", theme: "dark", lang: "en", width: 1280, height: 720, scale: 1.5 },
  { id: "light-zh-half", theme: "light", lang: "zh-CN", width: 960, height: 1040, scale: 1 },
  { id: "dark-zh-half", theme: "dark", lang: "zh-CN", width: 960, height: 1040, scale: 1 },
  { id: "light-en-half", theme: "light", lang: "en", width: 960, height: 1040, scale: 1 },
  { id: "light-zh-wide", theme: "light", lang: "zh-CN", width: 1760, height: 990, scale: 1 },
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
        // Anywhere in the window, because dialogs and menus stand above the page.
        const { role, message } = state.shows;
        const visible = (found: Locator) => found.filter({ visible: true }).first();
        if (role) await expect(visible(page.getByRole(role as Role))).toBeVisible();
        if (message) {
          const text = page.getByText(messageStart(message, look.lang));
          await expect(visible(text)).toBeVisible();
        }
        await page.evaluate(() => document.fonts.ready);
        await page.screenshot({
          animations: "disabled",
          path: `test-results/screenshots/${state.name}-${look.id}.png`,
        });
      });
    }
  });
}
