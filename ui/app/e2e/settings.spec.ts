import { expect, type Page, test } from "@playwright/test";

const folder = { page: "folder", path: "D:\\工作" };
/** The theme and the language come from the settings unless a test sets them. */
async function start(page: Page, query: Record<string, string> = {}) {
  const now = "2026-12-30T11:00";
  await page.goto(`/?${new URLSearchParams({ ...folder, now, ...query })}`);
  await page.locator("#folder-row-0").waitFor();
}
const appearance = { settings: "settings.appearance", state: "every-setting" };
const dialog = (page: Page) => page.getByRole("dialog", { name: /^(设置|Settings)$/ });
const search = (page: Page) => dialog(page).getByRole("combobox", { name: /搜索设置|Search/ });
const tab = (page: Page) => dialog(page).getByRole("tab", { selected: true });
const picture = (page: Page, name: string) =>
  page.screenshot({ animations: "disabled", path: `test-results/screenshots/${name}.png` });

test.use({ locale: "zh-CN", colorScheme: "light" });

test("the settings open at the current page and give the keyboard back", async ({ page }) => {
  await start(page);
  await page.getByRole("grid").focus();
  await page.keyboard.press("Control+,");
  await expect(tab(page)).toBeFocused();
  // The page behind gets no keys, and the window opens only once.
  await page.keyboard.press("Control+,");
  await page.keyboard.press("Control+t");
  await expect(page.locator("dialog[open]")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
  await expect(page.getByRole("grid")).toBeFocused();
  await expect(page.locator("[data-area=tabs]").getByRole("tab")).toHaveCount(1);
});

test("the sidebar opens the settings, a press beside them closes them", async ({ page }) => {
  await start(page);
  const entry = page.getByRole("navigation").getByRole("button", { name: "设置", exact: true });
  await entry.click();
  await expect(tab(page)).toBeFocused();
  // Opened with the mouse, nothing is outlined.
  await expect(tab(page)).toHaveCSS("outline-style", "none");
  const box = await dialog(page).boundingBox();
  if (!box) throw new Error("No settings");
  // A press that starts inside goes on to belong to the window.
  await page.mouse.move(box.x + 300, box.y + 20);
  await page.mouse.down();
  await page.mouse.move(box.x - 40, box.y);
  await page.mouse.up();
  await expect(dialog(page)).toBeVisible();
  await page.mouse.click(box.x - 40, box.y);
  await expect(dialog(page)).toBeHidden();
  await expect(entry).toBeFocused();
});

test("the settings open from the floating sidebar", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 1040 });
  await start(page);
  await page.keyboard.press("Control+b");
  await page.getByRole("dialog", { name: "侧栏" }).getByRole("button", { name: "设置" }).click();
  await expect(tab(page)).toBeFocused();
  await expect(page.getByRole("dialog", { name: "侧栏" })).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
});

test("Tab goes around in the window, with one stop for the pages", async ({ page }) => {
  await start(page, appearance);
  await tab(page).focus();
  await page.keyboard.press("Shift+Tab");
  await expect(search(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(tab(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(dialog(page).getByRole("button", { name: "关闭设置" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(dialog(page).getByRole("radio", { name: "跟随系统" })).toBeFocused();
  for (let i = 0; i < 5; i++) await page.keyboard.press("Tab");
  await expect(dialog(page).getByRole("combobox", { name: "减少动态效果" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(search(page)).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(dialog(page).getByRole("combobox", { name: "减少动态效果" })).toBeFocused();
});

const theme = (page: Page) => page.evaluate(() => document.documentElement.dataset.theme);

test("the theme changes at once, everywhere in the same frame, and stays", async ({ page }) => {
  await start(page, { settings: "settings.appearance" });
  expect(await theme(page)).toBe("light");
  await page.addStyleTag({ content: ":root { --motion-fast: 1s !important; }" });
  await dialog(page).getByText("深色").click();
  await expect.poll(() => theme(page)).toBe("dark");
  const fading = await page.evaluate(() =>
    document.getAnimations().flatMap((animation) => {
      const { transitionProperty } = animation as CSSTransition;
      return /color|background/.test(transitionProperty) ? [transitionProperty] : [];
    }),
  );
  expect(fading).toEqual([]);
  await page.reload();
  await expect(dialog(page).getByRole("radio", { name: "深色" })).toBeChecked();
  expect(await theme(page)).toBe("dark");
  // The arrow keys choose at once.
  await dialog(page).getByRole("radio", { name: "深色" }).focus();
  await page.keyboard.press("ArrowLeft");
  await expect.poll(() => theme(page)).toBe("light");
  await page.keyboard.press("ArrowLeft");
  await expect(dialog(page).getByRole("radio", { name: "跟随系统" })).toBeChecked();
});

test("the theme follows the system until one is chosen", async ({ page }) => {
  await start(page, { settings: "settings.appearance" });
  await page.emulateMedia({ colorScheme: "dark" });
  await expect.poll(() => theme(page)).toBe("dark");
  await dialog(page).getByText("浅色").click();
  await expect.poll(() => theme(page)).toBe("light");
  await page.emulateMedia({ colorScheme: "light" });
  await page.emulateMedia({ colorScheme: "dark" });
  // Long enough for the news of the system to arrive.
  await page.waitForTimeout(100);
  expect(await theme(page)).toBe("light");
  await dialog(page).getByText("跟随系统").first().click();
  await expect.poll(() => theme(page)).toBe("dark");
});

test("the language changes at once and keeps page, position and keyboard", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 480 });
  await start(page, appearance);
  const language = dialog(page).getByRole("combobox", { name: "语言" });
  await language.focus();
  await page.keyboard.press("Enter");
  const before = await view(page).evaluate((element) => element.scrollTop);
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByRole("heading", { name: "Appearance" })).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("lang", "en");
  await expect(dialog(page).getByRole("combobox", { name: "Language" })).toBeFocused();
  expect(await view(page).evaluate((element) => element.scrollTop)).toBe(before);
  await page.reload();
  await expect(dialog(page).getByRole("heading", { name: "Appearance" })).toBeVisible();
});

test("less motion follows the system until it is chosen here", async ({ page }) => {
  await start(page, { settings: "settings.appearance" });
  const motion = page.locator("html");
  await expect(motion).not.toHaveAttribute("data-motion");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(motion).toHaveAttribute("data-motion", "reduced");
  const choose = async (name: string) => {
    await dialog(page).getByRole("combobox", { name: "减少动态效果" }).click();
    await page.getByRole("option", { name, exact: true }).click();
  };
  await choose("关闭");
  await expect(motion).not.toHaveAttribute("data-motion");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await choose("开启");
  await expect(motion).toHaveAttribute("data-motion", "reduced");
  const duration = () =>
    dialog(page).evaluate((element) => getComputedStyle(element).transitionDuration);
  expect(new Set((await duration()).split(", "))).toEqual(new Set(["0s"]));
  const behind = await dialog(page).evaluate(
    (element) => getComputedStyle(element, "::backdrop").transitionDuration,
  );
  expect(new Set(behind.split(", "))).toEqual(new Set(["0s"]));
});

test("a value that could not be stored returns, and the window says so", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await start(page, { settings: "settings.appearance", state: "disk-full" });
  await dialog(page).getByText("深色").click();
  const notice = dialog(page).getByRole("alert");
  await expect(notice).toContainText("设置未能保存，已恢复为原来的值。");
  await picture(page, "settings-not-saved");
  await expect(dialog(page).getByRole("radio", { name: "跟随系统" })).toBeChecked();
  expect(await theme(page)).toBe("light");
  await notice.getByRole("button", { name: "关闭通知" }).click();
  await expect(notice).toBeHidden();
  await expect(dialog(page)).toBeVisible();
});

test("the search finds a setting by its first letters and leads to it", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 480 });
  await start(page, appearance);
  await search(page).fill("qz");
  await page.keyboard.press("Enter");
  await expect(page.locator("[data-found]")).toHaveCount(0);
  await expect(dialog(page).getByText("没有与“qz”匹配的设置")).toBeVisible();
  await search(page).fill("zt");
  await expect(page.getByRole("option")).toHaveText(["主题外观", "重建索引搜索与索引 · 暂停索引"]);
  await expect(page.getByRole("option").locator("mark")).toHaveText(["主题", "暂停"]);
  await search(page).fill("动");
  await expect(page.getByRole("option")).toHaveText([
    "启动时显示常规",
    "减少动态效果外观",
    "自动更新关于",
    "设为默认文件管理器常规 · 启动",
    "登录 Windows 后在后台运行常规 · 启动",
    "全局搜索快捷键常规 · 启动",
    /^语言外观 · ….*重新启动。$/,
    "选中音频或视频时预览 · 不自动播放",
    "操作记录隐私与权限 · 不自动清除",
  ]);
  await page.keyboard.press("ArrowUp");
  await expect(page.getByRole("option", { selected: true })).toHaveText(/^操作记录/);
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("option", { selected: true })).toHaveText("启动时显示常规");
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("option", { selected: true })).toHaveText("减少动态效果外观");
  await page.keyboard.press("Enter");
  const control = dialog(page).getByRole("combobox", { name: "减少动态效果" });
  await expect(control).toBeFocused();
  await expect(control).toBeInViewport({ ratio: 1 });
  await expect(page.locator("[data-found]")).toHaveCount(1);
  await page.keyboard.press("Shift");
  await expect(page.locator("[data-found]")).toHaveCount(0);
});

const view = (page: Page) => page.locator("#settings-panel [data-scroll-area]");

test("the result for a page shows its beginning", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 480 });
  await start(page, appearance);
  await view(page).evaluate((element) => element.scrollTo(0, element.scrollHeight));
  await search(page).fill("外观");
  await expect(page.getByRole("option")).toHaveText(["外观设置", /^备份与迁移关于 · 包括外观/]);
  await page.keyboard.press("Enter");
  expect(await view(page).evaluate((element) => element.scrollTop)).toBe(0);
  await expect(dialog(page).getByRole("radio", { name: "跟随系统" })).toBeFocused();
});

test("a choice of a setting can be found as well", async ({ page }) => {
  await start(page, appearance);
  await search(page).fill("深色");
  await expect(page.getByRole("option")).toHaveText(["主题外观 · 深色"]);
  await expect(page.getByRole("option").locator("mark")).toHaveText("深色");
  await search(page).fill("english");
  await expect(page.getByRole("option")).toHaveText(["语言外观 · English"]);
  await search(page).fill("跟随系统");
  await expect(page.getByRole("option")).toHaveText([
    "主题外观 · 跟随系统",
    "语言外观 · 跟随系统",
    "减少动态效果外观 · 跟随系统",
  ]);
});

test("a result says where the match is", async ({ page }) => {
  await start(page, { ...appearance, lang: "en" });
  await search(page).fill("start");
  await expect(page.getByRole("option")).toHaveText([
    "On startup, showGeneral",
    "Default file managerGeneral · Startup",
    "Run in background after sign-inGeneral · Startup",
    "Global search shortcutGeneral · Startup",
    /^LanguageAppearance · ….*restart/,
  ]);
  // What is cut there is still read out, and can be seen in the tooltip.
  const last = page.getByRole("option").last();
  await expect(last).toHaveAccessibleName(
    "Language · Appearance · Changes apply right away. No restart needed.",
  );
  await page.keyboard.press("ArrowUp");
  await expect(
    page.getByText("Appearance · Changes apply right away. No restart needed.", { exact: true }),
  ).toBeVisible();
});

for (const [lang, words] of [
  ["zh-CN", ["目标文件", "无法正常运行", "Windows", "无需重新启动"]],
  ["en", ["background", "Windows", "extracting", "restart"]],
] as const) {
  test(`what matches is never cut, ${lang}`, async ({ page }) => {
    await start(page, { ...appearance, lang });
    for (const word of words) {
      await search(page).fill(word);
      const marks = page.locator("[data-where] mark");
      await expect(marks.first()).toHaveText(new RegExp(word, "i"));
      const seen = await marks.evaluateAll((all) =>
        all.map((mark) => {
          const line = mark.closest("[data-where]");
          if (!line) return false;
          const { right } = mark.getBoundingClientRect();
          const rest = document.createRange();
          rest.selectNodeContents(line);
          rest.setStartAfter(mark);
          // The browser puts its ellipsis into the line, in the place of what does not fit.
          const dots = rest.toString() && line.scrollWidth > line.clientWidth ? 10 : 0;
          return right + dots <= line.getBoundingClientRect().right;
        }),
      );
      expect(seen, word).not.toContain(false);
    }
  });
}

test("Enter waits for the results of what has been typed", async ({ page }) => {
  await start(page, { settings: "settings.appearance", state: "match-slow" });
  await expect(tab(page)).toBeFocused();
  await page.keyboard.press("Control+f");
  await expect(search(page)).toBeFocused();
  await search(page).fill("动态");
  await expect(page.getByRole("option")).toHaveText(["减少动态效果外观"]);
  await search(page).fill("语言");
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByRole("combobox", { name: "语言" })).toBeFocused();
  await expect(page.locator("[data-found]")).toContainText("语言");
});

test("closing the settings gives up a search that is still running", async ({ page }) => {
  await start(page, { settings: "settings.appearance", state: "match-slow" });
  // The window is still fading out when the search answers.
  await page.addStyleTag({ content: ":root { --motion-fast: 1s !important; }" });
  await search(page).fill("动态");
  await page.keyboard.press("Enter");
  await dialog(page).getByRole("button", { name: "关闭设置" }).click();
  // The search answers after 200 ms.
  await page.waitForTimeout(300);
  await expect(page.locator("dialog[open]")).toHaveCount(0);
});

test("Enter also waits when the same text is typed again", async ({ page }) => {
  await start(page, { settings: "settings.appearance", state: "match-slow" });
  await search(page).fill("动态");
  await expect(page.getByRole("option")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await search(page).fill("动态");
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByRole("combobox", { name: "减少动态效果" })).toBeFocused();
});

test("Ctrl+F follows the letters of the keyboard layout", async ({ page }) => {
  await start(page, { settings: "settings.appearance" });
  await expect(tab(page)).toBeFocused();
  const press = (key: string, code: string) =>
    tab(page).dispatchEvent("keydown", { key, code, ctrlKey: true, bubbles: true });
  await press("u", "KeyF");
  await expect(tab(page)).toBeFocused();
  await press("f", "KeyY");
  await expect(search(page)).toBeFocused();
});

test("a language that cannot be read says so and changes nothing", async ({ page }) => {
  await start(page, { settings: "settings.appearance" });
  await page.route(/\/en-[^/]*\.js$/, (route) => route.abort());
  await dialog(page).getByRole("combobox", { name: "语言" }).click();
  await page.getByRole("option", { name: "English" }).click();
  await expect(dialog(page).getByRole("alert")).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("lang", "zh-CN");
});

test("an error in front of the settings stays until it is closed", async ({ page }) => {
  await page.clock.install();
  await start(page, { settings: "settings.appearance", state: "disk-full" });
  await dialog(page).getByText("深色").click();
  const notice = dialog(page).getByRole("alert");
  await expect(notice).toBeVisible();
  await page.clock.runFor(60_000);
  await expect(notice).toBeVisible();
  await expect(notice).not.toHaveAttribute("data-leaving");
});

test("a notice in front of the settings stays while the mouse is on it", async ({ page }) => {
  await page.clock.install();
  await start(page, { settings: "settings.preview" });
  await dialog(page).getByRole("button", { name: "清除缓存" }).click();
  await page.clock.runFor(1000);
  const notice = dialog(page).getByRole("log").getByText("缓存已清除");
  await notice.hover();
  await page.clock.runFor(20_000);
  // Not visible alone: it is that also on its way out.
  await expect(dialog(page).locator("[data-kind='success']")).not.toHaveAttribute("data-leaving");
  await page.mouse.move(5, 5);
  await page.clock.runFor(20_000);
  await expect(notice).toBeHidden();
});

test("a result that is cut shows its text also with the keyboard, every time", async ({ page }) => {
  await start(page, { ...appearance, lang: "en" });
  await search(page).fill("sign-in");
  const name = page.getByRole("option").locator("[data-tip]").first();
  await expect(name).toBeVisible();
  const text = (await name.getAttribute("data-tip")) ?? "";
  const tooltip = page.locator("[popover][aria-hidden]").filter({ hasText: text });
  const all = await page.getByRole("option").count();
  for (let turn = 0; turn < 2; turn++) {
    for (let i = 0; i < all; i++) await page.keyboard.press("ArrowDown");
    await expect(tooltip).toBeVisible();
    await page.keyboard.press("Shift");
    await expect(tooltip).toBeHidden();
  }
});

test("what has the keyboard is never under the faded end", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 480 });
  await start(page, { ...appearance, lang: "en" });
  await dialog(page).getByRole("button", { name: "Close settings" }).focus();
  for (let i = 0; i < 6; i++) {
    await page.keyboard.press("Tab");
    const room = await view(page).evaluate((element) => {
      const end = element.scrollHeight - element.clientHeight - element.scrollTop;
      const focused = document.activeElement?.getBoundingClientRect().bottom ?? 0;
      return end > 1 ? element.getBoundingClientRect().bottom - focused : 56;
    });
    expect(room).toBeGreaterThanOrEqual(56);
  }
  // On the way back there is room for the outline above.
  for (let i = 0; i < 4; i++) {
    await page.keyboard.press("Shift+Tab");
    const room = await view(page).evaluate((element) => {
      const focused = document.activeElement?.getBoundingClientRect().top ?? 0;
      return focused - element.getBoundingClientRect().top;
    });
    expect(room).toBeGreaterThanOrEqual(4);
  }
});

test("high contrast tells the keyboard from the current page of the settings", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await start(page);
  await page.keyboard.press("Control+,");
  await expect(tab(page)).toBeFocused();
  await expect(tab(page)).toHaveCSS("outline-width", "2px");
  await page.keyboard.press("Tab");
  await expect(tab(page)).toHaveCSS("outline-width", "1px");
});

test("every result leads to a setting", async ({ page }) => {
  test.setTimeout(40_000);
  await start(page, { ...appearance, lang: "en" });
  for (const letter of ["e", "a"]) {
    await search(page).fill(letter);
    await expect(page.getByRole("option").first()).toBeVisible();
    // A page as a whole is not marked, see above.
    const results = page.getByRole("option").filter({ hasNotText: /Settings$/ });
    expect(await results.count()).toBeGreaterThan(2);
    for (const result of await results.all()) {
      await result.click();
      await expect(page.locator("[data-found]")).toHaveCount(1);
      // The title of a group leads to the first setting in it.
      const focused = "[data-found] :focus, section:has(> [data-found]) :focus";
      await expect(dialog(page).locator(focused)).toHaveCount(1);
    }
  }
});

test("Esc closes one thing at a time", async ({ page }) => {
  await start(page, appearance);
  await dialog(page).getByRole("combobox", { name: "语言" }).click();
  await expect(page.getByRole("listbox")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("listbox")).toBeHidden();
  await expect(dialog(page)).toBeVisible();
  await search(page).fill("主题");
  await expect(page.getByRole("option")).toHaveCount(1);
  await page.keyboard.down("Escape");
  await page.keyboard.down("Escape");
  await page.keyboard.up("Escape");
  await expect(search(page)).toHaveValue("");
  await expect(tab(page)).toBeVisible();
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
});

test("Esc clears the search before it closes, wherever the keyboard is", async ({ page }) => {
  await start(page, appearance);
  await search(page).fill("动态");
  await expect(page.getByRole("option")).toHaveCount(1);
  await page.keyboard.press("Enter");
  const control = dialog(page).getByRole("combobox", { name: "减少动态效果" });
  await expect(control).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(search(page)).toHaveValue("");
  await expect(control).toBeFocused();
  await search(page).fill("动态");
  await page.keyboard.press("Tab");
  await expect(dialog(page).getByRole("button", { name: "清除输入内容" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(search(page)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
  // What was typed is not there any more when they open again.
  await page.keyboard.press("Control+,");
  await expect(search(page)).toHaveValue("");
});

for (const { width, height } of [
  { width: 1440, height: 900 },
  { width: 1280, height: 720 },
  { width: 720, height: 480 },
]) {
  test(`the window fits, ${width} × ${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await start(page, { ...appearance, lang: "en" });
    const wide = Math.min(1040, width - 32);
    const high = Math.min(720, height - 32);
    await expect(dialog(page)).toHaveCSS("transform", "none");
    expect(await dialog(page).boundingBox()).toEqual({
      x: Math.floor((width - wide) / 2),
      y: Math.floor((height - high) / 2),
      width: wide,
      height: high,
    });
    const shown = page.locator("#settings-panel > *");
    const hidden = await view(page).evaluate((each) => [
      each.scrollWidth - each.clientWidth,
      each.scrollHeight - each.clientHeight,
    ]);
    expect(hidden[0]).toBe(0);
    if (height >= 720) expect(hidden[1]).toBe(0);
    else {
      // The end fades until it is reached.
      await expect(shown).toHaveAttribute("data-more", "true");
      await view(page).evaluate((each) => each.scrollTo(0, each.scrollHeight));
    }
    await expect(shown).not.toHaveAttribute("data-more");
  });
}

for (const look of ["light", "dark"] as const) {
  test(`the search in pictures, ${look}`, async ({ page }) => {
    await start(page, { ...appearance, theme: look });
    await search(page).fill("动");
    await expect(page.getByRole("option")).toHaveCount(9);
    await picture(page, `settings-search-${look}`);
    await page.keyboard.press("Enter");
    await picture(page, `settings-found-${look}`);
    await search(page).fill("主题");
    await expect(page.getByRole("option")).toHaveText(["主题外观"]);
    await page.keyboard.press("Enter");
    await picture(page, `settings-found-theme-${look}`);
    await search(page).fill("打印机");
    await expect(dialog(page).getByText("没有与")).toBeVisible();
    await picture(page, `settings-search-empty-${look}`);
  });
}
