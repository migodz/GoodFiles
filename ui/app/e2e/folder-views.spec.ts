import { expect, type Page, test } from "@playwright/test";

const open = (extra: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ page: "folder", path: "D:\\工作", lang: "zh-CN", theme: "light", state: "views", ...extra })}`;

const bar = (page: Page) => page.getByRole("toolbar", { name: "视图" });
const view = (page: Page, name: string) => bar(page).getByRole("button", { name });
const tiles = (page: Page) => page.getByRole("listbox", { name: "工作" });
const list = (page: Page) => page.getByRole("grid", { name: "工作" });
const selected = (page: Page) => page.locator('[id^="folder-row-"][aria-selected="true"]');
const TILES = "sample.view.tiles";

/** Row at the top of the visible part, below what stays there. */
const firstRow = (page: Page) =>
  page.evaluate(() => {
    const area = document.querySelector("main [data-scroll-area]");
    const heading = document.querySelector("[role='columnheader']")?.parentElement;
    const top = (heading ?? area)?.getBoundingClientRect();
    const edge = Math.round((heading ? top?.bottom : top?.top) ?? 0);
    const rows = [...document.querySelectorAll("[id^='folder-row-']")]
      .filter((row) => row.getBoundingClientRect().top >= edge - 1)
      .map((row) => Number(row.id.replace("folder-row-", "")));
    return Math.min(...rows);
  });

test("the views stand in their order, and only a choice of several is shown", async ({ page }) => {
  await page.goto(open());
  await expect(bar(page).getByRole("button")).toHaveText(["列表", TILES]);
  await expect(view(page, "列表")).toHaveAttribute("aria-pressed", "true");
  await page.goto(open({ state: "one-view" }));
  await expect(list(page)).toBeVisible();
  await expect(bar(page)).toHaveCount(0);
});

test("the selection and the place of the keyboard stay in another view", async ({ page }) => {
  await page.goto(open({ rows: "1000" }));
  await expect(list(page)).toBeFocused();
  await page.keyboard.press("End");
  for (let i = 0; i < 300; i += 50) await page.keyboard.press("PageUp");
  await page.keyboard.press("Shift+ArrowDown");
  const ids = await selected(page).evaluateAll((rows) => rows.map((row) => row.id).sort());
  expect(ids).toHaveLength(2);
  const at = (await list(page).getAttribute("aria-activedescendant")) ?? "";
  await view(page, TILES).click();
  await expect(tiles(page)).toBeFocused();
  await expect(tiles(page)).toHaveAttribute("aria-activedescendant", at);
  await expect(page.locator(`#${at}`)).toBeInViewport();
  expect(await selected(page).evaluateAll((rows) => rows.map((row) => row.id).sort())).toEqual(ids);
  await page.keyboard.press("Control+1");
  await expect(list(page)).toBeFocused();
  await expect(page.locator(`#${at}`)).toBeInViewport();
  await expect(selected(page)).toHaveCount(2);
});

test("without a selection the first visible item stays at the top", async ({ page }) => {
  await page.goto(open({ rows: "1000" }));
  await expect(list(page)).toBeVisible();
  await list(page).evaluate((grid) => {
    grid.closest("[data-scroll-area]")?.scrollTo(0, 8013);
  });
  await expect.poll(() => firstRow(page)).toBe(220);
  await view(page, TILES).dispatchEvent("click");
  await expect(tiles(page)).toBeVisible();
  // It stands anywhere in the first line.
  await expect.poll(() => firstRow(page)).toBe(220);
});

test("each folder keeps the view that was chosen for it", async ({ page }) => {
  await page.goto(open());
  await view(page, TILES).click();
  await tiles(page).getByRole("option", { name: "版式设计" }).dblclick();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("版式设计");
  await expect(page.getByRole("grid")).toBeVisible();
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(tiles(page)).toBeVisible();
  await expect(selected(page)).toContainText("版式设计");
  await page.keyboard.press("F5");
  await expect(tiles(page)).toBeVisible();
});

test("the bar is one stop for Tab, and arrows only move in it", async ({ page }) => {
  await page.goto(open());
  await view(page, "列表").focus();
  await page.keyboard.press("ArrowRight");
  await expect(view(page, TILES)).toBeFocused();
  await expect(list(page)).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(view(page, TILES)).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(tiles(page)).toBeVisible();
  await expect(view(page, TILES)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(tiles(page)).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(view(page, TILES)).toBeFocused();
  await page.keyboard.press("Home");
  await expect(view(page, "列表")).toBeFocused();
});

test("a view with items side by side has its own keys, and opens and selects alike", async ({
  page,
}) => {
  await page.goto(open());
  await view(page, TILES).click();
  const at = (row: number) =>
    expect(tiles(page)).toHaveAttribute("aria-activedescendant", `folder-row-${row}`);
  await page.keyboard.press("ArrowRight");
  await at(0);
  await expect(selected(page)).toHaveCount(1);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowDown");
  await at(5);
  await page.keyboard.press("Shift+ArrowRight");
  await expect(selected(page)).toHaveCount(2);
  await page.keyboard.press("End");
  await at(15);
  await page.keyboard.press("Home");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("版式设计");
});

test("without room only the chosen view keeps its name", async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 900 });
  await page.goto(open());
  const width = async (name: string) => (await view(page, name).boundingBox())?.width ?? 0;
  expect(await width("列表")).toBeGreaterThan(60);
  expect(await width(TILES)).toBeLessThan(40);
  await view(page, TILES).hover();
  await expect(page.locator("[popover][aria-hidden='true']")).toHaveText(TILES);
});

test("the scroll bar shows also for a view that comes later", async ({ page }) => {
  await page.goto(open({ rows: "1000" }));
  await expect(list(page)).toBeVisible();
  const area = page.locator("main [data-scroll-area]").first();
  const bar = area.locator("xpath=following-sibling::*[1]");
  await expect(bar).toBeVisible();
  await area.evaluate((each) => {
    // Without a drawing of what is around it, like a part that is read later.
    const spacer = document.createElement("div");
    spacer.style.flex = "none";
    const rest = [...each.children] as HTMLElement[];
    for (const child of rest) child.style.display = "none";
    Object.assign(window, { spacer });
    each.append(spacer);
  });
  await expect(bar).toBeHidden();
  await page.evaluate(() => {
    (window as unknown as { spacer: HTMLElement }).spacer.style.height = "5000px";
  });
  await expect(bar).toBeVisible();
});
