import { expect, type Locator, type Page, test } from "@playwright/test";

const start = async (page: Page, extra: Record<string, string> = {}) => {
  const query = { page: "folder", path: "D:\\工作", lang: "zh-CN", now: "2026-12-30T11:00" };
  await page.goto(`/?${new URLSearchParams({ ...query, bar: "", ...extra })}`);
  await expect(field(page)).toBeFocused();
  // Until all of the bar is there, only letters are taken; nobody is as fast as a test.
  await expect(page.getByRole("contentinfo")).toBeVisible();
};
const field = (page: Page) => page.getByRole("combobox");
const row = (page: Page) => page.getByRole("toolbar", { name: "筛选条件" });
const chip = (page: Page, name: string) => row(page).getByRole("button", { name });
const options = (page: Page) => page.getByRole("option");
const menuItem = (page: Page, name: string) => page.getByRole("menu").getByText(name);
const menuGone = (page: Page) => expect(page.getByRole("menu")).toHaveCount(0);

test("all conditions can be set and removed with the keyboard", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Tab");
  await expect(chip(page, "范围：全部位置")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(chip(page, "类型")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menu", { name: "类型" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  // Several can be chosen: the menu stays.
  await page.keyboard.press("Space");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Space");
  await page.keyboard.press("Escape");
  await expect(chip(page, "类型：文档及另外 1 项")).toBeFocused();
  await expect(page.getByRole("listbox").getByRole("group")).toHaveCount(1);
  await expect(page.getByRole("group", { name: "文件" })).toBeVisible();
  await page.keyboard.press("Delete");
  await expect(chip(page, "类型")).toBeFocused();
  await expect(page.getByRole("group", { name: "最近打开" })).toBeVisible();

  // There is one stop for all of them, which stays where it was.
  await page.keyboard.press("Shift+Tab");
  await expect(field(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(chip(page, "类型")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await expect(chip(page, "标签：待审核")).toBeFocused();
  await expect(options(page)).toHaveCount(1);
  await expect(options(page)).toContainText("项目计划书.docx");
});

test("the arrow keys go around the conditions", async ({ page }) => {
  await start(page);
  await expect(chip(page, "标签")).toBeVisible();
  await page.keyboard.press("Tab");
  await page.keyboard.press("ArrowLeft");
  await expect(chip(page, "标签")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(chip(page, "范围：全部位置")).toBeFocused();
});

test("whoever goes on typing types in the field", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Tab");
  await page.keyboard.type("xmjh");
  await expect(field(page)).toHaveValue("xmjh");
  await expect(options(page).first()).toContainText("项目计划书.docx");
});

test("with a press, the menu opens, and the cross removes the condition", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await expect(options(page)).toHaveCount(8);
  await chip(page, "类型").click();
  await menuItem(page, "图片").click();
  await menuItem(page, "文档").click();
  await page.keyboard.press("Escape");
  await expect(field(page)).toBeFocused();
  await menuGone(page);
  const types = chip(page, "类型：文档及另外 1 项");
  // Not on the cross: the choice can be changed.
  await types.click({ position: { x: 20, y: 14 } });
  await menuItem(page, "文档").click();
  await page.keyboard.press("Escape");
  await menuGone(page);
  const images = chip(page, "类型：图片");
  await expect(images).toBeVisible();
  const { width } = (await images.boundingBox()) ?? { width: 0 };
  await images.hover({ position: { x: width - 2, y: 14 }, force: true });
  await expect(page.getByText("移除条件", { exact: true })).toBeVisible();
  await page.mouse.down();
  await page.mouse.up();
  await menuGone(page);
  await expect(chip(page, "类型")).toHaveAttribute("aria-pressed", "false");
  await expect(options(page)).toHaveCount(8);
  await expect(field(page)).toBeFocused();
});

test("the scope is a location, the folder behind or any other folder", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await chip(page, "范围：全部位置").click();
  const entries = page.getByRole("menuitemradio");
  await expect(entries).toHaveText(["全部位置", "工作", "Windows (C:)", "Data (D:)", "Studio NAS"]);
  await entries.nth(1).click();
  await expect(chip(page, "范围：工作")).toBeVisible();
  await expect(options(page).filter({ hasText: "厦门集美海湾" })).toHaveCount(0);
  await menuGone(page);
  await chip(page, "范围：工作").click({ position: { x: 20, y: 14 } });
  await menuItem(page, "选择文件夹…").click();
  await expect(chip(page, "范围：2026")).toBeVisible();
  await expect(options(page).first()).toContainText("厦门集美海湾");
});

test("days can be chosen, and an end before the start is not used", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await page.keyboard.press("Tab");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  const from = page.getByLabel("开始日期");
  await expect(from).toBeFocused();
  await from.fill("2026-08-01");
  await page.getByLabel("结束日期").fill("2026-07-01");
  await expect(page.getByRole("alert")).toHaveText("结束日期不能早于开始日期。");
  await expect(chip(page, "修改日期")).toHaveAttribute("aria-pressed", "false");
  await page.getByLabel("结束日期").fill("2026-08-31");
  await page.keyboard.press("Enter");
  await expect(chip(page, "修改日期：8 月 1 日 至 8 月 31 日")).toBeFocused();
  await expect(options(page)).toHaveCount(1);
  await expect(options(page)).toContainText("新媒介画册.pdf");
});

const setDays = async (page: Page, from: string, to: string) => {
  await chip(page, "修改日期").click({ position: { x: 20, y: 14 } });
  await menuItem(page, "自定义…").click();
  await page.getByLabel("开始日期").fill(from);
  await page.getByLabel("结束日期").fill(to);
};

test("days in different years both say theirs, and can be cleared", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await setDays(page, "2025-08-01", "2026-08-31");
  await expect(chip(page, "修改日期：2025 年 8 月 1 日 至 2026 年 8 月 31 日")).toBeVisible();
  await page.getByRole("button", { name: "清除", exact: true }).click();
  await expect(page.getByLabel("开始日期")).toHaveValue("");
  await expect(chip(page, "修改日期")).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press("Escape");
  await setDays(page, "2027-01-05", "");
  await expect(chip(page, "修改日期：2027 年 1 月 5 日起")).toBeVisible();
});

test("after a press on the cross, the field has the keyboard", async ({ page }) => {
  await start(page, { bar: "xmjh", within: "D:\\工作", state: "search-fails" });
  await expect(page.getByRole("button", { name: "重试" })).toBeVisible();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "重试" })).toBeFocused();
  const width = (await chip(page, "范围：工作").boundingBox())?.width ?? 0;
  await chip(page, "范围：工作").click({ position: { x: width - 8, y: 14 }, force: true });
  await expect(options(page)).toHaveCount(8);
  await expect(field(page)).toBeFocused();
});

test("Esc closes only the menu or the days", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await chip(page, "修改日期").click();
  await page.keyboard.press("Escape");
  await menuGone(page);
  await chip(page, "修改日期").click();
  await menuItem(page, "自定义…").click();
  await expect(page.getByLabel("开始日期")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByLabel("开始日期")).toHaveCount(0);
  await expect(field(page)).toBeFocused();
  await expect(field(page)).toHaveValue("xmjh");
});

test("nothing found in a folder leads to all locations", async ({ page }) => {
  await start(page, { bar: "xiamen", within: "D:\\工作\\秋季画册项目" });
  await expect(page.getByText("搜索范围为“秋季画册项目”及其子文件夹。")).toBeVisible();
  const all = page.getByRole("option", { name: "搜索全部位置" });
  await expect(all).toHaveAttribute("aria-selected", "false");
  await page.keyboard.press("ArrowDown");
  await expect(all).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Control+Enter");
  await expect(chip(page, "范围：全部位置")).toBeVisible();
  await expect(options(page).first()).toContainText("厦门");
  await expect(field(page)).toHaveValue("xiamen");
});

test("conditions stay when the text is cleared, and go when the bar closes", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await chip(page, "修改日期").click();
  await menuItem(page, "过去 30 天").click();
  await expect(options(page)).toHaveCount(2);
  await page.keyboard.press("Escape");
  await expect(field(page)).toHaveValue("");
  await expect(chip(page, "修改日期：过去 30 天")).toBeVisible();
  // Files that meet it, without commands.
  await expect(page.getByRole("listbox").getByRole("group")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+k");
  await expect(chip(page, "修改日期")).toHaveAttribute("aria-pressed", "false");
});

test("the current folder can be searched with a command", async ({ page }) => {
  await start(page, { bar: "dqwjj" });
  await expect(options(page).first()).toContainText("在当前文件夹中搜索");
  await page.keyboard.press("Enter");
  await expect(chip(page, "范围：工作")).toBeVisible();
  await expect(field(page)).toBeFocused();
});

test("a date is used while it is typed, and completed when it is left", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  for (const key of ["Tab", "ArrowRight", "ArrowRight", "Enter", "End", "Enter"]) {
    await page.keyboard.press(key);
  }
  const [from, to] = [page.getByLabel("开始日期"), page.getByLabel("结束日期")];
  await expect(from).toBeFocused();
  await expect(from).toHaveAttribute("placeholder", "2026/1/31");
  await page.keyboard.type("20260801");
  await expect(chip(page, "修改日期：8 月 1 日至今")).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(from).toHaveValue("2026/8/1");
  await expect(to).toBeFocused();
  await page.keyboard.type("8-31");
  await page.keyboard.press("Enter");
  await expect(to).toHaveCount(0);
  await expect(chip(page, "修改日期：8 月 1 日 至 8 月 31 日")).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await expect(to).toHaveValue("2026/8/31");
});

test("what is no date is said once the field is left", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await setDays(page, "2026/2/30", "");
  await expect(page.getByRole("alert")).toHaveText("请输入有效的日期。");
  const from = page.getByLabel("开始日期");
  await expect(from).toHaveAttribute("aria-invalid", "true");
  await expect(page.getByRole("button", { name: "完成" })).toHaveAttribute("aria-disabled", "true");
  await from.fill("2026/2/28");
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(chip(page, "修改日期：2 月 28 日至今")).toBeVisible();
});

/** As a hand does it: the button goes up where it went down. */
const press = async (page: Page, target: Locator, x?: number) => {
  const box = await target.boundingBox();
  if (!box) throw new Error("not drawn");
  await page.mouse.move(box.x + (x ?? box.width / 2), box.y + box.height / 2);
  await page.mouse.down();
  await page.waitForTimeout(80);
  await page.mouse.up();
};

test("one press is enough while a date is not finished", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  const from = page.getByLabel("开始日期");
  await setDays(page, "", "");
  await from.fill("abc");
  await press(page, page.getByRole("button", { name: "清除", exact: true }));
  await expect(from).toHaveValue("");

  await from.fill("abc");
  await from.press("Tab");
  await expect(page.getByRole("alert")).toBeVisible();
  await from.fill("8/1");
  // It can be a day now, although it is not yet known in which year.
  await expect(page.getByRole("alert")).toHaveCount(0);
  await press(page, page.getByRole("button", { name: "完成" }));
  await expect(from).toHaveCount(0);
  await expect(chip(page, "修改日期：8 月 1 日至今")).toBeVisible();

  await setDays(page, "2026/8/1", "8/31");
  const width = (await chip(page, "修改日期：").boundingBox())?.width ?? 0;
  await press(page, chip(page, "修改日期："), width - 8);
  await expect(chip(page, "修改日期")).toHaveAttribute("aria-pressed", "false");
  await expect(from).toHaveCount(0);
  await expect(field(page)).toBeFocused();
});

test("an end without a year follows the start, and the days are replaced by typing", async ({
  page,
}) => {
  await start(page, { bar: "xmjh" });
  await setDays(page, "12-20", "1-5");
  await page.keyboard.press("Enter");
  const set = chip(page, "修改日期：2026 年 12 月 20 日 至 2027 年 1 月 5 日");
  await expect(set).toBeVisible();
  await expect(field(page)).toBeFocused();
  for (const key of ["Tab", "Enter", "End", "Enter"]) await page.keyboard.press(key);
  await expect(page.getByLabel("开始日期")).toBeFocused();
  await page.keyboard.type("20261221");
  await expect(chip(page, "修改日期：2026 年 12 月 21 日 至 2027 年 1 月 5 日")).toBeVisible();
});

test("days in the wrong order stay open to be corrected", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await chip(page, "修改日期").click();
  await menuItem(page, "自定义…").click();
  await page.getByLabel("开始日期").fill("2026-08-10");
  const to = page.getByLabel("结束日期");
  await to.fill("2026-07-01");
  await page.keyboard.press("Enter");
  await expect(to).toBeFocused();
  await expect(to).toHaveAttribute("aria-invalid", "true");
  const done = page.getByRole("button", { name: "完成" });
  // It says why it is not available, and keeps the days open.
  await done.click({ force: true });
  await expect(done).toHaveAttribute("aria-disabled", "true");
  await done.press("Enter");
  await expect(to).toBeVisible();
  await to.fill("2026-08-20");
  await done.click();
  await expect(to).toHaveCount(0);
  await expect(chip(page, "修改日期：8 月 10 日 至 8 月 20 日")).toBeVisible();
});

for (const lang of ["zh-CN", "en"]) {
  test(`all conditions fit into the smallest window: ${lang}`, async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 560 });
    const within = "D:\\工作\\秋季画册项目的全部参考资料与往来文件";
    await start(page, { bar: "xmjh", lang, within });
    const button = (id: string) => page.locator(`[data-condition='${id}']`);
    for (const id of ["types", "tags"]) {
      await button(id).focus();
      for (const key of ["Enter", "Space", "ArrowDown", "Space", "Escape"]) {
        await page.keyboard.press(key);
      }
      await expect(page.getByRole("menu")).toHaveCount(0);
    }
    await button("modified").focus();
    for (const key of ["Enter", "End", "Enter"]) await page.keyboard.press(key);
    await page.getByLabel(/开始日期|Start date/).fill("2024-11-22");
    await page.getByLabel(/结束日期|End date/).fill("2025-12-28");
    await page.keyboard.press("Escape");
    const box = await page.getByRole("toolbar").boundingBox();
    const last = await button("tags").boundingBox();
    if (!box || !last) throw new Error("not drawn");
    expect(last.x + last.width).toBeLessThanOrEqual(box.x + box.width - 20);
    // What is cut off can be read in full, also with the keyboard.
    await button("types").focus();
    await page.keyboard.press("ArrowRight");
    await expect(button("modified")).toBeFocused();
    await expect(page.locator("[class*=tooltip]:popover-open")).toContainText("2025");
  });
}

test("long days are shown in full when there is room", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await chip(page, "修改日期").click();
  await menuItem(page, "自定义…").click();
  await page.getByLabel("开始日期").fill("2024-11-22");
  await page.getByLabel("结束日期").fill("2025-12-28");
  const text = chip(page, "修改日期：2024 年 11 月 22 日 至 2025 年 12 月 28 日").locator("span");
  expect(await text.evaluate((each) => each.scrollWidth <= each.clientWidth)).toBe(true);
});

test("Backspace on a condition edits the text and runs nothing", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await page.keyboard.press("Tab");
  await page.keyboard.press("Backspace");
  await expect(field(page)).toBeFocused();
  await expect(field(page)).toHaveValue("xmj");
});

test("Delete on a condition that is not set changes nothing", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await expect(options(page)).toHaveCount(8);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Delete");
  await expect(options(page).nth(2)).toHaveAttribute("aria-selected", "true");
});

test("the footer says what the keys do on a condition", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await expect(options(page)).toHaveCount(8);
  const footer = page.getByRole("dialog").locator("footer");
  await page.keyboard.press("Tab");
  await expect(footer).toContainText("更改");
  await expect(footer).not.toContainText("移除");
  await page.keyboard.press("Enter");
  await expect(footer).toContainText("关闭");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(footer).toContainText("移除");
  // Back to the results, and so to the field: Enter means the result again.
  await page.keyboard.press("ArrowUp");
  await expect(field(page)).toBeFocused();
  await expect(footer).toContainText("打开");
});

test("a press elsewhere only closes the menu", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await expect(options(page)).toHaveCount(8);
  const presses = [() => page.mouse.click(10, 500), () => options(page).nth(5).click()];
  for (const press of presses) {
    await chip(page, "类型").click();
    await expect(page.getByRole("menu")).toBeVisible();
    await press();
    await menuGone(page);
    await expect(field(page)).toBeFocused();
  }
  // One that was closed already, and still fades out, does not take the press.
  await chip(page, "类型").click();
  await expect(page.getByRole("menu")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.mouse.click(10, 500);
  await expect(page.getByRole("dialog")).toBeHidden();
});
