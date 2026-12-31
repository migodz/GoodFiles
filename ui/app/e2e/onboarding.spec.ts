import { expect, type Page, test } from "@playwright/test";

const start = (page: Page, query: Record<string, string> = {}) => {
  const all = { page: "folder", path: "D:\\工作", now: "2026-12-30T11:00", onboarding: "1" };
  return page.goto(`/?${new URLSearchParams({ ...all, ...query })}`);
};
/** The main window is there already, behind it. */
const cover = (page: Page) => page.locator("dialog:modal");
const heading = (page: Page) => cover(page).getByRole("heading", { level: 1 });
const button = (page: Page, name: string) => cover(page).getByRole("button", { name, exact: true });
const toggle = (page: Page, name: string) => cover(page).getByRole("switch", { name });
const next = (page: Page) => button(page, "继续").click();
const done = (page: Page) => expect(page.locator("#onboarding-title")).toHaveCount(0);

/** What the settings say about Windows. */
async function defaultManager(page: Page) {
  await page.keyboard.press("Control+,");
  return page.getByRole("switch", { name: "设为默认文件管理器" });
}

test.use({ locale: "zh-CN", colorScheme: "light" });

test("the keyboard is enough, from the first step to the files", async ({ page }) => {
  await start(page);
  await expect(heading(page)).toHaveText("选择界面外观");
  await expect(page.getByRole("dialog", { name: "选择界面外观" })).toBeVisible();
  await expect(page.getByRole("img", { name: "第 1 步，共 3 步" })).toBeVisible();
  await expect(page.getByRole("radio", { name: "跟随系统" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("combobox", { name: "语言" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(button(page, "跳过")).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(button(page, "继续")).toBeFocused();
  await page.keyboard.press("Enter");

  await expect(heading(page)).toHaveText("选择需要索引的位置");
  await expect(toggle(page, "Windows (C:)")).toBeFocused();
  await expect(toggle(page, "Windows (C:)")).toHaveAccessibleDescription("预计 1 分钟");
  await page.keyboard.press("Space");
  await expect(toggle(page, "Windows (C:)")).not.toBeChecked();
  await page.keyboard.press("Shift+Tab");
  await expect(button(page, "关闭")).toBeFocused();
  for (let i = 0; i < 7; i++) await page.keyboard.press("Tab");
  await expect(button(page, "上一步")).toBeFocused();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");

  await expect(heading(page)).toHaveText("选择 AI 功能的使用方式");
  await expect(page.getByRole("radio", { name: "暂不使用" })).toBeFocused();
  await expect(button(page, "跳过")).toHaveCount(0);
  await page.keyboard.press("ArrowLeft");
  await expect(page.getByRole("radio", { name: "使用云端模型" })).toBeChecked();
  await page.keyboard.press("ArrowRight");
  // On a choice, Enter presses the main button.
  await page.keyboard.press("Enter");
  await done(page);
  await expect(page.locator("[data-page-focus]")).toBeFocused();
});

test("going back keeps what was chosen", async ({ page }) => {
  await start(page, { onboarding: "2" });
  await toggle(page, "Studio NAS").click();
  await toggle(page, "导入“快速访问”中的文件夹").click();
  await next(page);
  await button(page, "上一步").click();
  await expect(toggle(page, "Studio NAS")).toBeChecked();
  await expect(toggle(page, "导入“快速访问”中的文件夹")).not.toBeChecked();
  await expect(toggle(page, "设为默认")).not.toBeChecked();
});

test("a held Enter goes one step further, not through all of them", async ({ page }) => {
  await start(page);
  await expect(page.getByRole("radio", { name: "跟随系统" })).toBeFocused();
  for (let i = 0; i < 5; i++) await page.keyboard.down("Enter");
  await expect(heading(page)).toHaveText("选择需要索引的位置");
  await expect(toggle(page, "Windows (C:)")).toBeChecked();
});

test("theme and language change at once, in place", async ({ page }) => {
  await start(page);
  await page.getByRole("radio", { name: "深色" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect(page.getByRole("radio", { name: "深色" })).toBeFocused();
  const language = cover(page).getByRole("combobox");
  await expect(language).toHaveText("跟随系统");
  await language.click();
  await page.getByRole("option", { name: "English" }).click();
  await expect(heading(page)).toHaveText("Choose an appearance");
  await expect(language).toBeFocused();
  await expect(language).toHaveText("English");
  // It ends here without having been finished, and starts again with what was chosen.
  await page.reload();
  await expect(heading(page)).toHaveText("Choose an appearance");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
});

test("the default file manager changes only after the last step", async ({ page }) => {
  await start(page, { onboarding: "2" });
  await toggle(page, "设为默认").click();
  await next(page);
  await button(page, "开始使用").click();
  await done(page);
  await expect(await defaultManager(page)).toBeChecked();
});

for (const [name, leave] of Object.entries({
  "the button to skip": (page: Page) => button(page, "跳过").click(),
  "the button to close the window": (page: Page) => button(page, "关闭").click(),
  "Alt F4": (page: Page) => page.keyboard.press("Alt+F4"),
})) {
  test(`${name} leaves Windows alone, and it does not come back`, async ({ page }) => {
    await start(page, { onboarding: "2" });
    await toggle(page, "设为默认").click();
    await leave(page);
    await done(page);
    await page.reload();
    await expect(page.locator("#folder-row-0")).toBeVisible();
    await done(page);
    await expect(await defaultManager(page)).not.toBeChecked();
  });
}

test("Esc does not leave", async ({ page }) => {
  await start(page);
  await expect(heading(page)).toBeVisible();
  for (let i = 0; i < 3; i++) await page.keyboard.press("Escape");
  await page.waitForTimeout(200);
  await expect(heading(page)).toBeVisible();
});

test("a later start neither shows nor reads it", async ({ page }) => {
  const read: string[] = [];
  page.on("request", (request) => read.push(new URL(request.url()).pathname));
  await page.addInitScript(() => {
    new MutationObserver(() => {
      if (document.querySelector("dialog")) Object.assign(window, { appeared: true });
    }).observe(document, { childList: true, subtree: true });
  });
  await start(page, { onboarding: "0" });
  await expect(page.locator("#folder-row-0")).toBeVisible();
  await page.waitForLoadState("networkidle");
  expect(await page.evaluate(() => "appeared" in window)).toBe(false);
  expect(read.filter((path) => path.includes("steps"))).toEqual([]);
  // The name is right.
  await start(page);
  await expect(heading(page)).toBeVisible();
  expect(read.some((path) => path.includes("steps"))).toBe(true);
});

test("the main window does not show up before it", async ({ page }) => {
  let arrive = () => {};
  const waiting = new Promise<void>((resolve) => {
    arrive = resolve;
  });
  await page.route(/steps-.*\.js/, async (route) => {
    await waiting;
    await route.continue();
  });
  await start(page);
  await page.locator("#folder-row-0").waitFor({ state: "attached" });
  const top = () =>
    page.evaluate(() => document.elementFromPoint(300, 300)?.closest("dialog")?.matches(":modal"));
  expect(await top()).toBe(true);
  arrive();
  await expect(heading(page)).toBeVisible();
});

test("when its pages cannot be read, the main window opens and says so", async ({ page }) => {
  await page.route(/steps-.*\.js/, (route) => route.abort());
  await start(page);
  await expect(page.getByRole("alert")).toBeVisible();
  await expect(page.locator("dialog")).toHaveCount(0);
});

test("what cannot be read says why, can be read again and does not stop anyone", async ({
  page,
}) => {
  await start(page, { onboarding: "2", state: "locations-fail" });
  await expect(cover(page).getByRole("status")).toContainText("发生内部错误");
  await button(page, "重试").click();
  await expect(toggle(page, "Windows (C:)")).toBeChecked();
  await start(page, { onboarding: "2", state: "quick-access-fails" });
  await expect(page.getByText("发生内部错误")).toBeVisible();
  await button(page, "重试").click();
  await expect(toggle(page, "导入“快速访问”中的文件夹")).toBeChecked();
});

test("without the host behind it, everything can still be left", async ({ page }) => {
  await start(page, { onboarding: "3", state: "host-missing" });
  const local = page.getByRole("radio", { name: "使用本地模型" });
  await expect(local).toHaveAccessibleDescription(/该功能当前不可用/);
  await local.click({ force: true });
  await expect(page.getByRole("radio", { name: "暂不使用" })).toBeChecked();
  await button(page, "开始使用").click();
  await done(page);
  const notices = page.getByRole("alert");
  await expect(notices).toHaveCount(2);
  await expect(notices.first()).toContainText("该功能当前不可用");
  await expect(notices.first().getByRole("button", { name: "重试" })).toBeVisible();
});

test("without folders in Quick access, their row is left out", async ({ page }) => {
  await start(page, { onboarding: "2", state: "no-quick-access" });
  await expect(toggle(page, "设为默认")).toBeVisible();
  await expect(page.getByRole("switch")).toHaveCount(4);
});

test("more than three locations scroll in their list", async ({ page }) => {
  await start(page, { onboarding: "2" });
  const manager = toggle(page, "设为默认");
  const before = await manager.boundingBox();
  await start(page, { onboarding: "2", state: "many-locations" });
  await expect(toggle(page, "归档 (E:)")).toBeChecked();
  expect(await manager.boundingBox()).toEqual(before);
  // Neither the memory card nor what is not connected.
  await expect(cover(page).getByRole("switch")).toHaveCount(7);
  const last = toggle(page, "个人 NAS");
  await expect(last).not.toBeInViewport();
  await last.focus();
  await expect(last).toBeInViewport({ ratio: 1 });
});

test("steps slide, but not with reduced motion", async ({ page }) => {
  await page.addInitScript(() => {
    const { animate } = Element.prototype;
    Element.prototype.animate = function (...values) {
      if (this.matches("dialog:modal *")) document.body.dataset.moved = "";
      return animate.apply(this, values);
    };
  });
  await start(page);
  await next(page);
  await expect(heading(page)).toHaveText("选择需要索引的位置");
  await expect(page.locator("body[data-moved]")).toHaveCount(1);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await start(page);
  await next(page);
  await expect(heading(page)).toHaveText("选择需要索引的位置");
  await expect(page.locator("body[data-moved]")).toHaveCount(0);
});

for (const [width, height] of [
  [1440, 900],
  [800, 560],
  [853, 480],
] as const) {
  test(`every control can be reached at ${width} × ${height}`, async ({ page }) => {
    test.setTimeout(30_000);
    await page.setViewportSize({ width, height });
    for (const lang of ["zh-CN", "en"]) {
      for (const step of ["1", "2", "3"]) {
        await start(page, { onboarding: step, lang });
        await expect(heading(page)).toBeVisible();
        const controls = cover(page).locator(":is(input, button):not([aria-disabled])");
        for (const control of await controls.all()) {
          await control.focus();
          await expect(control).toBeInViewport({ ratio: 0.9 });
        }
        const wide = await cover(page)
          .locator("[data-scroll-area]")
          .evaluateAll((areas) => areas.some((each) => each.scrollWidth > each.clientWidth));
        expect(wide).toBe(false);
      }
    }
  });
}
