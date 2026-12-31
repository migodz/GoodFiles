import { expect, type Page, test } from "@playwright/test";

/** Opens a page of the settings, with the settings of features that are still to come. */
async function start(page: Page, section: string, query: Record<string, string> = {}) {
  const all = {
    page: "folder",
    path: "D:\\工作",
    now: "2026-12-30T11:00",
    state: "every-setting",
    settings: `settings.${section}`,
    ...query,
  };
  await page.goto(`/?${new URLSearchParams(all)}`);
  await expect(dialog(page).getByRole("tab", { selected: true })).toBeFocused();
}
const dialog = (page: Page) => page.getByRole("dialog", { name: /^(设置|Settings)$/ });
const row = (page: Page, name: string) => page.locator(`[id="settings.${name}"]`);
const pages = {
  general: "常规",
  appearance: "外观",
  files: "文件与视图",
  index: "搜索与索引",
  preview: "预览",
  privacy: "隐私与权限",
};
/** All of them, in their order. Those of other features have tests of their own. */
const names = [...Object.values(pages).slice(0, -1), "AI", "MCP 服务", pages.privacy];

test.use({ locale: "zh-CN", colorScheme: "light" });

test("the arrow keys go through the pages, and each starts at its top", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 600 });
  await start(page, "general");
  const view = page.locator("#settings-panel [data-scroll-area]");
  const heading = dialog(page).getByRole("heading", { level: 2 });
  for (const name of [...names.slice(1), "常规"]) {
    await view.evaluate((element) => element.scrollTo(0, 9999));
    await page.keyboard.press("ArrowDown");
    await expect(heading).toHaveText(name);
    await expect(dialog(page).getByRole("tab", { name })).toBeFocused();
    expect(await view.evaluate((element) => element.scrollTop)).toBe(0);
  }
  await page.keyboard.press("End");
  await expect(heading).toHaveText("隐私与权限");
  await page.keyboard.press("Home");
  await expect(heading).toHaveText("常规");
  await page.keyboard.press("ArrowUp");
  await expect(heading).toHaveText("隐私与权限");
  // They open again where they were.
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
  await page.keyboard.press("Control+,");
  await expect(heading).toHaveText("隐私与权限");
});

test("the first time, the settings open with the general ones", async ({ page }) => {
  await page.goto(`/?${new URLSearchParams({ page: "folder", path: "D:\\工作" })}`);
  await page.locator("#folder-row-0").waitFor();
  await page.keyboard.press("Control+,");
  await expect(dialog(page).getByRole("tab", { name: "常规" })).toBeFocused();
  // What nothing uses yet is not offered.
  await expect(row(page, "general.startup")).toBeVisible();
  await expect(row(page, "general.lastTab")).toHaveCount(0);
  // Nor are pages without anything on them.
  await expect(dialog(page).getByRole("tab", { name: "文件与视图" })).toHaveCount(0);
  await dialog(page).getByRole("combobox", { name: "搜索设置" }).fill("排序");
  await expect(dialog(page).getByText("没有与“排序”匹配的设置")).toBeVisible();
});

for (const [section, name] of Object.entries(pages)) {
  test(`every row of ${name} can be found, and each result leads to its row`, async ({ page }) => {
    test.setTimeout(30_000);
    await start(page, section);
    await expect(dialog(page).getByRole("heading", { level: 3 }).first()).toBeVisible();
    // The card at the top is found by what can be done there.
    const found = "[id^='settings.'], [id$='-status']:has(button)";
    const rows = await page.locator(`#settings-panel :is(${found})`).evaluateAll((elements) =>
      elements
        // Controls and explanations belong to their rows.
        .filter(({ id }) => !/\.(switch|note|title)$/.test(id))
        // The title of a group leads to its settings, see below.
        .filter((element) => !element.querySelector("h3"))
        .map((element) => {
          const tags = element.id.endsWith("-status") ? ["button"] : ["h3", "label", "span"];
          const title = tags.map((tag) => element.querySelector(tag));
          const first = title.find((each) => each)?.firstChild;
          return { id: element.id, title: (first ?? element).textContent ?? "" };
        }),
    );
    expect(rows.length).toBeGreaterThanOrEqual(5);
    for (const { id, title } of rows) {
      expect(title, id).not.toBe("");
      await dialog(page).getByRole("combobox", { name: "搜索设置" }).fill(title);
      const result = page.getByRole("option").filter({ hasText: `${title}${name}` });
      await result.first().click();
      await expect(page.locator(`[id="${id}"]`), title).toHaveAttribute("data-found", "");
    }
  });
}

test("a switch changes with its text, and keeps its value", async ({ page }) => {
  await start(page, "general");
  const verify = dialog(page).getByRole("switch", { name: "复制后校验" });
  await expect(verify).not.toBeChecked();
  await expect(verify).toHaveAccessibleDescription("比对源文件与目标文件的内容，所需时间会增加。");
  await row(page, "general.verifyCopy").getByText("复制后校验").click();
  await expect(verify).toBeChecked();
  await row(page, "general.verifyCopy").getByText("比对源文件").click();
  await expect(verify).not.toBeChecked();
  await verify.focus();
  await page.keyboard.press("Space");
  await expect(verify).toBeChecked();
  await dialog(page).getByRole("combobox", { name: "启动时显示" }).click();
  await page.getByRole("option", { name: "主页" }).click();
  await page.reload();
  await expect(verify).toBeChecked();
  await expect(dialog(page).getByRole("combobox", { name: "启动时显示" })).toHaveText("主页");
});

test("what Windows keeps is asked of Windows", async ({ page }) => {
  await start(page, "general");
  const manager = dialog(page).getByRole("switch", { name: "设为默认文件管理器" });
  await expect(manager).not.toBeChecked();
  await manager.click();
  await expect(manager).toBeChecked();
  const background = dialog(page).getByRole("switch", { name: "登录 Windows 后在后台运行" });
  await expect(background).toBeChecked();
  await background.click();
  await expect(background).not.toBeChecked();
  await expect(background).not.toHaveAttribute("aria-busy");
  // They are read again when the page opens.
  await dialog(page).getByRole("tab", { name: "预览" }).click();
  await dialog(page).getByRole("tab", { name: "常规" }).click();
  await expect(manager).toBeChecked();
  await expect(background).not.toBeChecked();
  // Both parts of it are stored.
  const stored = await page.evaluate(() => sessionStorage.getItem("settings"));
  expect(JSON.parse(stored ?? "{}")).toEqual({ "settings.runInBackground": false });
});

test("while Windows is asked, a switch cannot change again", async ({ page }) => {
  await start(page, "general", { state: "windows-slow" });
  const manager = dialog(page).getByRole("switch", { name: "设为默认文件管理器" });
  await manager.click();
  await expect(manager).toBeChecked();
  await expect(manager).toHaveAttribute("aria-busy", "true");
  await manager.click();
  await expect(manager).toBeChecked();
  await expect(manager).not.toHaveAttribute("aria-busy");
  await expect(manager).toBeChecked();
});

test("a change that Windows refuses returns, and a notice says why", async ({ page }) => {
  await start(page, "general", { state: "disk-full" });
  const manager = dialog(page).getByRole("switch", { name: "设为默认文件管理器" });
  await manager.click();
  await expect(dialog(page).getByRole("alert")).toContainText("设置未能保存");
  await expect(manager).not.toBeChecked();
});

test("running in the background is taken back as a whole", async ({ page }) => {
  await start(page, "general", { state: "settings-full" });
  const background = dialog(page).getByRole("switch", { name: "登录 Windows 后在后台运行" });
  await background.click();
  await expect(dialog(page).getByRole("alert")).toContainText("设置未能保存");
  await expect(background).not.toHaveAttribute("aria-busy");
  await expect(background).toBeChecked();
  // Windows was asked to take its part back as well.
  await dialog(page).getByRole("tab", { name: "预览" }).click();
  await dialog(page).getByRole("tab", { name: "常规" }).click();
  await expect(background).not.toHaveAttribute("aria-busy");
  await expect(background).toBeChecked();
});

test("the example of a date moves on after midnight", async ({ page }) => {
  await page.clock.install({ time: new Date(2026, 11, 30, 23, 59, 30) });
  await start(page, "files");
  const absolute = row(page, "files.dateFormat").getByRole("radio").last();
  await expect(absolute).toHaveText("2026/12/29 11:08");
  await page.clock.runFor(60_000);
  await expect(absolute).toHaveText("2026/12/30 11:08");
});

test("a list is as wide as the design has it", async ({ page }) => {
  await start(page, "preview");
  // Not that on screen: the window is still growing.
  const width = (element: HTMLElement | SVGElement) => (element as HTMLElement).offsetWidth;
  const list = dialog(page).getByRole("combobox", { name: "网络位置中的文件" });
  expect(await list.evaluate(width)).toBe(132);
  await dialog(page).getByRole("tab", { name: "常规" }).click();
  const first = dialog(page).getByRole("combobox", { name: "启动时显示" });
  expect(await first.evaluate(width)).toBe(200);
});

test.describe("the global shortcut", () => {
  const field = (page: Page) =>
    dialog(page).getByRole("button", { name: "“全局搜索快捷键”的新快捷键" });
  const edit = (page: Page) => row(page, "general.globalShortcut").getByRole("button");
  const keys = (page: Page) => row(page, "general.globalShortcut").locator("kbd");

  test("records what is held until all keys are let go", async ({ page }) => {
    await start(page, "general");
    await expect(keys(page)).toHaveText("CtrlAltF");
    await edit(page).focus();
    await page.keyboard.press("Enter");
    await expect(field(page)).toBeFocused();
    await expect(field(page)).toHaveAccessibleDescription("按 Esc 取消，按 Backspace 清除");
    await page.keyboard.down("Control");
    await page.keyboard.down("Alt");
    await expect(keys(page)).toHaveText("CtrlAlt");
    await page.keyboard.up("Alt");
    await expect(keys(page)).toHaveText("Ctrl");
    await page.keyboard.down("Shift");
    await page.keyboard.down("k");
    await expect(keys(page)).toHaveText("CtrlShiftK");
    // In any order.
    await page.keyboard.up("Shift");
    await page.keyboard.up("Control");
    await page.waitForTimeout(100);
    await expect(field(page)).toBeVisible();
    await expect(keys(page)).toHaveText("CtrlShiftK");
    await page.keyboard.up("k");
    await expect(field(page)).toBeHidden();
    await expect(keys(page)).toHaveText("CtrlShiftK");
    await expect(edit(page)).toBeFocused();
  });

  test("runs no command and refuses what cannot be used", async ({ page }) => {
    await start(page, "general");
    await edit(page).click();
    const note = row(page, "general.globalShortcut").locator("[id$='.note']");
    // Would open the command bar otherwise.
    await page.keyboard.press("Control+k");
    await expect(field(page)).toBeHidden();
    await expect(keys(page)).toHaveText("CtrlK");
    await expect(page.getByRole("dialog")).toHaveCount(1);
    await edit(page).click();
    await page.keyboard.press("g");
    await expect(note).toHaveText("全局快捷键须包含 Ctrl 或 Alt");
    await expect(field(page)).toBeFocused();
    await page.keyboard.press("Alt+F4");
    await expect(note).toHaveText("此快捷键由 Windows 保留，请使用其他组合。");
    await page.keyboard.press("Control+c");
    await expect(note).toHaveText("此快捷键在其他应用中常用，请使用其他组合。");
    await page.keyboard.press("Shift+F9");
    await expect(note).toHaveText("全局快捷键须包含 Ctrl 或 Alt");
    // Does something of its own, or is not what it looks like.
    for (const key of ["Control+CapsLock", "Control+Numpad1"]) {
      await page.keyboard.press("Shift+F9");
      await page.keyboard.press(key);
      await expect(note).toHaveText("此按键不能用于全局快捷键，请使用其他按键。");
      await expect(field(page)).toHaveText("请按下新的快捷键");
    }
    // Nor does the window use the keys for itself.
    await page.keyboard.press("Control+f");
    await expect(note).toHaveText("此快捷键在其他应用中常用，请使用其他组合。");
    await expect(field(page)).toBeFocused();
    await page.keyboard.press("Control+F9");
    await expect(field(page)).toBeHidden();
    await expect(keys(page)).toHaveText("CtrlF9");
  });

  test("Esc keeps the shortcut, Backspace takes it away", async ({ page }) => {
    await start(page, "general");
    await edit(page).click();
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toBeVisible();
    await expect(keys(page)).toHaveText("CtrlAltF");
    await expect(edit(page)).toBeFocused();
    await page.keyboard.press("Enter");
    await page.keyboard.press("Backspace");
    await expect(row(page, "general.globalShortcut")).toContainText("未设置");
    await edit(page).click();
    await dialog(page).getByRole("heading", { level: 2 }).click();
    await expect(field(page)).toBeHidden();
  });

  test("goes on when another application has the new one", async ({ page }) => {
    await start(page, "general");
    await edit(page).click();
    await page.keyboard.press("Control+Alt+g");
    await expect(row(page, "general.globalShortcut")).toContainText(
      "此快捷键已被其他应用占用，请使用其他组合。",
    );
    await expect(dialog(page).getByRole("alert")).toBeHidden();
    await expect(field(page)).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(keys(page)).toHaveText("CtrlAltF");
  });

  test("the usual one is one press away", async ({ page }) => {
    await start(page, "general");
    const usual = dialog(page).getByRole("button", { name: "恢复默认" });
    await edit(page).click();
    await expect(usual).toHaveCount(0);
    await page.keyboard.press("Control+Alt+k");
    await expect(field(page)).toBeHidden();
    await edit(page).click();
    await page.keyboard.press("Tab");
    await expect(usual).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(keys(page)).toHaveText("CtrlAltK");
    await edit(page).click();
    await usual.click();
    await expect(field(page)).toBeHidden();
    await expect(keys(page)).toHaveText("CtrlAltF");
    await expect(edit(page)).toBeFocused();
  });

  test("pressed as it is now, it stays", async ({ page }) => {
    await start(page, "general");
    await edit(page).click();
    await page.keyboard.press("Control+Alt+f");
    await expect(field(page)).toBeHidden();
    await expect(keys(page)).toHaveText("CtrlAltF");
    await expect(edit(page)).toBeFocused();
    await expect(page.getByRole("dialog")).toHaveCount(1);
  });

  test("a refusal that comes later is a notice, and is forgotten", async ({ page }) => {
    await start(page, "general", { state: "windows-slow" });
    const note = row(page, "general.globalShortcut").locator("[id$='.note']");
    await edit(page).click();
    await page.keyboard.press("Control+Alt+g");
    await dialog(page).getByRole("heading", { level: 2 }).click();
    await expect(field(page)).toBeHidden();
    await expect(dialog(page).getByRole("alert")).toContainText("此快捷键已被其他应用占用");
    await expect(keys(page)).toHaveText("CtrlAltF");
    await edit(page).click();
    await expect(note).toHaveText("按 Esc 取消，按 Backspace 清除");
  });

  test("while one is stored, nothing else can be", async ({ page }) => {
    await start(page, "general", { state: "windows-slow" });
    await edit(page).click();
    await page.keyboard.press("Control+Alt+k");
    await expect(field(page)).toBeHidden();
    await edit(page).click();
    await page.keyboard.press("Control+Alt+j");
    const usual = dialog(page).getByRole("button", { name: "恢复默认" });
    await expect(usual).toHaveAttribute("aria-busy", "true");
    await usual.click();
    await expect(field(page)).toBeHidden();
    await expect(edit(page)).not.toHaveAttribute("aria-busy");
    await expect(keys(page)).toHaveText("CtrlAltJ");
  });

  test("a narrow window does not move while it says something else", async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 560 });
    await start(page, "general", { lang: "en" });
    await edit(page).click();
    const field = row(page, "general.globalShortcut").getByRole("button").first();
    await expect(field).toHaveText("Press the new shortcut");
    const place = async () => ({
      row: await row(page, "general.globalShortcut").boundingBox(),
      field: await field.boundingBox(),
    });
    const before = await place();
    for (const key of ["g", "Alt+F4", "Control+c", "Control+Numpad1"]) {
      await page.keyboard.press(key);
      await expect(field).toHaveText("Press the new shortcut");
      expect(await place()).toEqual(before);
    }
  });

  test("Ctrl+F stays in the recording", async ({ page }) => {
    await start(page, "general");
    await edit(page).click();
    await page.keyboard.press("Control+Alt+k");
    await expect(field(page)).toBeHidden();
    await edit(page).click();
    const usual = dialog(page).getByRole("button", { name: "恢复默认" });
    await usual.focus();
    await page.keyboard.press("Control+f");
    await expect(usual).toBeFocused();
    await expect(field(page)).toBeVisible();
  });

  test("a key whose release got lost does not stop the recording", async ({ page }) => {
    await start(page, "general");
    await edit(page).click();
    await field(page).dispatchEvent("keydown", { key: "j", code: "KeyJ", ctrlKey: true });
    await expect(keys(page)).toHaveText("CtrlJ");
    await page.keyboard.press("Control+Alt+k");
    await expect(field(page)).toBeHidden();
    await expect(keys(page)).toHaveText("CtrlAltK");
  });

  test("stays when the new one cannot be stored", async ({ page }) => {
    await start(page, "general", { state: "disk-full" });
    await edit(page).click();
    await page.keyboard.press("Control+Alt+k");
    await expect(dialog(page).getByRole("alert")).toContainText("设置未能保存");
    await expect(field(page)).toBeHidden();
    await expect(keys(page)).toHaveText("CtrlAltF");
  });

  test("says when another application has it", async ({ page }) => {
    await start(page, "general", { state: "shortcut-taken" });
    await expect(row(page, "general.globalShortcut")).toContainText(
      "与其他应用的全局快捷键冲突，可能无法使用。",
    );
    await page.screenshot({
      animations: "disabled",
      path: "test-results/screenshots/settings-shortcut-taken.png",
    });
    await dialog(page).getByRole("button", { name: "重新设置" }).click();
    await expect(field(page)).toBeFocused();
    await page.screenshot({
      animations: "disabled",
      path: "test-results/screenshots/settings-shortcut-recording.png",
    });
  });
});

test("the columns are one stop, and any number can be chosen", async ({ page }) => {
  await start(page, "files");
  const chip = (name: string) =>
    row(page, "files.listColumns").getByRole("button", { name, exact: true });
  await expect(chip("标签")).toHaveAttribute("aria-pressed", "true");
  await chip("标签").focus();
  await page.keyboard.press("Tab");
  await expect(dialog(page).getByRole("switch", { name: "文件扩展名" })).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(chip("标签")).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(chip("创建日期")).toBeFocused();
  await page.keyboard.press("Space");
  await expect(chip("创建日期")).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Tab");
  await expect(dialog(page).getByRole("switch", { name: "文件扩展名" })).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(chip("创建日期")).toBeFocused();
  for (const name of ["标签", "修改日期", "大小", "创建日期"]) await chip(name).click();
  await page.reload();
  await expect(chip("标签")).toHaveAttribute("aria-pressed", "false");
});

test("what depends on another setting says so", async ({ page }) => {
  await start(page, "files");
  const files = dialog(page).getByRole("switch", { name: "受保护的系统文件" });
  await expect(files).toHaveAccessibleDescription(/需要先显示隐藏的项目。/);
  // On the way it scrolls into view.
  await dialog(page).getByRole("switch", { name: "隐藏的项目" }).focus();
  await page.keyboard.press("Tab");
  await expect(files).toBeFocused();
  await expect(page.getByText("需要先显示隐藏的项目。")).toBeVisible();
  await page.keyboard.press("Space");
  await expect(files).not.toBeChecked();
  await dialog(page).getByRole("switch", { name: "隐藏的项目" }).click();
  await files.click();
  await expect(files).toBeChecked();
});

test("the view and the date format are shown as they will look", async ({ page }) => {
  await start(page, "files");
  await dialog(page).getByRole("radio", { name: "图库" }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(dialog(page).getByRole("radio", { name: "分栏" })).toBeChecked();
  const formats = row(page, "files.dateFormat").getByRole("radio");
  const yesterday = new Date();
  yesterday.setDate(yesterday.getDate() - 1);
  const [year, month, day] = [
    yesterday.getFullYear(),
    String(yesterday.getMonth() + 1).padStart(2, "0"),
    String(yesterday.getDate()).padStart(2, "0"),
  ];
  await expect(formats).toHaveText(["昨天 11:08", `${year}/${month}/${day} 11:08`]);
});

test("a cache that cannot be cleared says so, and is measured again", async ({ page }) => {
  await start(page, "preview", { state: "cache-in-use" });
  const cache = row(page, "preview.cache");
  const clear = cache.getByRole("button", { name: "清除缓存" });
  await clear.click();
  await expect(clear).toHaveAttribute("aria-busy", "true");
  await expect(dialog(page).getByRole("alert")).toContainText("无法清除缓存");
  await expect(cache).toContainText("120 MB，上限 1 GB");
  await expect(clear).toBeEnabled();
});

test("the title of a group leads to its settings", async ({ page }) => {
  await start(page, "files");
  await dialog(page).getByRole("combobox", { name: "搜索设置" }).fill("排序");
  const results = page.getByRole("option");
  await expect(results).toHaveText(["中文名称排序文件与视图", "文件夹排在前面文件与视图 · 排序"]);
  await expect(results.last().locator("mark")).toHaveText("排序");
});

test("the cache can be cleared once, and says how much that was", async ({ page }) => {
  await start(page, "preview");
  const cache = row(page, "preview.cache");
  await expect(cache).toContainText("286 MB，上限 1 GB");
  const clear = cache.getByRole("button", { name: "清除缓存" });
  // The second press comes while the first one is still at work.
  await clear.dblclick();
  await expect(dialog(page).getByRole("log")).toContainText("缓存已清除，释放 286 MB 空间");
  await expect(cache).toContainText("0 B，上限 1 GB");
  await expect(clear).toHaveAttribute("aria-disabled", "true");
  await expect(clear).toBeFocused();
});

test("without the preview of videos, how they start does not matter", async ({ page }) => {
  await start(page, "preview");
  await row(page, "preview.media").getByText("波形").click();
  await expect(dialog(page).getByRole("switch", { name: "音频和视频" })).not.toBeChecked();
  await dialog(page).getByRole("radio", { name: "静音播放" }).click({ force: true });
  await expect(dialog(page).getByRole("radio", { name: "不自动播放" })).toBeChecked();
  await dialog(page).getByRole("combobox", { name: "网络位置中的文件" }).click();
  await page.getByRole("option", { name: "1 GB" }).click();
  await page.reload();
  await expect(dialog(page).getByRole("combobox", { name: "网络位置中的文件" })).toHaveText("1 GB");
});
