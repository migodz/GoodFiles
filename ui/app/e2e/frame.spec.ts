import { expect, type Page, test } from "@playwright/test";

const open = (query: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ lang: "zh-CN", theme: "light", now: "2026-12-30T11:00", ...query })}`;
/** Shortcuts work once the interface is drawn. */
async function start(page: Page, query: Record<string, string> = {}) {
  await page.goto(open(query));
  await page.getByRole("main").waitFor();
}
const folder = { page: "folder", path: "D:\\工作" };
const picture = (page: Page, name: string) =>
  page.screenshot({ animations: "disabled", path: `test-results/screenshots/${name}.png` });

const sidebar = (page: Page) => page.getByRole("navigation", { name: "导航" });
const toggle = (page: Page) => page.getByRole("button", { name: "显示或隐藏侧栏" });
const tabs = (page: Page) => page.getByRole("tab");

test("tabs open, close and change with the keyboard", async ({ page }) => {
  await start(page, folder);
  await expect(tabs(page)).toHaveText(["工作"]);
  await page.keyboard.press("Control+t");
  await expect(tabs(page)).toHaveText(["工作", "Windows (C:)"]);
  await expect(tabs(page).nth(1)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Control+Tab");
  await expect(tabs(page).nth(0)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Control+Shift+Tab");
  await expect(tabs(page).nth(1)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Control+w");
  await expect(tabs(page)).toHaveText(["工作"]);
  await page.keyboard.press("Control+w");
  await expect(tabs(page)).toHaveText(["Windows (C:)"]);
});

test("only pages that exist can be reached", async ({ page }) => {
  await start(page);
  // Without a folder and a home page, the first location opens.
  await expect(page.getByRole("grid")).toBeVisible();
  await expect(tabs(page)).toHaveText(["Windows (C:)"]);
  for (const entry of await sidebar(page).locator("button[class*=entry]").all()) {
    await entry.click();
    await expect(page.getByRole("grid")).toBeVisible();
  }
  await expect(sidebar(page).locator("kbd")).toHaveCount(0);

  await start(page, { state: "no-locations" });
  await expect(page.getByText("未找到可用的位置。")).toBeVisible();
  await picture(page, "frame-no-locations");
});

test("the first page has nothing to go back to", async ({ page }) => {
  await start(page, folder);
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(tabs(page)).toHaveText(["工作"]);
  await sidebar(page).getByRole("button", { name: "Data (D:)" }).click();
  await expect(tabs(page)).toHaveText(["Data (D:)"]);
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(tabs(page)).toHaveText(["工作"]);
});

test("many tabs leave the window buttons free", async ({ page }) => {
  await page.setViewportSize({ width: 1100, height: 760 });
  await start(page, folder);
  for (let i = 0; i < 12; i++) await page.keyboard.press("Control+t");
  await expect(tabs(page)).toHaveCount(13);
  const box = async (name: string) => {
    const found = await page.getByRole("button", { name, exact: true }).boundingBox();
    if (!found) throw new Error(`${name} is not visible`);
    return found;
  };
  const strip = await page.getByRole("tablist").boundingBox();
  const plus = await box("新建标签页");
  expect((strip?.x ?? 0) + (strip?.width ?? 0)).toBeLessThanOrEqual(plus.x);
  expect(plus.x + plus.width).toBeLessThan((await box("最小化")).x);
  await expect(page.locator("[role=tab][aria-selected=true]")).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("Control+Tab");
  await expect(tabs(page).nth(0)).toBeInViewport({ ratio: 1 });
  for (const icon of await page.locator("[role=tab] svg").all()) {
    expect((await icon.boundingBox())?.width).toBeGreaterThanOrEqual(17);
  }
  await picture(page, "frame-many-tabs");
});

test("in a narrow window the sidebar floats and leaves the setting alone", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 1040 });
  await start(page, folder);
  await expect(sidebar(page)).toBeHidden();

  await toggle(page).click();
  await expect(sidebar(page)).toBeVisible();
  await expect(sidebar(page)).toBeInViewport({ ratio: 1 });
  await page.waitForTimeout(250);
  await picture(page, "frame-floating-sidebar");
  await page.keyboard.press("Escape");
  await expect(sidebar(page)).toBeHidden();
  await expect(toggle(page)).toBeFocused();

  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeVisible();
  await page.mouse.click(700, 500);
  await expect(sidebar(page)).toBeHidden();

  await page.keyboard.press("Control+b");
  await sidebar(page).getByRole("button", { name: "Data (D:)" }).click();
  await expect(sidebar(page)).toBeHidden();
  await expect(tabs(page)).toHaveText(["Data (D:)"]);

  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(sidebar(page)).toBeVisible();
  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeHidden();
});

test("a setting that cannot be saved returns and says why", async ({ page }) => {
  const errors: Error[] = [];
  page.on("pageerror", (error) => errors.push(error));
  await start(page, { ...folder, state: "disk-full" });
  await page.keyboard.press("Control+b");
  const notice = page.getByRole("alert");
  await expect(notice).toContainText("设置未能保存");
  await expect(notice).toContainText("磁盘空间不足");
  await expect(sidebar(page)).toBeVisible();
  await page.waitForTimeout(250);
  await picture(page, "frame-notice");
  await notice.getByRole("button", { name: "关闭通知" }).click();
  await expect(notice).toBeHidden();
  expect(errors).toEqual([]);
});
