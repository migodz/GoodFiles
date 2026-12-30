import { expect, type Page, test } from "@playwright/test";

const sheet = (extra: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ sheet: "menus", lang: "zh-CN", theme: "light", ...extra })}`;

test.beforeEach(async ({ page }) => {
  await page.goto(sheet());
  await expect(page.getByRole("main")).toBeVisible();
});

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const menu = (page: Page, name: string) => page.getByRole("menu", { name, exact: true });
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });
/** How many there are is a part of its name. */
const box = (page: Page, name: string) => page.getByRole("menuitemcheckbox", { name });
const last = (page: Page) => page.getByRole("status", { name: "上次操作" });
const centre = async (page: Page, name: string) => {
  const box = await item(page, name).boundingBox();
  if (!box) throw new Error(`No ${name}`);
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
};

test("one movement opens a menu, chooses and closes it", async ({ page }) => {
  const box = await button(page, "新建").boundingBox();
  if (!box) throw new Error("No button");
  await page.mouse.move(box.x + 10, box.y + 10);
  await page.mouse.down();
  await expect(menu(page, "新建")).toBeVisible();
  const { x, y } = await centre(page, "文本文档");
  await page.mouse.move(x, y, { steps: 4 });
  await expect(item(page, "文本文档")).toHaveAttribute("data-active");
  await page.mouse.up();
  await expect(last(page)).toHaveText("文本文档");
  await expect(menu(page, "新建")).toHaveCount(0);
});

test("a click leaves the menu open, and the second one closes it", async ({ page }) => {
  await button(page, "新建").click();
  await expect(menu(page, "新建")).toBeVisible();
  await expect(button(page, "新建")).toHaveAttribute("aria-expanded", "true");
  await button(page, "新建").click();
  await expect(menu(page, "新建")).toHaveCount(0);
  await button(page, "新建").click();
  await page.mouse.click(700, 600);
  await expect(menu(page, "新建")).toHaveCount(0);
  await expect(last(page)).toHaveText("");
});

test("the keyboard opens a menu, goes through it and gets back", async ({ page }) => {
  await button(page, "新建").focus();
  await page.keyboard.press("Enter");
  await expect(menu(page, "新建")).toBeFocused();
  await expect(item(page, "文件夹")).toHaveAttribute("data-active");
  await page.keyboard.press("ArrowUp");
  // What is not available can be reached, but is not chosen.
  await expect(item(page, "从剪贴板新建")).toHaveAttribute("data-active");
  await page.keyboard.press("Enter");
  await expect(menu(page, "新建")).toBeVisible();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowRight");
  await expect(menu(page, "从模板新建")).toBeVisible();
  await expect(item(page, "信函")).toHaveAttribute("data-active");
  await page.keyboard.press("Escape");
  await expect(menu(page, "从模板新建")).toHaveCount(0);
  await expect(menu(page, "新建")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(last(page)).toHaveText("工作报告");
  await expect(menu(page, "新建")).toHaveCount(0);
  await expect(button(page, "新建")).toBeFocused();
});

test("the active entry is named for screen readers", async ({ page }) => {
  await button(page, "新建").focus();
  await page.keyboard.press("ArrowDown");
  const id = await item(page, "文件夹").getAttribute("id");
  await expect(menu(page, "新建")).toHaveAttribute("aria-activedescendant", id ?? "");
});

test("letters find an entry, also by the initials of its pinyin", async ({ page }) => {
  await button(page, "新建").focus();
  await page.keyboard.press("Enter");
  await page.keyboard.type("cj");
  await expect(item(page, "从剪贴板新建")).toHaveAttribute("data-active");
});

test("several can be chosen without closing the menu", async ({ page }) => {
  await button(page, "显示").click();
  await box(page, "文档").click();
  await expect(box(page, "文档")).toBeChecked();
  await box(page, "图片").click();
  await expect(box(page, "图片")).not.toBeChecked();
  await expect(menu(page, "显示")).toBeVisible();
});

test("the menu of the right mouse button opens where the pointer is", async ({ page }) => {
  const target = button(page, "在此处单击右键");
  await target.click({ button: "right", position: { x: 20, y: 12 } });
  const from = await target.boundingBox();
  if (!from) throw new Error("No button");
  const place = { x: Math.round(from.x + 20), y: Math.round(from.y + 12), width: 272 };
  await expect.poll(() => menu(page, "文件").boundingBox()).toMatchObject(place);
  // Nothing is marked before the pointer moves.
  await expect(menu(page, "文件").locator("[data-active]")).toHaveCount(0);
});

test("the pointer can cross other entries on its way to the next menu", async ({ page }) => {
  await button(page, "在此处单击右键").click({ button: "right" });
  const from = await centre(page, "打开方式");
  await page.mouse.move(from.x, from.y);
  await expect(menu(page, "打开方式")).toBeVisible();
  // The two overlap a little, and the first entry is at the height of the one it belongs to.
  const outer = await menu(page, "文件").boundingBox();
  const inner = await menu(page, "打开方式").boundingBox();
  expect(inner?.x).toBe((outer?.x ?? 0) + 272 - 4);
  const to = await centre(page, "记事本");
  await page.mouse.move(to.x, to.y, { steps: 12 });
  await expect(menu(page, "打开方式")).toBeVisible();
  await expect(item(page, "记事本")).toHaveAttribute("data-active");
  await expect(item(page, "打开方式")).toHaveAttribute("data-active");
  // Going down instead leads to another entry, and the menu goes.
  const other = await centre(page, "重命名");
  await page.mouse.move(from.x, from.y);
  await page.mouse.move(other.x, other.y, { steps: 6 });
  await expect(menu(page, "打开方式")).toHaveCount(0);
});

test("a menu that is being read shows its entries when they arrive", async ({ page }) => {
  await button(page, "在此处单击右键").click({ button: "right" });
  await item(page, "其他应用").click();
  await expect(item(page, "正在读取")).toBeVisible();
  await expect(item(page, "照片")).toBeVisible();
  await expect(item(page, "正在读取")).toHaveCount(0);
});

test("digits choose the first tags", async ({ page }) => {
  await button(page, "在此处单击右键").click({ button: "right" });
  await item(page, "标签").click();
  const done = page.getByRole("menuitemradio", { name: "已完成" });
  await expect(done).toContainText("2");
  await page.keyboard.press("2");
  await expect(menu(page, "文件")).toHaveCount(0);
  await button(page, "在此处单击右键").click({ button: "right" });
  await item(page, "标签").click();
  await expect(done).toBeChecked();
});

test("a menu stays inside the window", async ({ page }) => {
  await page.setViewportSize({ width: 520, height: 420 });
  await button(page, "在此处单击右键").click({ button: "right" });
  const box = await menu(page, "文件").boundingBox();
  if (!box) throw new Error("No menu");
  expect(box.x).toBeGreaterThanOrEqual(8);
  expect(box.x + box.width).toBeLessThanOrEqual(512);
  expect(box.y).toBeGreaterThanOrEqual(8);
  expect(box.y + box.height).toBeLessThanOrEqual(412);
});

test("a list opens at the chosen value and is as wide as its button", async ({ page }) => {
  const select = page.getByRole("combobox", { name: "语言" });
  await select.focus();
  await page.keyboard.press("ArrowDown");
  const list = page.getByRole("listbox", { name: "语言" });
  await expect(list).toBeFocused();
  await expect(list.getByRole("option", { selected: true })).toHaveText("跟随系统");
  const [button, box] = [await select.boundingBox(), await list.boundingBox()];
  expect(box?.width).toBeGreaterThanOrEqual(button?.width ?? 0);
  await page.keyboard.type("jt");
  await page.keyboard.press("Enter");
  await expect(select).toHaveText("简体中文");
  await expect(select).toBeFocused();
  await page.getByRole("combobox", { name: "不可用" }).click({ force: true });
  await expect(page.getByRole("listbox")).toHaveCount(0);
});

test("a panel keeps Tab inside and gives the keyboard back", async ({ page }) => {
  await button(page, "筛选").focus();
  await page.keyboard.press("Enter");
  const panel = page.getByRole("dialog", { name: "筛选" });
  await expect(panel.getByRole("button", { name: "今天" })).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(panel.getByRole("button", { name: "完成" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(panel.getByRole("button", { name: "今天" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(panel).toHaveCount(0);
  await expect(button(page, "筛选")).toBeFocused();
  // With the mouse no control in it looks as if the keyboard had chosen it.
  await button(page, "筛选").click();
  await expect(panel).toBeFocused();
});

test("both parts of a split button work on their own", async ({ page }) => {
  await button(page, "保存").first().click();
  await expect(last(page)).toHaveText("保存");
  await button(page, "更多保存方式").click();
  await item(page, "保存副本").click();
  await expect(last(page)).toHaveText("保存副本");
});

test("tooltips wait, then follow the pointer at once", async ({ page }) => {
  const tooltip = page.locator("[class*=tooltip]");
  await button(page, "文件夹").hover();
  await page.waitForTimeout(300);
  await expect(tooltip).toBeHidden();
  await expect(tooltip).toHaveText("文件夹Ctrl Shift N");
  await expect(tooltip).toBeVisible();
  await button(page, "复制").hover();
  await expect(tooltip).toHaveText("复制Ctrl C", { timeout: 200 });
  await expect(tooltip).toBeVisible({ timeout: 200 });
  await page.mouse.down();
  await expect(tooltip).toBeHidden();
  await page.mouse.up();
});

test("tooltips say why something is not available, also to the keyboard", async ({ page }) => {
  const tooltip = page.locator("[class*=tooltip]");
  await button(page, "复制").focus();
  await page.keyboard.press("Tab");
  await expect(button(page, "从模板新建")).toBeFocused();
  await expect(tooltip).toBeVisible();
  await expect(tooltip).toHaveText("此位置为只读，无法新建文件夹");
  await page.keyboard.press("Escape");
  await expect(tooltip).toBeHidden();
});

test("a field that is not available does not submit its form", async ({ page }) => {
  await page.getByRole("textbox", { name: "固定名称" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status", { name: "提交次数" })).toHaveText("0");
});

test("a switch waits for its change", async ({ page }) => {
  const busy = page.getByRole("switch", { name: "正在读取" });
  await busy.click();
  await expect(busy).toBeChecked();
  await expect(page.getByRole("switch", { name: "登录时启动" })).toHaveAccessibleDescription(
    "由系统管理员关闭，无法更改",
  );
});
