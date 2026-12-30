import { expect, type Locator, test } from "@playwright/test";

const sheet = (extra: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ sheet: "controls", lang: "zh-CN", theme: "light", ...extra })}`;

const style = (locator: Locator, name: string, pseudo?: string) =>
  locator.evaluate(
    (element, [name, pseudo]) => getComputedStyle(element, pseudo).getPropertyValue(name as string),
    [name, pseudo] as const,
  );

test.beforeEach(async ({ page }) => {
  await page.goto(sheet());
  await expect(page.getByRole("main")).toBeVisible();
});

test("what is not available can be reached, but does nothing", async ({ page }) => {
  const before = await page.getByRole("main").innerHTML();
  const all = page.locator("[aria-disabled]");
  // A button of each kind, a switch, boxes, a choice, a segment, a slider and a field.
  expect(await all.count()).toBeGreaterThan(9);
  for (const each of await all.all()) {
    await each.focus();
    await expect(each).toBeFocused();
    await page.keyboard.press("Space");
    await page.keyboard.press("Enter");
    if ((await each.getAttribute("type")) === "range")
      await page.keyboard.press("Shift+ArrowRight");
    await each.dispatchEvent("click");
    await each.dispatchEvent("dblclick");
  }
  await expect(page.getByRole("status", { name: "误触发次数" })).toHaveText("0");
  expect(await page.getByRole("main").innerHTML()).toBe(before);
  await expect(page.getByRole("button", { name: "排序方式" }).last()).toHaveAccessibleDescription(
    "此位置为只读，无法新建文件夹",
  );
});

test("a busy button keeps its width and cannot be pressed twice", async ({ page }) => {
  const button = page.getByRole("button", { name: "新建文件夹" }).first();
  const before = await button.boundingBox();
  await button.click();
  await expect(button).toHaveAttribute("aria-busy", "true");
  expect(await button.boundingBox()).toEqual(before);
  // Work that is done at once shows no ring.
  const ring = button.locator("svg + span");
  expect(await style(ring, "animation-delay")).toContain("0.3s");
  await button.click();
  await expect(button).toHaveAttribute("aria-busy", "true");
});

test("the arrow keys choose a segment, and Tab leaves the control", async ({ page }) => {
  const group = page.getByRole("radiogroup", { name: "查看方式" });
  const list = group.getByRole("radio", { name: "列表" });
  const gallery = group.getByRole("radio", { name: "图库" });
  await list.focus();
  await page.keyboard.press("ArrowRight");
  await expect(gallery).toBeFocused();
  await expect(gallery).toBeChecked();
  await expect(list).not.toBeChecked();
  // Goes past the one that is not available, but shows it.
  await page.keyboard.press("ArrowRight");
  await expect(group.getByRole("radio", { name: "不可用" })).toBeFocused();
  await expect(gallery).toBeChecked();
  await page.keyboard.press("ArrowRight");
  await expect(list).toBeChecked();
  // The way back in the window, not a choice.
  await page.keyboard.press("Alt+ArrowRight");
  await expect(list).toBeChecked();
  await page.keyboard.press("Tab");
  await expect(group.locator(":focus")).toHaveCount(0);
});

test("a box that stands for several chooses all, then none", async ({ page }) => {
  const all = page.getByRole("checkbox", { name: "全部文件类型" });
  const documents = page.getByRole("checkbox", { name: "文档" });
  await expect(all).toHaveJSProperty("indeterminate", true);
  await all.press("Space");
  await expect(documents).toBeChecked();
  await expect(all).toBeChecked();
  await all.press("Space");
  await expect(documents).not.toBeChecked();
  await expect(all).toHaveJSProperty("indeterminate", false);
  await documents.press("Space");
  await expect(all).toHaveJSProperty("indeterminate", true);
});

test("a switch changes with the keyboard, once for a key that is held", async ({ page }) => {
  const toggle = page.getByRole("switch", { name: "显示隐藏的项目" });
  await expect(toggle).toBeChecked();
  await page.getByText("显示隐藏的项目").click();
  await expect(toggle).not.toBeChecked();
  await page.getByText("显示隐藏的项目").click();
  await toggle.focus();
  await page.keyboard.down("Enter");
  await page.keyboard.down("Enter");
  await page.keyboard.up("Enter");
  await expect(toggle).not.toBeChecked();
  await page.keyboard.press("Space");
  await expect(toggle).toBeChecked();
});

test("a slider moves by one, with Shift by ten, and a double-click resets it", async ({ page }) => {
  const slider = page.getByRole("slider", { name: "亮度" });
  await slider.focus();
  await page.keyboard.press("ArrowRight");
  await expect(slider).toHaveValue("-19");
  await page.keyboard.press("Shift+ArrowLeft");
  await expect(slider).toHaveValue("-29");
  await slider.dblclick();
  await expect(slider).toHaveValue("0");
  await page.keyboard.press("End");
  await page.keyboard.press("Shift+ArrowUp");
  await expect(slider).toHaveValue("100");
});

test("what takes longer waits until the key or the mouse is let go", async ({ page }) => {
  const slider = page.getByRole("slider", { name: "缩略图大小" });
  const applied = page.getByRole("status", { name: "已应用的大小" });
  await slider.focus();
  await page.keyboard.down("ArrowRight");
  await page.keyboard.down("ArrowRight");
  await expect(slider).toHaveValue("5");
  await expect(applied).toHaveText("3");
  await page.keyboard.up("ArrowRight");
  await expect(applied).toHaveText("5");
  const box = await slider.boundingBox();
  if (!box) throw new Error("No slider");
  await page.mouse.move(box.x + 2, box.y + box.height / 2);
  await page.mouse.down();
  await expect(slider).toHaveValue("1");
  await expect(applied).toHaveText("5");
  await page.mouse.up();
  await expect(applied).toHaveText("1");
});

test("an input method can end its composition with Enter", async ({ page }) => {
  const field = page.getByRole("textbox", { name: "搜索" });
  await field.focus();
  const client = await page.context().newCDPSession(page);
  await client.send("Input.imeSetComposition", {
    text: "bao gao",
    selectionStart: 7,
    selectionEnd: 7,
  });
  await expect(field).toHaveValue("bao gao");
  await field.dispatchEvent("keydown", { key: "Enter", isComposing: true });
  await expect(page.getByText("bao gao", { exact: true })).toHaveCount(0);
  await client.send("Input.insertText", { text: "报告" });
  await expect(field).toHaveValue("报告");
  await expect(page.getByText("报告", { exact: true })).toHaveCount(0);
  await field.press("Enter");
  await expect(page.getByText("报告", { exact: true })).toBeVisible();
});

test("emptying a field keeps the keyboard in it", async ({ page }) => {
  const field = page.getByRole("textbox", { name: "搜索" });
  await field.fill("报告");
  await field.evaluate((element) => {
    element.onblur = () => document.body.setAttribute("data-lost", "");
  });
  await page.getByRole("button", { name: "清除" }).click();
  // Not even for a moment: a panel around it could take that as the end.
  await expect(page.locator("body")).not.toHaveAttribute("data-lost");
  await expect(field).toHaveValue("");
  await expect(field).toBeFocused();
  await page.keyboard.type("x");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await expect(field).toHaveValue("");
  await expect(field).toBeFocused();
});

test("the reason stands with the field while its content is wrong", async ({ page }) => {
  const field = page.getByRole("textbox", { name: "名称" }).nth(1);
  await expect(field).toHaveAccessibleDescription(/名称不能包含下列字符/);
  await expect(field).toHaveAttribute("aria-invalid", "true");
  await field.fill("2026-12");
  await expect(field).not.toHaveAttribute("aria-invalid");
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("everything can be reached with Tab, and shows where the keyboard is", async ({ page }) => {
  const seen = new Set<string>();
  for (let step = 0; step < 60; step++) {
    await page.keyboard.press("Tab");
    const at = await page.evaluate(() => {
      const element = document.activeElement as HTMLInputElement;
      if (element === document.body) return null;
      const shown = [element, element.nextElementSibling, element.parentElement].some(
        (each) => each && getComputedStyle(each).outlineStyle !== "none",
      );
      // Those of fields and sliders are drawn by the parts, see the next test.
      const ring = element.matches("input[type=text], input[type=range]");
      const name = element.getAttribute("aria-label") ?? element.textContent;
      const all = [...document.querySelectorAll("*")];
      return { id: `${all.indexOf(element)} ${name}`, visible: shown || ring };
    });
    if (!at) break;
    expect(at.visible, at.id).toBe(true);
    seen.add(at.id);
  }
  // One stop for each group of radio buttons.
  const stops = await page
    .locator("button:not([tabindex='-1']), input:not([type=radio]), input[type=radio]:checked")
    .count();
  expect(seen.size).toBe(stops);
});

test("fields and sliders look different with the keyboard in them", async ({ page }) => {
  const field = page.getByRole("textbox", { name: "名称" }).first().locator("..");
  const slider = page.getByRole("slider", { name: "亮度" });
  for (const each of [field, slider]) {
    await each.hover();
    const before = await each.screenshot({ animations: "disabled", caret: "hide" });
    await (each === field ? each.locator("input") : each).focus();
    await page.keyboard.press("Shift");
    expect(await each.screenshot({ animations: "disabled", caret: "hide" })).not.toEqual(before);
  }
});

test("a tag can be pressed", async ({ page }) => {
  await page.getByRole("button", { name: "已完成" }).click();
  await expect(page.getByRole("status", { name: "已打开的标签" })).toHaveText("已完成");
});

test("a filter does not come and go while Enter is held", async ({ page }) => {
  const chip = page.getByRole("button", { name: "当前文件夹" });
  await chip.focus();
  await page.keyboard.down("Enter");
  await page.keyboard.down("Enter");
  await page.keyboard.up("Enter");
  await expect(chip).toHaveAttribute("aria-pressed", "false");
});

test("progress and choices can be told apart in high contrast", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  const bar = page.getByRole("progressbar", { name: "正在复制" });
  const fill = bar.locator("span");
  expect(await style(bar, "border-top-style")).toBe("solid");
  expect(await style(fill, "background-color")).not.toBe(await style(bar, "background-color"));
  const mark = page.getByRole("radio", { name: "列表" }).first().locator("[data-mark]");
  expect(await style(mark, "outline-style")).toBe("solid");
});
