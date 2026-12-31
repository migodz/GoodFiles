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
  await expect(
    page.getByText("Ctrl Shift K / Ctrl F / Ctrl E / F3", { exact: true }),
  ).toBeVisible();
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
    "切换到下一个标签页",
    "切换到上一个标签页",
    "新建标签页",
    "关闭标签页",
    "在标签栏中切换标签页",
  ]);
  await expect(settings(page).getByRole("status").filter({ hasText: "找到" })).toHaveText(
    "找到 5 项结果",
  );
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

test("a change starts from what is shown, and what was kept can return", async ({ page }) => {
  await start(page);
  const refresh = row(page, "folder.refresh");
  const close = row(page, "frame.closeTab");
  const add = row(page, "frame.newTab");
  await record(refresh, "Control+Alt+j");
  await record(close, "Backspace");
  await choose(page, "GoodFiles 默认方案");
  // Kept, but not in use: free for another command.
  await record(add, "Control+Alt+j");
  await expect(keys(add)).toHaveText("CtrlAltJ");
  await expect(keys(refresh)).toHaveText("F5");
  await expect(keys(close)).toHaveText("CtrlW");
  await expect(scheme(page)).toHaveText("自定义方案");
  const notice = settings(page).getByRole("log");
  await expect(notice).toContainText("原有的自定义快捷键已被替换");
  await picture(page, "shortcuts-replaced");
  await notice.getByRole("button", { name: "撤销" }).click();
  await expect(keys(add)).toHaveText("CtrlT");
  await expect(scheme(page)).toHaveText("GoodFiles 默认方案");
  await choose(page, "自定义方案");
  await expect(keys(refresh)).toHaveText("CtrlAltJ");
  await expect(close).toContainText("未设置");
});

test("the search from any application does not change the scheme", async ({ page }) => {
  await start(page);
  const refresh = row(page, "folder.refresh");
  await record(refresh, "Control+Alt+j");
  await choose(page, "GoodFiles 默认方案");
  await record(row(page, "globalSearch"), "Control+Alt+j");
  await expect(keys(row(page, "globalSearch"))).toHaveText("CtrlAltJ");
  await expect(edit(row(page, "globalSearch"))).toBeFocused();
  await expect(scheme(page)).toHaveText("GoodFiles 默认方案");
  await expect(keys(refresh)).toHaveText("F5");
  // Only the change of the scheme makes them the same, and nobody could be asked before.
  await choose(page, "自定义方案");
  await expect(refresh).toContainText("Ctrl Alt J 已用于“在任何应用中搜索”，对此命令无效。");
  await refresh.getByRole("button", { name: "重新设置" }).click();
  await page.keyboard.press("F9");
  await expect(keys(refresh)).toHaveText("F9");
  await expect(edit(refresh)).toBeFocused();
});

test("one that no longer works is marked, and named nowhere else", async ({ page }) => {
  await start(page);
  const global = row(page, "globalSearch");
  const sidebar = row(page, "frame.toggleSidebar");
  const named = page.locator("[data-tip-keys='Ctrl+B']");
  await expect(named.first()).toBeAttached();
  await record(global, "Control+b");
  await page.keyboard.press("Enter");
  await expect(sidebar).toContainText("未设置");
  await choose(page, "GoodFiles 默认方案");
  await expect(sidebar).toContainText("Ctrl B 已用于“在任何应用中搜索”，对此命令无效。");
  await expect(sidebar).toHaveCSS("height", "58px");
  await expect(keys(sidebar)).toHaveText("CtrlB");
  await expect(named).toHaveCount(0);
  await sidebar.scrollIntoViewIfNeeded();
  await picture(page, "shortcuts-without-effect");
  await page.keyboard.press("Escape");
  await expect(settings(page)).toBeHidden();
  await page.keyboard.press("Control+/");
  await expect(list(page).getByText("在任何应用中搜索")).toBeVisible();
  await expect(list(page).getByText("显示或隐藏侧栏")).toHaveCount(0);
});

test("the shortcuts that count are the ones shown", async ({ page }) => {
  await start(page);
  const shown = row(page, "shortcuts.open");
  const global = row(page, "globalSearch");
  await record(shown, "F8");
  await choose(page, "GoodFiles 默认方案");
  await record(global, "Control+/");
  await expect(global).toContainText("“查看键盘快捷键”");
  await page.keyboard.press("Enter");
  await expect(keys(global)).toHaveText("Ctrl/");
  await expect(shown).toContainText("未设置");
});

test("everything that loses a shortcut is named", async ({ page }) => {
  await start(page);
  const search = row(page, "search.open");
  const refresh = row(page, "folder.refresh");
  await record(search, "Backspace");
  await expect(search).toContainText("未设置");
  await record(refresh, "Control+k");
  await record(row(page, "frame.closeTab"), "F3");
  await record(row(page, "globalSearch"), "Control+e");
  await expect(keys(row(page, "globalSearch"))).toHaveText("CtrlE");
  await edit(search).click();
  await search.getByRole("button", { name: "恢复默认" }).click();
  await expect(search).toContainText("“刷新”、“在任何应用中搜索”和“关闭标签页”");
  await expect(keys(search)).toHaveText(["CtrlK", "CtrlE", "F3"]);
  await picture(page, "shortcuts-several-conflicts");
  await page.keyboard.press("Enter");
  await expect(keys(search)).toHaveText(["CtrlK"]);
  for (const id of ["folder.refresh", "frame.closeTab", "globalSearch"]) {
    await expect(row(page, id)).toContainText("未设置");
  }
});

test.describe("when something cannot be stored", () => {
  for (const [state, what] of [
    ["settings-full", "the settings"],
    ["shortcut-not-stored", "the search from any application"],
  ] as const) {
    test(`both stay as they were, without ${what}`, async ({ page }) => {
      await start(page, { state });
      const global = row(page, "globalSearch");
      const refresh = row(page, "folder.refresh");
      const alert = settings(page).getByRole("alert");
      await record(refresh, "Control+Alt+f");
      await expect(refresh).toContainText("“在任何应用中搜索”");
      await page.keyboard.press("Enter");
      await expect(alert).toContainText("设置未能保存，已恢复为原来的值。");
      await expect(keys(refresh)).toHaveText("F5");
      await expect(keys(global)).toHaveText("CtrlAltF");
      await record(global, "Control+/");
      await page.keyboard.press("Enter");
      await expect(edit(global)).toBeFocused();
      await expect(keys(global)).toHaveText("CtrlAltF");
      await expect(keys(row(page, "shortcuts.open"))).toHaveText("Ctrl/");
      await expect(scheme(page)).toHaveText("GoodFiles 默认方案");
      await page.reload();
      await expect(keys(refresh)).toHaveText("F5");
    });
  }

  test("a command keeps what another application has already", async ({ page }) => {
    await start(page);
    const global = row(page, "globalSearch");
    const refresh = row(page, "folder.refresh");
    await record(refresh, "Control+Alt+g");
    await record(global, "Control+Alt+g");
    await expect(global).toContainText("“刷新”");
    await page.keyboard.press("Enter");
    await expect(global).toContainText("此快捷键已被其他应用占用，请使用其他组合。");
    await expect(field(global)).toBeFocused();
    await expect(keys(refresh)).toHaveText("CtrlAltG");
  });

  test("the commands are restored although the usual one is taken", async ({ page }) => {
    await start(page, { state: "usual-shortcut-taken" });
    const global = row(page, "globalSearch");
    const shown = row(page, "shortcuts.open");
    await record(row(page, "folder.refresh"), "F9");
    await record(global, "Control+/");
    await page.keyboard.press("Enter");
    await expect(shown).toContainText("未设置");
    await settings(page).getByRole("button", { name: "恢复默认" }).click();
    await page.keyboard.press("Enter");
    await expect(global).toContainText("此快捷键已被其他应用占用，请使用其他组合。");
    await expect(keys(global)).toHaveText("Ctrl/");
    await expect(keys(row(page, "folder.refresh"))).toHaveText("F5");
    await expect(shown).toContainText("Ctrl / 已用于“在任何应用中搜索”，对此命令无效。");
  });
});

test("keys that a page handles itself cannot be taken from it", async ({ page }) => {
  await start(page, { state: "every-shortcut" });
  const add = row(page, "frame.newTab");
  await edit(add).click();
  for (const [key, name] of [
    ["Control+ArrowDown", "移动键盘位置而不更改选择"],
    ["Control+Home", "移动键盘位置而不更改选择"],
    ["Control+Space", "选择或取消选择键盘位置的项目"],
    ["Control+Enter", "打开"],
  ] as const) {
    await page.keyboard.press("Alt+F4");
    await expect(add).toContainText("由 Windows 保留");
    await page.keyboard.press(key);
    await expect(add).toContainText(`此快捷键固定用于“${name}”，请使用其他组合。`);
    await expect(field(add)).toBeFocused();
  }
  await page.keyboard.press("Escape");
  await expect(keys(add)).toHaveText("CtrlT");
  const global = row(page, "globalSearch");
  await record(global, "Control+Enter");
  await expect(global).toContainText("固定用于");
  await page.keyboard.press("Escape");
  // No list of files there.
  const rotate = row(page, "sample.rotateImage");
  await record(rotate, "Control+ArrowDown");
  await expect(keys(rotate)).toHaveText("Ctrl↓");
});

/** The keys that the list has for a feature, `Ctrl↑` for example. More are in the tooltip. */
async function listed(page: Page, feature: string) {
  const all = await settings(page)
    .locator(`[id^="${feature}."]:not(:has(button)) > :last-child`)
    .evaluateAll((found) =>
      found.flatMap((each) =>
        (each as HTMLElement).dataset.tip
          ? ((each as HTMLElement).dataset.tip ?? "").split(" / ")
          : [...each.querySelectorAll("kbd")].map((key) => key.textContent ?? ""),
      ),
    );
  return all.map((each) => each.replaceAll(" ", "")).toSorted();
}

/** Presses every key with every modifier, and tells which ones the element has used. */
const used = (at: Locator, ...first: string[]) =>
  at.evaluate(async (element, first) => {
    const names: Record<string, string> = {
      ArrowUp: "↑",
      ArrowDown: "↓",
      ArrowLeft: "←",
      ArrowRight: "→",
      Escape: "Esc",
      " ": "Space",
    };
    const others = [
      "PageUp",
      "PageDown",
      "Home",
      "End",
      "Tab",
      "Insert",
      "Delete",
      "Backspace",
      "F2",
      "F10",
      "a",
      "1",
    ];
    const found: string[] = [];
    // After the features, and before the commands of the window.
    const stop = (event: Event) => {
      if (event.defaultPrevented) found.push((event as CustomEvent & { shown: string }).shown);
      event.stopPropagation();
    };
    document.addEventListener("keydown", stop);
    for (const key of [...first, ...Object.keys(names), ...others]) {
      for (let held = 0; held < 8; held++) {
        const ctrlKey = (held & 1) > 0;
        const altKey = (held & 2) > 0;
        const shiftKey = (held & 4) > 0;
        const event = new KeyboardEvent("keydown", {
          key,
          bubbles: true,
          cancelable: true,
          ctrlKey,
          altKey,
          shiftKey,
        });
        const parts = [ctrlKey && "Ctrl", altKey && "Alt", shiftKey && "Shift", names[key] ?? key];
        Object.assign(event, { shown: parts.filter(Boolean).join("") });
        element.dispatchEvent(event);
      }
      await new Promise(requestAnimationFrame);
    }
    document.removeEventListener("keydown", stop);
    return found;
  }, first);

test.describe("all keys that work are listed", () => {
  test("in the list of files", async ({ page }) => {
    await start(page);
    const named = await listed(page, "folder");
    await page.keyboard.press("Escape");
    await expect(settings(page)).toBeHidden();
    const found = await used(page.getByRole("grid"));
    expect(found.toSorted()).toEqual(named.filter((each) => !each.endsWith("Enter")));
  });

  test("in the list of files, to open something", async ({ page }) => {
    await start(page);
    const named = (await listed(page, "folder")).filter((each) => each.endsWith("Enter"));
    expect(named).toEqual(["CtrlEnter", "CtrlShiftEnter", "Enter", "ShiftEnter"]);
    // It leaves the event as it is, so what it does has to be seen.
    for (const key of ["Enter", "Shift+Enter", "Control+Enter", "Control+Shift+Enter"]) {
      await open(page);
      await page.getByRole("grid").focus();
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press(key);
      await expect(page.getByRole("tab", { selected: true })).not.toHaveText(/^工作/);
    }
  });

  test("in the tabs", async ({ page }) => {
    await start(page);
    const named = await listed(page, "frame");
    await page.keyboard.press("Escape");
    await expect(settings(page)).toBeHidden();
    const tab = page.locator("[data-area=tabs]").getByRole("tab");
    expect((await used(tab)).toSorted()).toEqual(named);
  });

  test("in the command bar", async ({ page }) => {
    await start(page);
    const named = await listed(page, "command-bar");
    await page.keyboard.press("Escape");
    await expect(settings(page)).toBeHidden();
    await page.keyboard.press("Control+k");
    const input = page.getByRole("combobox");
    await expect(input).toBeFocused();
    // Nothing to run, so that the bar stays.
    await input.fill("zzzz");
    await expect(page.getByRole("option")).toHaveCount(0);
    const found = await used(input, "Enter");
    expect([...new Set(found)].toSorted()).toEqual(named);
  });
});

test("both lists show the keys of the pages", async ({ page }) => {
  await start(page);
  await expect(keys(row(page, "folder.ends"))).toHaveText(["Home", "End"]);
  await expect(keys(row(page, "folder.open"))).toHaveText("Enter");
  await expect(edit(row(page, "folder.open"))).toHaveCount(0);
  await find(page).focus();
  for (const [key, name] of [
    ["Control+Space", "选择或取消选择键盘位置的项目"],
    ["Control+Home", "移动键盘位置而不更改选择"],
  ] as const) {
    await page.keyboard.press(key);
    await expect(rows(page)).toHaveText([name]);
  }
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await expect(settings(page)).toBeHidden();
  await page.keyboard.press("Control+/");
  const line = (name: string) => list(page).locator("dl > div", { hasText: name });
  await expect(line("移至首项、末项").locator("kbd")).toHaveText(["Home", "End"]);
  await expect(line("清除输入，再次按下关闭").locator("kbd")).toHaveText("Esc");
});

test("the button says which shortcuts there are now", async ({ page }) => {
  await start(page);
  const search = row(page, "search.open");
  const all = "Ctrl K / Ctrl F / Ctrl E / F3";
  await expect(edit(search)).toHaveAccessibleDescription(`搜索文件和命令 快捷键 ${all}`);
  await edit(row(page, "globalSearch")).focus();
  await page.keyboard.press("Shift+Tab");
  await expect(edit(search)).toBeFocused();
  await expect(page.locator("[popover]", { hasText: all })).toBeVisible();
  const refresh = row(page, "folder.refresh");
  await record(refresh, "F9");
  await expect(edit(refresh)).toBeFocused();
  await expect(edit(refresh)).toHaveAccessibleDescription("刷新 快捷键 F9");
  await record(refresh, "Backspace");
  await expect(edit(refresh)).toHaveAccessibleDescription("刷新 未设置");
});

for (const { width, height, lang } of [
  { width: 1440, height: 900, lang: "zh-CN" },
  { width: 1440, height: 900, lang: "en" },
  { width: 800, height: 560, lang: "zh-CN" },
  { width: 800, height: 560, lang: "en" },
])
  test(`nothing below moves while recording, ${width} ${lang}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await start(page, { lang });
    const up = row(page, "folder.up");
    await up.getByRole("button").click();
    const field = up.getByRole("button").first();
    const next = async () => (await row(page, "frame.nextTab").boundingBox())?.y;
    if (width === 1440) await expect(up).toHaveCSS("height", "58px");
    const before = await next();
    for (const key of ["g", "Alt+F4", "Control+ArrowDown", "Control+CapsLock"]) {
      await page.keyboard.press(key);
      await expect(field).toBeFocused();
      expect(await next()).toBe(before);
    }
    await page.keyboard.press("Control+w");
    await expect(up.locator("[data-save]")).toBeFocused();
    expect(await next()).toBe(before);
  });

test("no word is broken in a narrow window", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 560 });
  await start(page);
  const refresh = row(page, "folder.refresh");
  await record(refresh, "F9");
  await edit(refresh).click();
  const lines = await refresh.locator("[id$='.note']").evaluate((note) => {
    const text = document.createTreeWalker(note, NodeFilter.SHOW_TEXT).nextNode() as Text;
    const range = document.createRange();
    const found = new Map<number, string>();
    for (let i = 0; i < text.length; i++) {
      range.setStart(text, i);
      range.setEnd(text, i + 1);
      const top = range.getBoundingClientRect().top;
      found.set(top, (found.get(top) ?? "") + text.data[i]);
    }
    return [...found.values()].map((each) => each.trim());
  });
  expect(lines.join("")).toContain("清除");
  expect(lines.some((line) => line.endsWith("清除"))).toBe(true);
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

  test("closes with the keys that open it, also when they are others", async ({ page }) => {
    await start(page);
    await record(row(page, "shortcuts.open"), "Control+Alt+l");
    await page.keyboard.press("Escape");
    await expect(settings(page)).toBeHidden();
    for (const at of ["region", "button"] as const) {
      await page.keyboard.press("Control+Alt+l");
      await expect(list(page)).toBeVisible();
      await list(page).getByRole(at).first().focus();
      await page.keyboard.press("Control+Alt+l");
      await expect(list(page)).toBeHidden();
    }
  });

  test("keeps its place when the keyboard comes back", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await open(page, { state: "shortcut-list" });
    await expect(list(page).getByRole("region")).toBeFocused();
    const area = list(page).locator("[data-scroll-area]");
    const top = () => area.evaluate((each) => each.scrollTop);
    await page.keyboard.press("End");
    await expect
      .poll(() => area.evaluate((each) => each.scrollHeight - each.clientHeight - each.scrollTop))
      .toBeLessThan(1);
    const before = await top();
    expect(before).toBeGreaterThan(0);
    for (let i = 0; i < 3; i++) await page.keyboard.press("Tab");
    await expect(list(page).getByRole("region")).toBeFocused();
    expect(await top()).toBe(before);
  });

  test("does not read what only records shortcuts", async ({ page }) => {
    await open(page);
    const read: string[] = [];
    page.on("request", (request) => read.push(request.url()));
    await page.keyboard.press("Control+/");
    await expect(list(page)).toBeVisible();
    expect(read.filter((url) => /sheet-/.test(url))).not.toEqual([]);
    expect(read.filter((url) => /(shortcut|record|control)[a-z-]*-[^/]*$/.test(url))).toEqual([]);
  });

  test("says that the search from any application cannot be read", async ({ page }) => {
    await open(page, { state: "shortcut-unreadable" });
    await page.keyboard.press("Control+/");
    const line = list(page).locator("dl > div", { hasText: "在任何应用中搜索" });
    await expect(line).toContainText("无法读取");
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
      const place = await list(page).boundingBox();
      const left = place?.x ?? 0;
      const right = width - left - (place?.width ?? 0);
      expect(left).toBeGreaterThanOrEqual(16);
      expect(Math.abs(left - right)).toBeLessThanOrEqual(1);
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
        "导航,窗口与标签页,指令栏,文件操作,搜索与命令,视图,图片查看",
        "导航,窗口与标签页,指令栏,搜索与命令,视图,图片查看",
        "导航,窗口与标签页,指令栏",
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
