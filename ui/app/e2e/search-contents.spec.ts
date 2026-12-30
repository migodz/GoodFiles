import { expect, type Page, test } from "@playwright/test";

const start = async (page: Page, extra: Record<string, string> = {}) => {
  const query = { page: "folder", path: "D:\\工作", lang: "zh-CN", now: "2026-12-30T11:00" };
  await page.goto(`/?${new URLSearchParams({ ...query, ...extra })}`);
  await expect(extra.bar === undefined ? page.getByRole("grid") : field(page)).toBeFocused();
};
const field = (page: Page) => page.getByRole("combobox");
const inside = (page: Page) => page.getByRole("combobox", { name: "搜索文件内容" });
const options = (page: Page) => page.getByRole("option");

test("Ctrl Shift F looks inside files and shows the passage and its page", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Control+Shift+F");
  await expect(inside(page)).toBeFocused();
  await page.keyboard.type("纸张");
  await expect(page.getByRole("group", { name: "文件内容匹配" })).toBeVisible();
  await expect(options(page)).toHaveCount(4);
  const first = options(page).first();
  await expect(first).toContainText("项目计划书.docx");
  await expect(first).toContainText("第 4 页");
  await expect(first.locator("mark")).toHaveText(["纸张"]);
  // The match is in sight, however far into the passage it is.
  for (const option of await options(page).all()) {
    const mark = (await option.locator("mark").first().boundingBox()) ?? { x: 0, width: 0 };
    const row = (await option.boundingBox()) ?? { x: 0, width: 0 };
    expect(mark.x + mark.width).toBeLessThan(row.x + row.width - 60);
  }
  // Without pages, the date stands there.
  await expect(options(page).nth(3)).toContainText("11 月 26 日");
});

test("Backspace in the empty field goes back to searching everything", async ({ page }) => {
  await start(page, { bar: "", contents: "" });
  await expect(inside(page)).toBeFocused();
  await page.keyboard.type("x");
  await page.keyboard.press("Backspace");
  await expect(inside(page)).toBeFocused();
  await page.keyboard.press("Backspace");
  await expect(page.getByRole("combobox", { name: "指令栏" })).toBeFocused();
  await page.keyboard.type("xmjh");
  await expect(page.getByRole("group", { name: "拼音匹配" })).toBeVisible();
});

test("a held Backspace empties the field and stops there", async ({ page }) => {
  await start(page, { bar: "ab", contents: "" });
  await page.keyboard.down("Backspace");
  for (let i = 0; i < 4; i++) await page.keyboard.down("Backspace");
  await page.keyboard.up("Backspace");
  await expect(field(page)).toHaveValue("");
  await expect(inside(page)).toBeFocused();
});

test("nothing found by name leads inside the files, with the keyboard or a press", async ({
  page,
}) => {
  await start(page, { bar: "批量供货" });
  const action = page.getByRole("option", { name: "搜索文件内容" });
  await expect(action).toBeVisible();
  await page.keyboard.press("Control+Shift+F");
  await expect(options(page)).toHaveCount(1);
  await expect(options(page)).toContainText("XMJH-2026-014.pdf");
  await expect(field(page)).toHaveValue("批量供货");
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await page.keyboard.type("供应商");
  await action.click();
  await expect(options(page)).toContainText("纸样清单.xlsx");
  await expect(field(page)).toBeFocused();
});

test("chosen by its name, the command starts without a text", async ({ page }) => {
  await start(page, { bar: "ssnr" });
  await expect(options(page).first()).toContainText("搜索文件内容");
  await page.keyboard.press("Enter");
  await expect(inside(page)).toBeFocused();
  await expect(field(page)).toHaveValue("");
});

test("conditions also apply to what is inside files", async ({ page }) => {
  await start(page, { bar: "纸张", contents: "", within: "D:\\工作\\秋季画册项目" });
  await expect(options(page)).toHaveCount(1);
  await page.keyboard.press("Control+a");
  await page.keyboard.type("供应商");
  await expect(page.getByText("搜索范围为“秋季画册项目”及其子文件夹。")).toBeVisible();
  // Already inside files, only the scope can be wider.
  await expect(options(page)).toHaveText([/搜索全部位置/]);
});
