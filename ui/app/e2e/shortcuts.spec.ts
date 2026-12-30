import { expect, type Locator, type Page, test } from "@playwright/test";

/** Opens the page of the settings; other states add commands of features still to come. */
async function start(page: Page, query: Record<string, string> = {}) {
  await open(page, { settings: "shortcuts.keyboard", ...query });
  await expect(settings(page).getByRole("tab", { selected: true })).toBeFocused();
}
async function open(page: Page, query: Record<string, string> = {}) {
  const all = { page: "folder", path: "D:\\工作", now: "2026-12-30T11:00", ...query };
  await page.goto(`/?${new URLSearchParams(all)}`);
  await page.locator("#folder-row-0").waitFor();
}
const settings = (page: Page) => page.getByRole("dialog", { name: /^(设置|Settings)$/ });
const list = (page: Page) =>
  page.getByRole("dialog", { name: /^(键盘快捷键|Keyboard shortcuts)$/ });
const find = (page: Page) => settings(page).getByRole("textbox", { name: "按名称查找" });
const row = (page: Page, id: string) => page.locator(`[id="${id}"]`);
const keys = (at: Locator) => at.locator("kbd");
const edit = (at: Locator) => at.getByRole("button", { name: "修改快捷键" });
const field = (at: Locator) => at.getByRole("button", { name: /的新快捷键$/ });
const scheme = (page: Page) => settings(page).getByRole("combobox", { name: "方案" });
const rows = (page: Page) => settings(page).locator("section [id$='.name']");
const picture = (page: Page, name: string) =>
  page.screenshot({ animations: "disabled", path: `test-results/screenshots/${name}.png` });

/** Gives a command another shortcut. */
async function record(at: Locator, combination: string) {
  await edit(at).click();
  await at.page().keyboard.press(combination);
}
async function choose(page: Page, name: string) {
  await scheme(page).click();
  await page.getByRole("option", { name }).click();
}

test.use({ locale: "zh-CN", colorScheme: "light" });

test("a new shortcut works at once, everywhere, and after a new start", async ({ page }) => {
  await start(page);
  const refresh = row(page, "folder.refresh");
  await edit(refresh).focus();
  await page.keyboard.press("Enter");
  await expect(field(refresh)).toBeFocused();
  await expect(field(refresh)).toHaveAccessibleDescription("按 Esc 取消，按 Backspace 清除");
  // It belongs to a command of the window, which does not run.
  await page.keyboard.press("Control+Shift+y");
  await expect(keys(refresh)).toHaveText("CtrlShiftY");
  await expect(edit(refresh)).toBeFocused();
  await expect(scheme(page)).toHaveText("自定义方案");
  await page.reload();
  await expect(keys(refresh)).toHaveText("CtrlShiftY");
  await page.keyboard.press("Escape");
  await expect(settings(page)).toBeHidden();
  const button = page.getByRole("button", { name: "刷新", exact: true });
  await expect(button).toHaveAttribute("data-tip-keys", "Ctrl+Shift+Y");
});

test("buttons behind the settings follow without a new start", async ({ page }) => {
  await start(page);
  await record(row(page, "frame.closeTab"), "Control+Shift+y");
  await expect(keys(row(page, "frame.closeTab"))).toHaveText("CtrlShiftY");
  await expect(page.locator("[data-tip-keys='Ctrl+Shift+Y']").first()).toBeAttached();
  await expect(page.locator("[data-tip-keys='Ctrl+W']")).toHaveCount(0);
});

test("no command runs while a shortcut is recorded", async ({ page }) => {
  await start(page);
  const refresh = row(page, "folder.refresh");
  await edit(refresh).click();
  await page.keyboard.press("Control+t");
  await expect(refresh).toContainText("此快捷键已用于“新建标签页”。保存后，原有设置将被替换。");
  await expect(refresh.getByRole("button", { name: "保存" })).toBeFocused();
  await picture(page, "shortcuts-conflict");
  await refresh.getByRole("button", { name: "取消" }).click();
  await expect(keys(refresh)).toHaveText("F5");
  await expect(edit(refresh)).toBeFocused();
  await expect(page.locator("[data-area=tabs]").getByRole("tab")).toHaveCount(1);
});

test("saved, the other command loses only the shared shortcut", async ({ page }) => {
  await start(page);
  const refresh = row(page, "folder.refresh");
  const search = row(page, "search.open");
  await record(refresh, "Control+k");
  await expect(refresh).toContainText("“搜索文件和命令”");
  await page.keyboard.press("Enter");
  await expect(keys(refresh)).toHaveText("CtrlK");
  await expect(edit(refresh)).toBeFocused();
  await expect(keys(search)).toHaveText("CtrlF");
  await record(refresh, "Control+w");
  await page.keyboard.press("Enter");
  await expect(row(page, "frame.closeTab")).toContainText("未设置");
});

test("a shortcut is no conflict where the other command does not work", async ({ page }) => {
  await start(page, { state: "every-shortcut" });
  const rotate = row(page, "sample.rotateImage");
  await record(rotate, "Control+t");
  await expect(keys(rotate)).toHaveText("CtrlT");
  await expect(keys(row(page, "frame.newTab"))).toHaveText("CtrlT");
  await record(rotate, "Control+Alt+j");
  await expect(keys(rotate)).toHaveText("CtrlAltJ");
  const next = row(page, "sample.nextImage");
  await record(next, "Control+Alt+j");
  await expect(next).toContainText("“旋转”");
});

test("what cannot be a shortcut is refused, and recording goes on", async ({ page }) => {
  await start(page);
  const refresh = row(page, "folder.refresh");
  await edit(refresh).click();
  for (const key of ["g", "Enter", "Delete", "Shift+Space", "ArrowUp"]) {
    await page.keyboard.press("Alt+F4");
    await expect(refresh).toContainText("此快捷键由 Windows 保留，请使用其他组合。");
    await page.keyboard.press(key);
    await expect(refresh).toContainText("快捷键须包含 Ctrl、Alt 或功能键");
    await expect(field(refresh)).toBeFocused();
  }
  await page.keyboard.press("Control+CapsLock");
  await expect(refresh).toContainText("此按键不能用于快捷键，请使用其他按键。");
  await page.keyboard.press("Escape");
  await expect(settings(page)).toBeVisible();
  await expect(keys(refresh)).toHaveText("F5");
  // One for the search from everywhere would be refused here.
  await record(refresh, "Shift+F9");
  await expect(keys(refresh)).toHaveText("ShiftF9");
});

test("only the first of several shortcuts changes, and all can be cleared", async ({ page }) => {
  await start(page);
  const search = row(page, "search.open");
  await record(search, "Control+Shift+k");
  await keys(search).hover();
  await expect(page.getByText("Ctrl Shift K / Ctrl F / Ctrl E / F3")).toBeVisible();
  await edit(search).click();
  await page.keyboard.press("Backspace");
  await expect(search).toContainText("未设置");
  await expect(edit(search)).toBeFocused();
  // With its default again, all are back.
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await expect(search.getByRole("button", { name: "恢复默认" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(keys(search)).toHaveText("CtrlK");
  await expect(edit(search)).toBeFocused();
  await expect(scheme(page)).toHaveText("GoodFiles 默认方案");
  await edit(search).click();
  await expect(search.getByRole("button", { name: "恢复默认" })).toHaveCount(0);
});

test("a default that another command has by now is a conflict", async ({ page }) => {
  await start(page);
  const refresh = row(page, "folder.refresh");
  const close = row(page, "frame.closeTab");
  await record(refresh, "F9");
  await record(close, "F5");
  await expect(keys(close)).toHaveText("F5");
  await edit(refresh).click();
  await refresh.getByRole("button", { name: "恢复默认" }).click();
  await expect(refresh).toContainText("“关闭标签页”");
  await refresh.getByRole("button", { name: "保存" }).click();
  await expect(keys(refresh)).toHaveText("F5");
  await expect(close).toContainText("未设置");
});

test("the default scheme keeps the changes, and restoring deletes them", async ({ page }) => {
  await start(page);
  const refresh = row(page, "folder.refresh");
  const restore = row(page, "shortcuts.restore").getByRole("button").first();
  await expect(restore).toHaveAttribute("aria-disabled", "true");
  await expect(restore).toHaveAccessibleDescription("快捷键均为默认设置。");
  await scheme(page).click();
  await expect(page.getByRole("option")).toHaveText(["GoodFiles 默认方案"]);
  await page.keyboard.press("Escape");
  await record(refresh, "F9");
  await choose(page, "GoodFiles 默认方案");
  await expect(keys(refresh)).toHaveText("F5");
  await choose(page, "自定义方案");
  await expect(keys(refresh)).toHaveText("F9");
  await restore.click();
  const question = page.getByRole("dialog", { name: "恢复默认快捷键？" });
  await expect(question).toHaveCSS("width", "500px");
  await expect(question.getByRole("button", { name: "恢复默认" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(question).toBeHidden();
  await expect(keys(refresh)).toHaveText("F9");
  await expect(restore).toBeFocused();
  await restore.click();
  await question.getByRole("button", { name: "恢复默认" }).click();
  await expect(keys(refresh)).toHaveText("F5");
  await expect(restore).toBeFocused();
  await expect(scheme(page)).toHaveText("GoodFiles 默认方案");
  await page.reload();
  await expect(keys(refresh)).toHaveText("F5");
});

test("a change that cannot be stored returns", async ({ page }) => {
  await start(page, { state: "settings-full" });
  const refresh = row(page, "folder.refresh");
  await record(refresh, "F9");
  await expect(settings(page).getByRole("alert")).toContainText("设置未能保存");
  await expect(keys(refresh)).toHaveText("F5");
  await expect(scheme(page)).toHaveText("GoodFiles 默认方案");
});

test("names are found by their first letters", async ({ page }) => {
  await start(page);
  await find(page).fill("bqy");
  await expect(rows(page)).toHaveText([
    "切换标签页",
    "切换到上一个标签页",
    "新建标签页",
    "关闭标签页",
  ]);
  await expect(settings(page).getByRole("heading", { level: 3 })).toHaveText([
    "导航",
    "窗口与标签页",
  ]);
  await find(page).fill("打印机");
  await expect(settings(page).getByText("没有匹配的快捷键")).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(find(page)).toHaveValue("");
  await expect(rows(page).first()).toBeVisible();
  await expect(settings(page)).toBeVisible();
});

test("a pressed combination finds its command and does not run it", async ({ page }) => {
  await start(page);
  await find(page).focus();
  await page.keyboard.press("Control+t");
  await expect(rows(page)).toHaveText(["新建标签页"]);
  await expect(keys(row(page, "shortcuts.find"))).toHaveText("CtrlT");
  await picture(page, "shortcuts-find-keys");
  await expect(page.locator("[data-area=tabs]").getByRole("tab")).toHaveCount(1);
  // Not the search of the settings either; and one that is not shown is found as well.
  await page.keyboard.press("Control+f");
  await expect(rows(page)).toHaveText(["搜索文件和命令"]);
  await expect(find(page)).toBeFocused();
  await page.keyboard.press("F5");
  await expect(rows(page)).toHaveText(["刷新"]);
  await page.keyboard.press("Control+Alt+f");
  await expect(rows(page)).toHaveText(["在任何应用中搜索"]);
  await page.keyboard.press("Control+Alt+F9");
  await expect(settings(page).getByText("没有匹配的快捷键")).toBeVisible();
  // What is typed takes its place.
  await page.keyboard.type("刷");
  await expect(find(page)).toHaveValue("刷");
  await expect(rows(page)).toHaveText(["刷新"]);
  await page.keyboard.press("F6");
  await page.keyboard.press("Backspace");
  await expect(find(page)).toHaveValue("");
  await expect(rows(page).nth(5)).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(scheme(page)).toBeFocused();
});

test("the search from any application is the one of the general settings", async ({ page }) => {
  await start(page);
  const global = row(page, "globalSearch");
  await expect(keys(global)).toHaveText("CtrlAltF");
  await record(global, "F9");
  await expect(global).toContainText("全局快捷键须包含 Ctrl 或 Alt");
  await page.keyboard.press("Control+Alt+g");
  await expect(global).toContainText("此快捷键已被其他应用占用，请使用其他组合。");
  await page.keyboard.press("Control+Alt+k");
  await expect(keys(global)).toHaveText("CtrlAltK");
  await settings(page).getByRole("tab", { name: "常规" }).click();
  await expect(keys(row(page, "settings.general.globalShortcut"))).toHaveText("CtrlAltK");
  await settings(page).getByRole("tab", { name: "键盘快捷键" }).click();
  // Alone it is a reason to restore the defaults, too.
  await settings(page).getByRole("button", { name: "恢复默认" }).click();
  await expect(page.getByRole("dialog", { name: "恢复默认快捷键？" })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(keys(global)).toHaveText("CtrlAltF");
});

test("a command and the search from any application cannot share", async ({ page }) => {
  await start(page);
  const global = row(page, "globalSearch");
  const refresh = row(page, "folder.refresh");
  await record(global, "Control+/");
  await expect(global).toContainText("“查看键盘快捷键”");
  await page.keyboard.press("Enter");
  await expect(keys(global)).toHaveText("Ctrl/");
  await expect(row(page, "shortcuts.open")).toContainText("未设置");
  // These keys never reach the page; the host tells about them.
  await record(refresh, "Control+/");
  await expect(refresh).toContainText("“在任何应用中搜索”");
  await page.keyboard.press("Enter");
  await expect(keys(refresh)).toHaveText("Ctrl/");
  await expect(global).toContainText("未设置");
});

test("a shortcut that another application has is marked", async ({ page }) => {
  await start(page, { state: "shortcut-taken" });
  const global = row(page, "globalSearch");
  await expect(global).toContainText("与其他应用的全局快捷键冲突，可能无法使用。");
  await expect(global).toHaveCSS("height", "58px");
  await global.getByRole("button", { name: "重新设置" }).click();
  await expect(field(global)).toBeFocused();
});

test("recording changes nothing in the other rows", async ({ page }) => {
  await start(page, { state: "every-shortcut" });
  await expect(rows(page).nth(40)).toBeAttached();
  await page.evaluate(() => {
    const seen = { count: 0 };
    Object.assign(window, { seen });
    const observer = new MutationObserver((all) => {
      seen.count += all.filter(
        ({ target }) => !(target as Element).closest?.('[id="folder.refresh"]'),
      ).length;
    });
    for (const section of document.querySelectorAll("#settings-panel section")) {
      observer.observe(section, { subtree: true, childList: true, attributes: true });
    }
  });
  await record(row(page, "folder.refresh"), "F9");
  await expect(keys(row(page, "folder.refresh"))).toHaveText("F9");
  expect(
    await page.evaluate(() => (window as unknown as { seen: { count: number } }).seen),
  ).toEqual({ count: 0 });
});

for (const width of [1280, 800])
  test(`the tools stay in place, and nothing with the keyboard is under them, ${width}`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 600 });
    await start(page);
    await expect(settings(page)).toHaveCSS("transform", "none");
    const top = async () => (await find(page).boundingBox())?.y;
    const before = await top();
    const last = edit(row(page, "folder.sortBySize"));
    await last.focus();
    expect(await top()).toBe(before);
    for (let i = 0; i < 15; i++) {
      await page.keyboard.press("Shift+Tab");
      const seen = await page.evaluate(() => {
        const box = document.activeElement?.getBoundingClientRect();
        const at = box && document.elementFromPoint(box.x + box.width / 2, box.y + 1);
        return document.activeElement?.contains(at ?? null);
      });
      expect(seen).toBe(true);
    }
    expect(await top()).toBe(before);
  });

test("in a narrow window the search has a line of its own", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 560 });
  await start(page);
  const [search, choice] = [await find(page).boundingBox(), await scheme(page).boundingBox()];
  expect((choice?.y ?? 0) - (search?.y ?? 0)).toBeGreaterThan(36);
  const wide = await page
    .locator("#settings-panel [data-scroll-area]")
    .evaluate((each) => each.scrollWidth - each.clientWidth);
  expect(wide).toBe(0);
});

test("the settings search finds the page, the schemes and the way back", async ({ page }) => {
  await open(page, { settings: "settings.appearance" });
  const search = settings(page).getByRole("combobox", { name: "搜索设置" });
  const results = page.getByRole("option");
  for (const [text, result] of [
    ["方案", "方案键盘快捷键"],
    ["恢复默认", "恢复默认键盘快捷键"],
    ["键盘", "键盘快捷键设置"],
  ] as const) {
    await search.fill(text);
    await expect(results.filter({ hasText: result }).first()).toBeVisible();
  }
  // Commands are looked for on the page itself.
  await search.fill("新建标签页");
  await expect(settings(page).getByText("没有与“新建标签页”匹配的设置")).toBeVisible();
  await search.fill("方案");
  await results.first().click();
  await expect(scheme(page)).toBeFocused();
});

test.describe("the list", () => {
  test("opens once, takes the keyboard and gives it back", async ({ page }) => {
    await open(page);
    await page.getByRole("grid").focus();
    await page.keyboard.press("Control+/");
    await expect(list(page)).toBeVisible();
    await expect(list(page).getByRole("region")).toBeFocused();
    await page.keyboard.press("Control+/");
    await expect(page.locator("dialog[open]")).toHaveCount(1);
    for (const name of ["自定义", "关闭"]) {
      await page.keyboard.press("Tab");
      await expect(list(page).getByRole("button", { name })).toBeFocused();
    }
    await page.keyboard.press("Tab");
    await expect(list(page).getByRole("region")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(list(page)).toBeHidden();
    await expect(page.getByRole("grid")).toBeFocused();
    await page.keyboard.press("Control+/");
    await expect(list(page)).toBeVisible();
    await page.mouse.click(20, 400);
    await expect(list(page)).toBeHidden();
  });

  test("is read when it is asked for, not at the start", async ({ page }) => {
    const read: string[] = [];
    page.on("request", (request) => read.push(request.url()));
    await open(page);
    expect(read.filter((url) => /sheet-|page-/.test(url))).toEqual([]);
    await page.keyboard.press("Control+/");
    await expect(list(page)).toBeVisible();
  });

  test("leads to the settings, ready to search", async ({ page }) => {
    await open(page);
    await page.keyboard.press("Control+/");
    await list(page).getByRole("button", { name: "自定义" }).click();
    await expect(find(page)).toBeFocused();
    await expect(list(page)).toBeHidden();
  });

  test("shows what has been changed, and nothing without a shortcut", async ({ page }) => {
    await start(page);
    await record(row(page, "folder.refresh"), "F9");
    await edit(row(page, "frame.closeTab")).click();
    await page.keyboard.press("Backspace");
    await expect(row(page, "frame.closeTab")).toContainText("未设置");
    await page.keyboard.press("Escape");
    await expect(settings(page)).toBeHidden();
    await page.keyboard.press("Control+/");
    const line = (name: string) => list(page).locator("dl > div", { hasText: name });
    await expect(line("刷新").locator("kbd")).toHaveText("F9");
    await expect(line("后退 / 前进").locator("kbd")).toHaveText(["Alt←", "Alt→"]);
    await expect(line("关闭标签页")).toHaveCount(0);
    await expect(line("按名称排序")).toHaveCount(0);
  });

  test("runs from the command bar", async ({ page }) => {
    await open(page);
    await page.keyboard.press("Control+k");
    await page.keyboard.type("查看键盘");
    await expect(page.getByRole("option", { name: /查看键盘快捷键/ }).first()).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(list(page)).toBeVisible();
  });

  for (const { width, height, size, columns } of [
    { width: 1920, height: 1080, size: [1180, 620], columns: 3 },
    { width: 1280, height: 720, size: [1180, 620], columns: 3 },
    { width: 1084, height: 720, size: [1052, 620], columns: 3 },
    { width: 1083, height: 720, size: [1051, 620], columns: 2 },
    { width: 800, height: 560, size: [768, 528], columns: 2 },
    { width: 740, height: 560, size: [708, 528], columns: 2 },
    { width: 739, height: 560, size: [707, 528], columns: 1 },
  ]) {
    test(`has ${columns} columns at ${width} × ${height}`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await open(page, { state: "shortcut-list" });
      await expect(list(page).getByRole("heading", { name: "图片查看" })).toBeAttached();
      const drawn = await list(page).evaluate((element) => {
        const { offsetWidth, offsetHeight } = element as HTMLElement;
        return [offsetWidth, offsetHeight];
      });
      expect(drawn).toEqual(size);
      const headings = await list(page)
        .getByRole("heading", { level: 3 })
        .evaluateAll((all) =>
          all.map((each) => {
            const { x, y } = each.getBoundingClientRect();
            return { name: each.textContent, x: Math.round(x), y: Math.round(y) };
          }),
        );
      const places = [...new Set(headings.map(({ x }) => x))].toSorted((a, b) => a - b);
      expect(places).toHaveLength(columns);
      const first = headings.filter(({ x }) => x === places[0]).toSorted((a, b) => a.y - b.y);
      const names = [
        "导航,窗口与标签页,文件操作,搜索与命令,视图,图片查看",
        "导航,窗口与标签页,搜索与命令,视图,图片查看",
        "导航,窗口与标签页",
      ];
      expect(first.map(({ name }) => name).join()).toBe(names[columns - 1]);
    });
  }

  test("scrolls with the arrow keys", async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 560 });
    await open(page, { state: "shortcut-list" });
    await expect(list(page).getByRole("region")).toBeFocused();
    await page.keyboard.press("PageDown");
    const area = list(page).locator("[data-scroll-area]");
    await expect.poll(() => area.evaluate((each) => each.scrollTop)).toBeGreaterThan(100);
  });
});
