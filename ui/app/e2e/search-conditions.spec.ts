import { expect, type Page, test } from "@playwright/test";

const start = async (page: Page, extra: Record<string, string> = {}) => {
  const query = { page: "folder", path: "D:\\工作", lang: "zh-CN", now: "2026-12-30T11:00" };
  await page.goto(`/?${new URLSearchParams({ ...query, bar: "", ...extra })}`);
  await expect(field(page)).toBeFocused();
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
  await expect(chip(page, "全部位置")).toBeFocused();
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
  await expect(chip(page, "全部位置")).toBeFocused();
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
  await images.click({ position: { x: width - 12, y: 14 } });
  await menuGone(page);
  await expect(chip(page, "类型")).toHaveAttribute("aria-pressed", "false");
  await expect(options(page)).toHaveCount(8);
  await expect(field(page)).toBeFocused();
});

test("the scope is a location, the folder behind or any other folder", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await chip(page, "全部位置").click();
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
  await expect(chip(page, "修改日期：8 月 1 日至 8 月 31 日")).toBeFocused();
  await expect(options(page)).toHaveCount(1);
  await expect(options(page)).toContainText("新媒介画册.pdf");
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
  await expect(chip(page, "全部位置")).toBeVisible();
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
  await expect(page.getByRole("group", { name: "转到" })).toHaveCount(0);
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
