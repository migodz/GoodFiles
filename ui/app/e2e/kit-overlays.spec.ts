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
  expect(inner?.width).toBe(236);
  expect((await centre(page, "照片")).y).toBe((await centre(page, "打开方式")).y);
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

test("the keyboard stays in a menu whose entries arrive late", async ({ page }) => {
  await button(page, "在此处单击右键").click({ button: "right" });
  await page.keyboard.type("qt");
  await page.keyboard.press("ArrowRight");
  await expect(item(page, "正在读取")).toHaveAttribute("data-active");
  await expect(item(page, "照片")).toHaveAttribute("data-active");
});

test("a second right-click opens the menu at the new place", async ({ page }) => {
  const target = button(page, "在此处单击右键");
  await target.click({ button: "right", position: { x: 60, y: 10 } });
  await expect(menu(page, "文件")).toBeVisible();
  // The place is still free: the menu opens to the right of the pointer.
  await target.click({ button: "right", position: { x: 8, y: 10 } });
  await page.waitForTimeout(400);
  await expect(menu(page, "文件")).toBeVisible();
  await expect(menu(page, "文件")).toBeFocused();
});

test("right-clicks at the same place keep opening the menu", async ({ page }) => {
  const target = button(page, "在此处单击右键");
  for (let count = 0; count < 3; count += 1) {
    // The corner of the menu is round, so the press is on the page.
    await target.click({ button: "right", position: { x: 20, y: 12 }, force: true });
    await page.waitForTimeout(300);
    await expect(menu(page, "文件")).toBeVisible();
    await expect(menu(page, "文件")).toBeFocused();
  }
});

test("an entry that arrives under the resting pointer can be chosen", async ({ page }) => {
  await button(page, "在此处单击右键").click({ button: "right" });
  await item(page, "其他应用").click();
  const { x, y } = await centre(page, "正在读取");
  await page.mouse.move(x, y, { steps: 8 });
  await expect(item(page, "照片")).toBeVisible();
  await page.mouse.down();
  await page.mouse.up();
  await expect(last(page)).toHaveText("照片");
});

test("resting on a heading keeps the menu that it stands in", async ({ page }) => {
  await button(page, "在此处单击右键").click({ button: "right" });
  const from = await centre(page, "标签");
  await page.mouse.move(from.x, from.y);
  const next = menu(page, "标签");
  const box = await next.boundingBox();
  if (!box) throw new Error("No menu");
  // Over the entry below on its way, then at once on the edge of the menu, which is no entry.
  await page.mouse.move(from.x + 100, from.y + 22, { steps: 5 });
  await page.mouse.move(box.x + 60, box.y + 2);
  await page.waitForTimeout(400);
  await expect(next).toBeVisible();
});

test("a ring shows where the keyboard is, but not where the pointer is", async ({ page }) => {
  const ring = (name: string) =>
    item(page, name).evaluate((element) => getComputedStyle(element).outlineStyle);
  await button(page, "新建").focus();
  await page.keyboard.press("Enter");
  expect(await ring("文件夹")).toBe("solid");
  const at = await centre(page, "文本文档");
  await page.mouse.move(at.x, at.y, { steps: 3 });
  expect(await ring("文本文档")).toBe("none");
  await page.keyboard.press("ArrowDown");
  expect(await ring("从模板新建")).toBe("solid");
});

test("an entry says why it is not available", async ({ page }) => {
  const tooltip = page.locator("[class*=tooltip]");
  await button(page, "新建").focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("End");
  await expect(item(page, "从剪贴板新建")).toHaveAccessibleDescription(
    "此位置为只读，无法新建文件夹",
  );
  await expect(tooltip).toHaveText("此位置为只读，无法新建文件夹");
  await expect(tooltip).toBeVisible();
  // Beside the menu, so that its other entries stay free.
  const [at, tip] = [await menu(page, "新建").boundingBox(), await tooltip.boundingBox()];
  expect(tip?.x).toBe((at?.x ?? 0) + (at?.width ?? 0) + 6);
  await page.keyboard.press("ArrowUp");
  await expect(tooltip).toBeHidden();
});

test("the reason goes when the pointer takes over from the keyboard", async ({ page }) => {
  const tooltip = page.locator("[class*=tooltip]");
  await button(page, "新建").click();
  const { x, y } = await centre(page, "文本文档");
  await page.mouse.move(x, y);
  await page.keyboard.press("End");
  await expect(tooltip).toBeVisible();
  await page.mouse.move(x + 6, y, { steps: 2 });
  await expect(item(page, "文本文档")).toHaveAttribute("data-active");
  await expect(tooltip).toBeHidden();
});

test("a tooltip goes together with what it belongs to", async ({ page }) => {
  const tooltip = page.locator("[class*=tooltip]");
  await button(page, "复制").focus();
  await page.keyboard.press("Tab");
  await expect(tooltip).toBeVisible();
  // Neither the pointer nor the keyboard says that it is gone.
  await button(page, "从模板新建").evaluate((element) => element.remove());
  await expect(tooltip).toBeHidden();
});

test("a press in a menu is not one on what it belongs to", async ({ page }) => {
  const presses = page.getByRole("status", { name: "按下次数" });
  await button(page, "在此处单击右键").click({ button: "right" });
  await expect(presses).toHaveText("1");
  const at = await centre(page, "剪切");
  await page.mouse.move(at.x, at.y, { steps: 3 });
  await page.mouse.down();
  await page.mouse.up();
  await expect(last(page)).toHaveText("剪切");
  await expect(presses).toHaveText("1");
});

test("a menu is asked for its later entries once", async ({ page }) => {
  await button(page, "在此处单击右键").click({ button: "right" });
  await item(page, "其他应用").click();
  await page.keyboard.press("ArrowRight");
  await item(page, "其他应用").click();
  await expect(page.getByRole("status", { name: "读取次数" })).toHaveText("1");
});

test("the keyboard goes back to the button that the mouse opened a list with", async ({ page }) => {
  await button(page, "新建").focus();
  const select = page.getByRole("combobox", { name: "语言" });
  await select.click();
  await page.getByRole("option", { name: "简体中文" }).click();
  await expect(select).toHaveText("简体中文");
  await expect(select).toBeFocused();
  await select.click();
  await page.mouse.click(700, 6);
  await expect(page.getByRole("listbox")).toHaveCount(0);
  await expect(button(page, "新建")).not.toBeFocused();
});

test("the mouse leaves no ring of the keyboard behind", async ({ page }) => {
  const ringed = page.locator(":focus-visible");
  const target = button(page, "新建");
  // Nothing has had the keyboard yet, for which the browser would show the ring.
  await target.click();
  await item(page, "文本文档").click();
  await expect(target).toBeFocused();
  await expect(ringed).toHaveCount(0);
  await target.click();
  await page.mouse.click(700, 6);
  await expect(menu(page, "新建")).toHaveCount(0);
  await target.click();
  await target.click();
  await expect(target).toBeFocused();
  await expect(ringed).toHaveCount(0);
  // With keys it is there again.
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await expect(ringed).toHaveAccessibleName("新建");
});

test("the last input decides about the ring, whatever opened it", async ({ page }) => {
  const ringed = page.locator(":focus-visible");
  const create = button(page, "新建");
  // The mouse, then a key.
  await create.click();
  await page.keyboard.press("Escape");
  await expect(ringed).toHaveAccessibleName("新建");
  // A key, then the mouse, also when it is only let go.
  await page.keyboard.press("Enter");
  await item(page, "文本文档").click();
  await expect(create).toBeFocused();
  await expect(ringed).toHaveCount(0);
  // A key, then neither.
  for (const name of ["新建", "筛选"]) {
    await button(page, name).focus();
    await page.keyboard.press("Enter");
    await expect(page.locator(":popover-open")).toHaveCount(1);
    await page.evaluate(() => dispatchEvent(new Event("resize")));
    await expect(button(page, name)).toBeFocused();
    await expect(ringed).toHaveAccessibleName(name);
  }
});

test("a key opens the menu of the right mouse button, and the ring stays", async ({ page }) => {
  const target = button(page, "在此处单击右键");
  await page.mouse.click(700, 6);
  await target.focus();
  await page.keyboard.press("ContextMenu");
  await expect(menu(page, "文件")).toBeFocused();
  await page.evaluate(() => dispatchEvent(new Event("resize")));
  await expect(target).toBeFocused();
  await expect(page.locator(":focus-visible")).toHaveAccessibleName("在此处单击右键");
});

test("a text field shows that it has the keyboard again", async ({ page }) => {
  const field = page.getByRole("textbox", { name: "搜索设置" });
  await field.click();
  // Not a real press, which would take the keyboard from the field first.
  await button(page, "在此处单击右键").dispatchEvent("contextmenu", { clientX: 300, clientY: 200 });
  await item(page, "剪切").click();
  await expect(field).toBeFocused();
  await expect(page.locator(":focus-visible")).toHaveAccessibleName("搜索设置");
});

test("a click soon after the menu was closed opens it again", async ({ page }) => {
  for (const name of ["新建", "筛选"]) {
    const at = await button(page, name).boundingBox();
    if (!at) throw new Error("No button");
    await button(page, name).click();
    await expect(page.locator(":popover-open")).toHaveCount(1);
    await page.mouse.move(at.x + 8, at.y + 8);
    // The second click closes it, the third one comes while it fades out.
    await page.mouse.click(at.x + 8, at.y + 8);
    await page.mouse.click(at.x + 8, at.y + 8);
    await page.waitForTimeout(400);
    await expect(page.locator(":popover-open")).toHaveCount(1);
    await page.keyboard.press("Escape");
    await expect(page.locator(":popover-open")).toHaveCount(0);
  }
});

test("a screen reader closes what its button has opened", async ({ page }) => {
  const press = () => button(page, "筛选").evaluate((element) => (element as HTMLElement).click());
  const panel = page.getByRole("dialog", { name: "筛选" });
  await press();
  await expect(panel).toBeVisible();
  await press();
  await expect(panel).toHaveCount(0);
});

test("a space bar that is held chooses once", async ({ page }) => {
  await button(page, "新建").focus();
  await page.keyboard.press("Enter");
  await page.keyboard.down("Space");
  await page.keyboard.down("Space");
  await page.waitForTimeout(250);
  await page.keyboard.down("Space");
  await page.keyboard.up("Space");
  await page.waitForTimeout(250);
  await expect(last(page)).toHaveText("文件夹");
  await expect(menu(page, "新建")).toHaveCount(0);
});

test("a box that is off can be seen with high contrast", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await button(page, "显示").click();
  await box(page, "文档").hover();
  const colors = await box(page, "文档").evaluate((element) =>
    [element, element.querySelector("svg") as Element].map((each) => getComputedStyle(each).color),
  );
  expect(colors[1]).toBe(colors[0]);
});

test("the menu of the right mouse button gives the keyboard back", async ({ page }) => {
  await button(page, "新建").focus();
  await button(page, "在此处单击右键").dispatchEvent("contextmenu", { clientX: 300, clientY: 200 });
  await expect(menu(page, "文件")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(button(page, "新建")).toBeFocused();
});

test("a menu that opens under the resting pointer chooses nothing", async ({ page }) => {
  // So narrow that the next menu covers the entry that it belongs to.
  await page.setViewportSize({ width: 480, height: 700 });
  await button(page, "在此处单击右键").click({ button: "right" });
  const { x, y } = await centre(page, "打开方式");
  const from = { x: x + 100, y };
  await page.mouse.move(from.x, from.y, { steps: 3 });
  await page.mouse.down();
  await expect(menu(page, "打开方式")).toBeVisible();
  const covering = await page.evaluate(
    ({ x, y }) => document.elementFromPoint(x, y)?.closest("[role=menu]")?.ariaLabel,
    from,
  );
  expect(covering).toBe("打开方式");
  // Nobody holds it quite still.
  const click = async (by: number) => {
    await page.mouse.move(from.x + by, from.y);
    await page.mouse.down();
    await page.mouse.up();
  };
  await page.mouse.move(from.x + 1, from.y);
  await page.mouse.up();
  await click(2);
  await click(1);
  await expect(last(page)).toHaveText("");
  await expect(menu(page, "打开方式")).toBeVisible();
  await click(12);
  await expect(last(page)).toHaveText("照片");
});

test("an entry opens its menu again after Esc, without the pointer moving", async ({ page }) => {
  await button(page, "在此处单击右键").click({ button: "right" });
  await item(page, "打开方式").click();
  await page.keyboard.press("Escape");
  await expect(menu(page, "打开方式")).toHaveCount(0);
  await page.mouse.down();
  await page.mouse.up();
  await expect(menu(page, "打开方式")).toBeVisible();
});

test("a key opens a list again while it fades out", async ({ page }) => {
  const select = page.getByRole("combobox", { name: "语言" });
  await select.focus();
  await page.keyboard.press("ArrowDown");
  // In one go, so that the list is still there.
  await page.evaluate(() => {
    const press = (key: string) =>
      document.activeElement?.dispatchEvent(
        new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
      );
    press("Escape");
    press("ArrowDown");
  });
  await page.waitForTimeout(400);
  await expect(page.getByRole("listbox", { name: "语言" })).toBeFocused();
});

test("the button of a panel closes it, also while a list is open in it", async ({ page }) => {
  // So high that the list has room below its button and does not cover that of the panel.
  await page.setViewportSize({ width: 1000, height: 1000 });
  const panel = page.getByRole("dialog", { name: "筛选" });
  await button(page, "筛选").click();
  const list = panel.getByRole("combobox", { name: "类型" });
  await list.click();
  await expect(page.locator(":popover-open")).toHaveCount(2);
  // The button of the list closes the list alone.
  await list.click();
  await expect(page.locator(":popover-open")).toHaveCount(1);
  await list.click();
  await expect(page.locator(":popover-open")).toHaveCount(2);
  await button(page, "筛选").click();
  await page.waitForTimeout(400);
  await expect(page.locator(":popover-open")).toHaveCount(0);
  await expect(button(page, "筛选")).toBeFocused();
});

test("the wheel closes without a ring", async ({ page }) => {
  await button(page, "新建").focus();
  await page.keyboard.press("Enter");
  await page.mouse.move(700, 600);
  await page.mouse.wheel(0, 40);
  await expect(button(page, "新建")).toBeFocused();
  await expect(page.locator(":focus-visible")).toHaveCount(0);
});

test("the keyboard keeps its place until the pointer is really moved", async ({ page }) => {
  const target = button(page, "在此处单击右键");
  const at = await target.boundingBox();
  if (!at) throw new Error("No button");
  // The menu opens in the middle of the button, right under the pointer.
  const [x, y] = [at.x + at.width / 2 + 60, at.y + at.height / 2 + 130];
  await page.mouse.move(x, y);
  await target.focus();
  await page.keyboard.press("ContextMenu");
  await expect(menu(page, "文件")).toBeFocused();
  const outline = () =>
    page
      .locator("[data-active]")
      .last()
      .evaluate((each) => getComputedStyle(each).outlineStyle);
  // The key has opened it at its first entry.
  await expect(item(page, "打开")).toHaveAttribute("data-active");
  expect(await outline()).toBe("solid");
  for (const key of ["ArrowDown", "ArrowRight"]) await page.keyboard.press(key);
  const first = item(page, "照片");
  await expect(first).toHaveAttribute("data-active");
  expect(await outline()).toBe("solid");
  await page.mouse.move(x + 2, y);
  await page.mouse.move(x + 1, y);
  await expect(first).toHaveAttribute("data-active");
  expect(await outline()).toBe("solid");
  // Neither does a press choose what happens to be there.
  await page.mouse.down();
  await page.mouse.up();
  await expect(last(page)).toHaveText("");
  await expect(menu(page, "打开方式")).toBeVisible();
  await page.mouse.move(x + 5, y);
  await expect(menu(page, "文件").locator("[data-active]")).toHaveCount(1);
  await expect(menu(page, "打开方式")).toHaveCount(0);
});

test("a tremor after a key changes nothing, in the menu or at its edge", async ({ page }) => {
  await button(page, "新建").click();
  const { x, y } = await centre(page, "文本文档");
  await page.mouse.move(x, y, { steps: 3 });
  await expect(item(page, "文本文档")).toHaveAttribute("data-active");
  await page.keyboard.press("ArrowUp");
  const above = item(page, "文件夹");
  await expect(above).toHaveAttribute("data-active");
  await page.mouse.move(x + 3, y);
  await expect(above).toHaveAttribute("data-active");
  await page.mouse.move(x + 8, y);
  await expect(item(page, "文本文档")).toHaveAttribute("data-active");

  const box = await menu(page, "新建").boundingBox();
  if (!box) throw new Error("No menu");
  await page.mouse.move(box.x + box.width - 2, y);
  await page.keyboard.press("ArrowUp");
  await page.mouse.move(box.x + box.width + 1, y);
  await expect(above).toHaveAttribute("data-active");
  await page.mouse.move(box.x + box.width + 20, y);
  await expect(menu(page, "新建").locator("[data-active]")).toHaveCount(1);
});

test("a key that is only held down does not take over from the mouse", async ({ page }) => {
  await button(page, "新建").click();
  const { x, y } = await centre(page, "文本文档");
  await page.mouse.move(x, y, { steps: 3 });
  for (const key of ["Shift", "Control", "Alt"]) await page.keyboard.press(key);
  const active = item(page, "文本文档");
  await expect(active).toHaveAttribute("data-active");
  await expect(active).not.toHaveAttribute("data-ring");
  await page.mouse.click(700, 600);
  await expect(menu(page, "新建")).toHaveCount(0);
  // Nor does it count as the last thing that was done.
  await page.keyboard.down("Shift");
  await button(page, "新建").dispatchEvent("click");
  await page.keyboard.up("Shift");
  await expect(menu(page, "新建").locator("[data-active]")).toHaveCount(0);
});

test("both arrows open a list", async ({ page }) => {
  const list = page.getByRole("listbox", { name: "语言" });
  for (const key of ["ArrowUp", "Alt+ArrowDown"]) {
    await page.getByRole("combobox", { name: "语言" }).focus();
    await page.keyboard.press(key);
    await expect(list).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(list).toHaveCount(0);
  }
});

test("keys do not reach the page behind a menu or a panel", async ({ page }) => {
  await page.evaluate(() => {
    addEventListener("keydown", (event) => {
      document.body.dataset.keys = `${document.body.dataset.keys ?? ""}${event.key} `;
    });
  });
  await button(page, "显示").click();
  for (const key of ["Delete", "Control+a", "F5", "x"]) await page.keyboard.press(key);
  await page.keyboard.press("Escape");
  await button(page, "筛选").click();
  await page.keyboard.press("F5");
  // A dialog that the panel was opened in would take it for its own otherwise.
  await page.evaluate(() => {
    document.addEventListener(
      "keydown",
      (event) =>
        setTimeout(() => document.body.setAttribute("data-taken", String(event.defaultPrevented))),
      { capture: true },
    );
  });
  await page.keyboard.press("Escape");
  await expect(page.locator("body")).toHaveAttribute("data-taken", "true");
  await expect(page.locator("body")).not.toHaveAttribute("data-keys");
});

test("a menu closes when the window is left or changes its size", async ({ page }) => {
  await button(page, "显示").click();
  await page.evaluate(() => dispatchEvent(new Event("blur")));
  await expect(menu(page, "显示")).toHaveCount(0);
  await button(page, "显示").click();
  await page.setViewportSize({ width: 1000, height: 700 });
  await expect(menu(page, "显示")).toHaveCount(0);
  await button(page, "显示").click();
  await page.mouse.move(700, 600);
  await page.mouse.wheel(0, 40);
  await expect(menu(page, "显示")).toHaveCount(0);
});

test("a held key chooses nothing", async ({ page }) => {
  await button(page, "新建").focus();
  await page.keyboard.down("Enter");
  await page.keyboard.down("Enter");
  await page.waitForTimeout(200);
  await expect(menu(page, "新建")).toBeVisible();
  await expect(last(page)).toHaveText("");
});

test("a finger opens and closes a menu, however long it rests", async ({ browser, baseURL }) => {
  const context = await browser.newContext({ hasTouch: true, ...(baseURL && { baseURL }) });
  const page = await context.newPage();
  await page.goto(sheet());
  const target = await button(page, "新建").boundingBox();
  if (!target) throw new Error("No button");
  const touch = await context.newCDPSession(page);
  const points = [{ x: target.x + 20, y: target.y + 12 }];
  const tap = async (rest: number) => {
    await touch.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: points });
    await page.waitForTimeout(rest);
    await touch.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await page.waitForTimeout(250);
  };
  await tap(40);
  await expect(menu(page, "新建")).toBeVisible();
  await tap(200);
  await expect(menu(page, "新建")).toHaveCount(0);
  await context.close();
});

test("digits choose the first tags, one after the other", async ({ page }) => {
  await button(page, "在此处单击右键").click({ button: "right" });
  await item(page, "标签").click();
  await expect(box(page, "已完成")).toContainText("2");
  await page.keyboard.press("2");
  await expect(box(page, "已完成")).toBeChecked();
  await expect(box(page, "紧急")).toBeChecked({ indeterminate: true });
  await page.keyboard.press("1");
  await expect(box(page, "重要")).not.toBeChecked();
  await expect(menu(page, "标签")).toBeVisible();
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
  const [field, box] = [await select.boundingBox(), await list.boundingBox()];
  expect(box?.width).toBeGreaterThanOrEqual(field?.width ?? 0);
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
  await button(page, "更多保存方式").hover();
  await expect(page.locator("[class*=tooltip]")).toHaveText("更多保存方式");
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
  await button(page, "文件夹").hover();
  await expect(tooltip).toBeVisible();
  await page.evaluate(() => document.querySelector("main")?.dispatchEvent(new Event("scroll")));
  await expect(tooltip).toBeHidden();
});

test("a name has a tooltip only where it is cut", async ({ page }) => {
  await page.goto(`/?${new URLSearchParams({ lang: "zh-CN", page: "folder", path: "C:\\" })}`);
  const tooltip = page.locator("[class*=tooltip]");
  await page.getByText("归档", { exact: true }).hover();
  await page.waitForTimeout(700);
  await expect(tooltip).toBeHidden();
  await page.getByText("《山与水》", { exact: false }).first().hover();
  await expect(tooltip).toBeVisible();
  await expect(tooltip).toContainText(".docx");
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

test("a panel beside a menu has its own keys and gives the keyboard back", async ({ page }) => {
  const tags = button(page, "标签");
  const picked = page.getByRole("status", { name: "标签" });
  await tags.press("Enter");
  await page.keyboard.press("ArrowDown");
  await expect(item(page, "新建标签")).toHaveAttribute("aria-haspopup", "dialog");
  await page.keyboard.press("ArrowRight");
  const panel = page.getByRole("dialog", { name: "新建标签" });
  const name = panel.getByRole("textbox", { name: "名称" });
  await expect(name).toBeFocused();
  // Letters and arrows are for the field, and not for the menu.
  await page.keyboard.type("重要");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowUp");
  await expect(name).toHaveValue("重要");
  await expect(item(page, "新建标签")).toHaveAttribute("data-active");
  await page.keyboard.press("Tab");
  await expect(panel.getByRole("button", { name: "返回" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(panel).toHaveCount(0);
  await expect(menu(page, "标签")).toBeFocused();
  await page.keyboard.press("Enter");
  await panel.getByRole("textbox", { name: "名称" }).fill("印刷");
  await page.keyboard.press("Enter");
  await expect(menu(page, "标签")).toHaveCount(0);
  await expect(picked).toHaveText("印刷");
  await expect(tags).toBeFocused();
});

test("the mouse opens a panel beside a menu and stays in it", async ({ page }) => {
  await button(page, "标签").click();
  await item(page, "新建标签").hover();
  const panel = page.getByRole("dialog", { name: "新建标签" });
  await expect(panel).toBeVisible();
  await panel.getByRole("textbox", { name: "名称" }).click();
  await page.keyboard.type("印刷");
  await panel.getByRole("button", { name: "新建" }).click();
  await expect(page.getByRole("status", { name: "标签" })).toHaveText("印刷");
});

for (const side of ["below", "above"]) {
  test(`a panel that grows stays inside the window, ${side} its button`, async ({ page }) => {
    const opener = button(page, "条件");
    // Room for the panel as it opens, on one side only.
    const { top, bottom } = await opener.evaluate(
      (each, free) => {
        each.style.position = "fixed";
        each.style.bottom = `${free}px`;
        return each.getBoundingClientRect().toJSON();
      },
      side === "below" ? 130 : 20,
    );
    await opener.click();
    const panel = page.getByRole("dialog", { name: "条件" });
    const box = () => panel.evaluate((each) => each.getBoundingClientRect().toJSON());
    await expect(panel).toBeVisible();
    if (side === "below") expect((await box()).top).toBeGreaterThan(bottom);
    else expect((await box()).bottom).toBeLessThan(top);
    const before = await box();
    await page.waitForTimeout(250);
    await panel.getByRole("button", { name: "添加" }).click();
    // It grows away from its button for as long as there is room.
    if (side === "above") {
      await expect.poll(async () => (await box()).height).toBeGreaterThan(before.height);
      expect(Math.round((await box()).bottom)).toBe(Math.round(top) - 6);
    }
    for (let i = 0; i < 20; i += 1) {
      await panel
        .getByRole("button", { name: "添加" })
        .evaluate((element: HTMLElement) => element.click());
    }
    await expect
      .poll(async () => {
        const { top: first, bottom: end } = await box();
        return first >= 8 && end <= (page.viewportSize()?.height ?? 0) - 8;
      })
      .toBe(true);
  });
}

test("a key that is held with the mouse is no sign of the keyboard", async ({ page }) => {
  await button(page, "新建").click();
  await page.keyboard.down("Shift");
  // Closes the menu without a press.
  await page.setViewportSize({ width: 1200, height: 800 });
  await expect(menu(page, "新建")).toHaveCount(0);
  await expect(button(page, "新建")).toBeFocused();
  expect(await button(page, "新建").evaluate((each) => each.matches(":focus-visible"))).toBe(false);
  await page.keyboard.up("Shift");
});
