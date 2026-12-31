import { expect, type Page, test } from "@playwright/test";

const start = async (page: Page, extra: Record<string, string> = {}) => {
  const query = { page: "folder", path: "D:\\工作", lang: "zh-CN", now: "2026-12-30T11:00" };
  await page.goto(`/?${new URLSearchParams({ ...query, ...extra })}`);
  if (extra.bar === undefined) return expect(page.getByRole("grid")).toBeFocused();
  await expect(field(page)).toBeFocused();
  // Until all of the bar is there, only letters are taken; nobody is as fast as a test.
  await expect(page.getByRole("contentinfo")).toBeVisible();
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

test("the keyboard goes back to the field when the bar starts to look inside files", async ({
  page,
}) => {
  await start(page, { bar: "纸张" });
  await page.keyboard.press("Tab");
  await expect(field(page)).not.toBeFocused();
  await page.keyboard.press("Control+Shift+F");
  await expect(inside(page)).toBeFocused();
  await expect(options(page)).toHaveCount(4);
  // Typing goes on where it was.
  await page.keyboard.type("x");
  await expect(field(page)).toHaveValue("纸张x");
});

test("the shortcut of the chosen command does the same as Enter", async ({ page }) => {
  await start(page, { bar: "ssnr" });
  await expect(options(page).first()).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Control+Shift+F");
  await expect(inside(page)).toBeFocused();
  await expect(field(page)).toHaveValue("");
});

test("a word that is also in the name of the command is kept to look for", async ({ page }) => {
  await start(page, { bar: "内容" });
  await expect(options(page).first()).toContainText("搜索文件内容");
  await page.keyboard.press("Control+Shift+F");
  await expect(inside(page)).toBeFocused();
  await expect(field(page)).toHaveValue("内容");
});

test("the preview shows the page of the passage", async ({ page }) => {
  await start(page, { bar: "纸张", contents: "" });
  await expect(options(page).first()).toContainText("第 4 页");
  await expect(page.locator("[data-preview='ready'] img")).toHaveAttribute("src", /\/4\?w=/);
});

const below = (page: Page) =>
  options(page)
    .last()
    .evaluate((last) => {
      const view = last.parentElement?.parentElement as HTMLElement;
      return {
        fades: getComputedStyle(view).getPropertyValue("--ways-below"),
        rest: view.scrollHeight - view.clientHeight - view.scrollTop,
      };
    });

for (const reducedMotion of ["no-preference", "reduce"] as const) {
  test(`in the smallest window, the ways out scroll above the keys: ${reducedMotion}`, async ({
    page,
  }) => {
    await page.emulateMedia({ reducedMotion });
    await page.setViewportSize({ width: 720, height: 480 });
    const bar = "没有这样的一段文字在任何文件的名称或者内容之中存在";
    await start(page, { bar, within: "D:\\工作\\秋季画册项目" });
    await expect(options(page)).toHaveCount(2);
    const title = page.getByRole("heading", { name: "没有与" });
    await page.waitForTimeout(300);
    const before = await title.boundingBox();
    expect((await below(page)).rest).toBeGreaterThan(24);
    expect((await below(page)).fades).toBe("24px");
    await page.keyboard.press("ArrowUp");
    await expect.poll(() => below(page)).toEqual({ fades: "0px", rest: 0 });
    const last = (await options(page).last().boundingBox()) ?? { y: 0, height: 0 };
    const keys = (await page.getByRole("dialog").locator("footer").boundingBox()) ?? { y: 0 };
    expect(last.y + last.height).toBeLessThan(keys.y);
    expect(await title.boundingBox()).toEqual(before);
  });
}

test("a search that failed goes on with Enter, and does not look elsewhere", async ({ page }) => {
  await start(page, { bar: "xmjh", state: "search-fails" });
  await expect(page.getByRole("heading", { name: "搜索未完成" })).toBeVisible();
  const footer = page.getByRole("dialog").locator("footer");
  await expect(footer.getByText("重试", { exact: true })).toBeVisible();
  await page.keyboard.press("Control+Shift+f");
  await expect(inside(page)).toHaveCount(0);
  await page.keyboard.press("Enter");
  await expect(options(page)).toHaveCount(8);
  await expect(field(page)).toBeFocused();
});

test("a slow search inside files does not say that nothing was found", async ({ page }) => {
  await start(page, { bar: "批量供货", state: "search-slow" });
  await expect(page.getByRole("heading", { name: "没有与" })).toBeVisible();
  await page.keyboard.press("Control+Shift+f");
  await expect(page.getByRole("dialog").locator("footer")).toContainText("正在搜索");
  await expect(page.getByRole("heading", { name: "没有与" })).toHaveCount(0);
  await expect(options(page)).toHaveCount(0);
  await expect(options(page)).not.toHaveCount(0);
});

test("also not when the search by name was slow already", async ({ page }) => {
  await start(page, { bar: "批量供货", state: "search-slow" });
  await expect(page.getByRole("heading", { name: "没有与" })).toBeVisible();
  await page.keyboard.type("x");
  const footer = page.getByRole("dialog").locator("footer");
  await expect(footer).toContainText("正在搜索");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Control+Shift+f");
  await expect(page.getByRole("heading", { name: "没有与" })).toHaveCount(0, { timeout: 300 });
});

test("the shortcut that is held does not mark the text", async ({ page }) => {
  await start(page, { bar: "纸张" });
  await page.keyboard.down("Control");
  await page.keyboard.down("Shift");
  await page.keyboard.down("f");
  await page.keyboard.down("f");
  await page.keyboard.up("f");
  await page.keyboard.up("Shift");
  await page.keyboard.up("Control");
  await page.keyboard.type("x");
  await expect(inside(page)).toHaveValue("纸张x");
});

test("keys that edit go on while they are held", async ({ page }) => {
  await start(page, { bar: "aa bb cc dd ee" });
  await page.keyboard.down("Control");
  for (let times = 0; times < 4; times++) await page.keyboard.down("ArrowLeft");
  const at = () => field(page).evaluate((input) => (input as HTMLInputElement).selectionStart);
  expect(await at()).toBe(3);
  await page.keyboard.up("ArrowLeft");
  await page.keyboard.press("End");
  for (let times = 0; times < 4; times++) await page.keyboard.down("Backspace");
  await expect(field(page)).toHaveValue("aa ");
});

test("all marks of a passage are equally high", async ({ page }) => {
  await start(page, { bar: "纸张", contents: "" });
  await expect(options(page)).toHaveCount(4);
  const heights = await options(page)
    .locator("mark")
    .evaluateAll((marks) => marks.map((mark) => Math.round(mark.getBoundingClientRect().height)));
  expect(new Set(heights).size).toBe(1);
});
