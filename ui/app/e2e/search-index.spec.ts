import { expect, type Page, test } from "@playwright/test";

const start = async (page: Page, extra: Record<string, string>) => {
  const query = { page: "folder", path: "D:\\工作", lang: "zh-CN", now: "2026-12-30T11:00" };
  await page.goto(`/?${new URLSearchParams({ ...query, ...extra })}`);
  await expect(field(page)).toBeFocused();
};
const bar = (page: Page) => page.getByRole("dialog", { name: "指令栏" });
const field = (page: Page) => page.getByRole("combobox");
const options = (page: Page) => page.getByRole("option");
/** What is seen, and not what is only read out. */
const seen = (page: Page, text: string) => bar(page).locator("strong, p, span").getByText(text);

test("a paused index is said above the results, and goes on with the keyboard", async ({
  page,
}) => {
  await start(page, { bar: "xmjh", state: "index-paused" });
  const banner = bar(page).locator("strong", { hasText: "索引已暂停，搜索结果可能不完整。" });
  await expect(banner).toBeVisible();
  await expect(options(page)).toHaveCount(8);
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "继续索引" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(banner).toHaveCount(0);
  await expect(field(page)).toBeFocused();
  await expect(options(page)).toHaveCount(8);
});

test("rebuilding asks first, and says when it is done", async ({ page }) => {
  await start(page, { bar: "xmjh", state: "index-failed" });
  const rebuild = bar(page).getByRole("button", { name: "重建索引" });
  await rebuild.click();
  const question = page.getByRole("dialog", { name: "重建索引？" });
  await expect(question).toBeVisible();
  // What is behind it does not get its keys.
  await page.keyboard.press("Control+Shift+F");
  await page.keyboard.press("Escape");
  await expect(question).toBeHidden();
  await expect(bar(page)).toBeVisible();
  await expect(field(page)).toHaveValue("xmjh");
  await expect(field(page)).toHaveAccessibleName("指令栏");
  await rebuild.click();
  await question.getByRole("button", { name: "重建索引" }).click();
  await expect(question).toBeHidden();
  await expect(
    bar(page).locator("strong", { hasText: "正在重建索引，已完成 62%。搜索结果可能不是最新。" }),
  ).toBeVisible();
  await expect(options(page)).toHaveCount(8);
  await expect(page.getByText("索引已重建")).toBeVisible();
  await expect(bar(page).locator("strong", { hasText: "索引" })).toHaveCount(0);
});

test("a folder outside the index can be added to it", async ({ page }) => {
  await start(page, { bar: "s", within: "\\\\nas\\studio" });
  const banner = bar(page).locator("strong", {
    hasText: "“Studio NAS”未编入索引，搜索所需时间会增加。",
  });
  await expect(banner).toBeVisible();
  await page.getByRole("button", { name: "编入索引" }).click();
  await expect(banner).toHaveCount(0);
  await expect(field(page)).toBeFocused();
});

test("folders that could not be read are counted at the end", async ({ page }) => {
  await start(page, { bar: "s", within: "\\\\nas\\studio", state: "skipped" });
  await expect(bar(page).locator("strong", { hasText: "未编入索引" })).toBeVisible();
  await expect(
    bar(page).locator("strong", { hasText: "3 个文件夹无法读取，结果可能不完整。" }),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: "编入索引" })).toHaveCount(0);
});

test("nothing found says what is wrong with the index, and offers the remedy first", async ({
  page,
}) => {
  await start(page, { bar: "htzx", state: "index-paused" });
  await expect(seen(page, "索引已暂停，搜索结果可能不完整。").first()).toBeVisible();
  await expect(options(page)).toHaveText([/^继续索引$/, /^搜索文件内容/]);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(options(page)).toHaveText([/^搜索文件内容/]);
  await expect(bar(page).getByText("搜索范围为全部位置。")).toBeVisible();
});

test("without the index, nothing found still says where was searched", async ({ page }) => {
  await start(page, { bar: "htzx", within: "\\\\nas\\studio" });
  await expect(bar(page).getByText("搜索范围为“Studio NAS”及其子文件夹。")).toBeVisible();
  await expect(options(page)).toHaveText([/搜索全部位置/, /搜索文件内容/]);
});

test("conditions that are not understood are named once typing has stopped", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  const said = bar(page).locator("footer").getByText("未生效的条件：日期:近期、大小:较大");
  await expect(options(page)).toHaveCount(8);
  await page.clock.install();
  await page.clock.pauseAt(Date.now() + 60_000);
  await page.keyboard.type(" 日期:近期 大小:较大");
  await expect(options(page)).toHaveCount(8);
  await page.clock.runFor(499);
  await expect(said).toHaveCount(0);
  await page.clock.runFor(1);
  await expect(said).toBeVisible();
  // As soon as one is gone, so is what was said about it.
  await page.keyboard.press("Control+a");
  await page.keyboard.type("xmjh");
  await expect(said).toHaveCount(0);
  await page.clock.runFor(1000);
  await expect(said).toHaveCount(0);
});

test("what was said about conditions does not come back while a search is slow", async ({
  page,
}) => {
  await start(page, { bar: "xmjh 日期:近期", state: "search-slow" });
  const said = bar(page).locator("footer").getByText("未生效的条件：日期:近期");
  await expect(said).toBeVisible();
  await page.keyboard.press("Control+a");
  await page.keyboard.type("xmjh");
  await page.waitForTimeout(750);
  // At once, as it goes with the next results anyway.
  expect(await bar(page).locator("footer").getByText("正在搜索").count()).toBeGreaterThan(0);
  expect(await said.count()).toBe(0);
});

test("one condition is named in full in the smallest window", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 560 });
  await start(page, { bar: "xmjh date:soon size:large", lang: "en" });
  const footer = page.locator("footer");
  const said = footer.getByText("Conditions not applied: date:soon and size:large");
  await expect(said).toBeVisible();
  expect(await said.evaluate((text) => text.scrollWidth <= text.clientWidth)).toBe(true);
  await expect(footer.getByText("Open", { exact: true })).toBeInViewport({ ratio: 1 });
});

for (const size of [
  { width: 800, height: 560 },
  { width: 1440, height: 900 },
]) {
  test(`many conditions leave the footer on one line: ${size.width}`, async ({ page }) => {
    await page.setViewportSize(size);
    await start(page, {
      bar: "xmjh 日期:近期 大小:较大 color:verylongvaluethatdoesnotfit 标签:没有这个标签",
    });
    const footer = bar(page).locator("footer");
    await expect(footer.getByText("未生效的条件")).toBeVisible();
    const count = await footer.getByText("8 项结果", { exact: true }).boundingBox();
    expect(count?.height).toBeLessThan(24);
    await expect(footer.getByText("打开", { exact: true })).toBeInViewport();
  });
}

test("the field gets the keyboard when a notice goes with its button", async ({ page }) => {
  await start(page, { bar: "s", within: "\\\\nas\\studio", state: "skipped" });
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "编入索引" })).toBeFocused();
  await expect(bar(page).locator("strong", { hasText: "无法读取" })).toBeVisible();
  await expect(field(page)).toBeFocused();
});

test("the field gets the keyboard when nothing is found after all", async ({ page }) => {
  await start(page, { bar: "htzx", within: "\\\\nas\\studio" });
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "编入索引" })).toBeFocused();
  await expect(bar(page).getByText("搜索范围为“Studio NAS”及其子文件夹。")).toBeVisible();
  await expect(field(page)).toBeFocused();
});

test("a press just after a notice has moved the rows chooses nothing", async ({ page }) => {
  await start(page, { bar: "xmjh", state: "index-paused" });
  await expect(options(page)).toHaveCount(8);
  await page.clock.install();
  await page.clock.pauseAt(Date.now() + 60_000);
  await page.getByRole("button", { name: "继续索引" }).click();
  await expect(bar(page).locator("strong", { hasText: "索引已暂停" })).toHaveCount(0);
  await page.clock.runFor(400);
  await options(page).nth(1).click();
  await expect(bar(page)).toBeVisible();
  await page.clock.runFor(200);
  await options(page).nth(1).click();
  await expect(bar(page)).toBeHidden();
});

test("the first results can be chosen at once, also below a notice", async ({ page }) => {
  await start(page, { bar: "", state: "index-paused" });
  await page.clock.install();
  await page.clock.pauseAt(Date.now() + 60_000);
  await page.keyboard.type("xmjh");
  await expect(bar(page).locator("strong", { hasText: "索引已暂停" })).toBeVisible();
  await expect(options(page)).toHaveCount(8);
  await options(page).nth(1).click();
  await expect(bar(page)).toBeHidden();
});

test("a search that failed is tried again with Enter", async ({ page }) => {
  await start(page, { bar: "xmjh", state: "search-fails" });
  await expect(bar(page).locator("footer").getByText("重试", { exact: true })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(options(page)).toHaveCount(8);
  await expect(field(page)).toBeFocused();
});
