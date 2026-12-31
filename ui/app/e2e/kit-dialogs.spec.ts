import { expect, type Page, test } from "@playwright/test";

const sheet = (extra: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ sheet: "dialogs", lang: "zh-CN", theme: "light", ...extra })}`;

test.beforeEach(async ({ page }) => {
  await page.goto(sheet());
  await expect(page.getByRole("main")).toBeVisible();
});

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const dialog = (page: Page, name: string) => page.getByRole("dialog", { name });
const last = (page: Page) => page.getByRole("status", { name: "上次操作" });
const notices = (page: Page) => page.getByRole("log", { name: "通知" });
const notice = (page: Page, text: string) =>
  notices(page).locator("> div").filter({ hasText: text });

test("Enter agrees to what can be undone, and Esc gives the keyboard back", async ({ page }) => {
  await button(page, "同步差异").click();
  const question = dialog(page, "同步 3 个项目？");
  await expect(question).toHaveAccessibleDescription("较新的项目将复制到另一侧，不会删除文件。");
  await expect(button(page, "同步")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(question).toHaveCount(0);
  await expect(last(page)).toHaveText("同步");
  await expect(button(page, "同步差异")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(question).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(question).toHaveCount(0);
  await expect(last(page)).toHaveText("取消");
  await expect(button(page, "同步差异")).toBeFocused();
});

test("Enter cancels what cannot be undone", async ({ page }) => {
  await button(page, "永久删除").first().click();
  const question = dialog(page, "永久删除“印刷预算.xlsx”？");
  await expect(question.getByRole("button", { name: "取消" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(question).toHaveCount(0);
  await expect(last(page)).toHaveText("取消");
  await button(page, "永久删除").first().click();
  await question.getByRole("button", { name: "永久删除" }).click();
  await expect(last(page)).toHaveText("永久删除");
});

test("a held key does not answer a question that it has opened", async ({ page }) => {
  await button(page, "同步差异").focus();
  await page.keyboard.down("Enter");
  await expect(dialog(page, "同步 3 个项目？")).toBeVisible();
  for (let i = 0; i < 3; i++) await page.keyboard.down("Enter");
  await expect(last(page)).toHaveText("");
  await expect(dialog(page, "同步 3 个项目？")).toBeVisible();
  await page.keyboard.up("Enter");
});

test("a question stays when the space beside it is pressed, other dialogs close", async ({
  page,
}) => {
  await button(page, "同步差异").click();
  await page.mouse.click(5, 5);
  await expect(dialog(page, "同步 3 个项目？")).toBeVisible();
  await page.keyboard.press("Escape");
  await button(page, "说明").click();
  const help = dialog(page, "说明");
  const box = await help.boundingBox();
  if (!box) throw new Error("No dialog");
  // A selection that ends beside it is not a press beside it.
  await page.mouse.move(box.x + 40, box.y + 40);
  await page.mouse.down();
  await page.mouse.move(5, 5);
  await page.mouse.up();
  await expect(help).toBeVisible();
  await page.mouse.click(5, 5);
  await expect(help).toHaveCount(0);
  await expect(button(page, "说明")).toBeFocused();
});

test("a form has its first field ready, is sent with Enter and keeps Tab inside", async ({
  page,
}) => {
  await button(page, "新建标签").click();
  const form = dialog(page, "新建标签");
  const field = form.getByRole("textbox", { name: "名称" });
  await expect(field).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(form.getByRole("button", { name: "新建" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(field).toBeFocused();
  await page.keyboard.press("Tab");
  await page.keyboard.press("ArrowDown");
  await expect(form.getByRole("radio", { name: "个人" })).toBeChecked();
  await page.keyboard.press("Enter");
  await expect(form).toHaveCount(0);
  await expect(last(page)).toHaveText("已提交");
  await expect(button(page, "新建标签")).toBeFocused();
});

test("Enter in a field does not do what cannot be undone", async ({ page }) => {
  await button(page, "删除标签").click();
  const form = dialog(page, "删除标签");
  await expect(form.getByRole("textbox", { name: "名称" })).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await expect(form.getByRole("radio", { name: "工作" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(last(page)).toHaveText("");
  await expect(form).toBeVisible();
  // On the button itself it does.
  for (const _ of ["cancel", "delete"]) await page.keyboard.press("Tab");
  await expect(form.getByRole("button", { name: "永久删除" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(form).toHaveCount(0);
  await expect(last(page)).toHaveText("删除标签");
});

test("one dialog over another closes alone", async ({ page }) => {
  await button(page, "新建标签").click();
  const form = dialog(page, "新建标签");
  await form.getByRole("button", { name: "删除此标签…" }).click();
  const question = dialog(page, "永久删除“印刷预算.xlsx”？");
  await expect(question).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(question).toHaveCount(0);
  await expect(form).toBeVisible();
  await expect(form.getByRole("button", { name: "删除此标签…" })).toBeFocused();
});

test("long content scrolls with the keyboard, and the buttons stay", async ({ page }) => {
  await button(page, "长内容").click();
  const long = dialog(page, "长内容");
  const area = long.locator("[data-scroll-area]");
  await expect(long.getByRole("button", { name: "取消" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(area).toBeFocused();
  await page.keyboard.press("End");
  await expect.poll(() => area.evaluate((each) => each.scrollTop)).toBeGreaterThan(300);
  await expect(long.getByRole("button", { name: "取消" })).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("Tab");
  await expect(long.getByRole("button", { name: "取消" })).toBeFocused();
});

test("a notice goes by itself, but not while it is being used", async ({ page }) => {
  await page.clock.install();
  await button(page, "成功").click();
  const moved = notice(page, "已将“封面.psd”移到“版式设计”");
  await expect(moved).toBeVisible();
  await moved.hover();
  await page.clock.runFor(10_000);
  await expect(moved).toBeVisible();
  await page.mouse.move(5, 5);
  await page.clock.runFor(5_500);
  await expect(moved).toBeVisible();
  await page.clock.runFor(1_000);
  await expect(moved).toHaveCount(0);
});

test("a notice can be answered, and an error stays until it is closed", async ({ page }) => {
  await page.clock.install();
  await button(page, "成功").click();
  await notices(page).getByRole("button", { name: "撤销" }).click();
  await expect(last(page)).toHaveText("已撤销");
  await expect(notice(page, "封面.psd")).toHaveCount(0);
  await button(page, "错误").click();
  const alert = page.getByRole("alert");
  await expect(alert).toContainText("无法移动");
  await page.clock.runFor(60_000);
  await expect(alert).toBeVisible();
  await alert.getByRole("button", { name: "关闭通知" }).focus();
  await page.keyboard.press("Escape");
  await expect(alert).toHaveCount(0);
});

test("the same action again changes the notice, and there are at most three", async ({ page }) => {
  await button(page, "成功").click();
  await button(page, "成功").click();
  await expect(notice(page, "已将多个项目移到")).toHaveCount(1);
  await button(page, "一般").click();
  await button(page, "错误").click();
  await expect(notices(page).locator("> div")).toHaveCount(3);
  await button(page, "进度").click();
  await expect(notices(page).locator("> div")).toHaveCount(3);
  await expect(page.getByRole("alert")).toBeVisible();
});

test("a text that is too long can be read in a tooltip", async ({ page }) => {
  await button(page, "错误与原因").click();
  const text = page.getByRole("alert").getByText("年度画册最终确认版本");
  await text.hover();
  const tooltip = page.locator("[popover][aria-hidden='true']");
  await expect(tooltip).toBeVisible();
  await expect(tooltip).toContainText("才能移动到其他文件夹");
  await page.mouse.move(5, 5);
  await expect(tooltip).toBeHidden();
  await page.getByRole("alert").getByText("发生内部错误").hover();
  await page.waitForTimeout(700);
  await expect(tooltip).toBeHidden();
});

test("work shows how far it is, and one notice tells its end", async ({ page }) => {
  await button(page, "进度").click();
  const bar = page.getByRole("progressbar", { name: "正在复制 1,204 个文件" });
  await expect(bar).toHaveAttribute("aria-valuenow", "0");
  await button(page, "继续").click();
  // It is not 30 % before it is.
  await expect(notice(page, "正在复制")).toContainText("29%");
  await notices(page).getByRole("button", { name: "正在复制 1,204 个文件" }).click();
  await expect(last(page)).toHaveText("已打开传输页");
  await button(page, "完成").click();
  await expect(bar).toHaveCount(0);
  await expect(notices(page).locator("> div")).toHaveText(["已复制 1,204 个文件"]);
});

test("a notice can be used while a dialog is open, and stays when it closes", async ({ page }) => {
  await button(page, "新建标签").click();
  const form = dialog(page, "新建标签");
  await form.getByRole("button", { name: "错误" }).click();
  const alert = page.getByRole("alert");
  await expect(alert).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(form).toHaveCount(0);
  await expect(alert).toBeVisible();
  await alert.getByRole("button", { name: "关闭通知" }).click();
  await expect(alert).toHaveCount(0);
});

test("a dialog that does not fit is as wide as the window lets it", async ({ page }) => {
  await page.setViewportSize({ width: 480, height: 480 });
  await button(page, "同步差异").click();
  const question = dialog(page, "同步 3 个项目？");
  await expect(question).toHaveCSS("scale", "1");
  const box = await question.boundingBox();
  expect([box?.x, box?.width]).toEqual([16, 448]);
});
