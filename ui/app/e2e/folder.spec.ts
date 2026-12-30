import { expect, test } from "@playwright/test";

const open = (extra: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ page: "folder", path: "D:\\工作", lang: "zh-CN", ...extra })}`;

test("the keyboard moves through a folder of 100,000 items", async ({ page }) => {
  await page.goto(open({ rows: "100000" }));
  await expect(page.getByText("100,000 个项目")).toBeVisible();
  const grid = page.getByRole("grid");
  await grid.focus();
  await page.keyboard.press("End");
  await expect(grid).toHaveAttribute("aria-activedescendant", "folder-row-99999");
  await expect(page.locator("#folder-row-99999")).toBeInViewport();
  await page.keyboard.press("Home");
  await expect(page.locator("#folder-row-0")).toBeInViewport();
});

test("scrolling reuses rows instead of creating elements", async ({ page }) => {
  await page.goto(open({ rows: "100000" }));
  await page.locator("#folder-row-0").waitFor();
  const result = await page.evaluate(async () => {
    const scroller = document.querySelector('[role="grid"]')?.parentElement;
    if (!scroller) throw new Error("No list");
    let added = 0;
    const observer = new MutationObserver((records) => {
      for (const record of records) added += record.addedNodes.length;
    });
    const row = document.querySelector('[role="row"][id]');
    const rows = row?.parentElement?.parentElement;
    if (!rows) throw new Error("No rows");
    const before = rows.childElementCount;
    observer.observe(rows, { childList: true });
    for (let i = 0; i < 60; i++) {
      scroller.scrollTop += 400;
      await new Promise(requestAnimationFrame);
    }
    observer.disconnect();
    return { added, before, after: rows.childElementCount };
  });
  // The list grows once, when content appears above the visible part.
  expect(result.added).toBeLessThanOrEqual(25);
  expect(result.after).toBeLessThan(90);
});

test("tabs open and close with the keyboard", async ({ page }) => {
  await page.goto(open());
  await expect(page.getByRole("tab")).toHaveCount(1);
  await page.keyboard.press("Control+b");
  await expect(page.getByRole("navigation", { name: "导航" })).toBeHidden();
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(page.getByRole("tab", { name: "主页" })).toBeVisible();
});
