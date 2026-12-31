import { expect, type Page, test } from "@playwright/test";

/** Opens the page about search. `state` is one of those in mock-index.ts. */
async function start(page: Page, state = "", query: Record<string, string> = {}) {
  const all = {
    page: "folder",
    path: "D:\\工作",
    now: "2026-12-30T11:00",
    settings: "settings.index",
    state: state && `index-${state}`,
    ...query,
  };
  await page.goto(`/?${new URLSearchParams(all)}`);
  await expect(dialog(page).getByRole("tab", { selected: true })).toBeFocused();
}
const dialog = (page: Page) => page.getByRole("dialog", { name: /^(设置|Settings)$/ });
const card = (page: Page) => page.locator("#index-status");
const place = (page: Page, name: string) => dialog(page).getByRole("switch", { name, exact: true });
const line = (page: Page, name: string) =>
  page.locator("[data-folder]").filter({ has: page.getByText(name, { exact: true }) });
const notice = (page: Page) => dialog(page).getByRole("log");
const asking = (page: Page) => page.getByRole("dialog", { name: "重建索引？" });
/** What the next folder dialog of the system answers. */
const pick = (page: Page, path: string) =>
  page.evaluate((picked) => sessionStorage.setItem("picked", picked), path);

test.use({ locale: "zh-CN", colorScheme: "light" });

for (const [state, title, button, usable] of [
  ["", "索引已是最新", "重建索引", true],
  ["building", "正在建立索引，已完成 26%", "暂停索引", true],
  ["beginning", "正在建立索引", "暂停索引", true],
  ["rebuilding", "正在重建索引，已完成 62%", "暂停索引", true],
  ["updating", "正在更新索引", "暂停索引", true],
  ["paused", "索引已暂停", "继续索引", true],
  ["failed", "索引未能更新", "重建索引", true],
  ["offline", "索引位置未连接", "重建索引", false],
  ["none", "没有启用的索引位置", "重建索引", false],
] as const) {
  test(`the card says how the index stands: ${title}`, async ({ page }) => {
    await start(page, state);
    await expect(card(page).locator("p").first()).toHaveText(title);
    const press = card(page).getByRole("button", { name: button });
    if (usable) await expect(press).toBeEnabled();
    else {
      await expect(press).toBeDisabled();
      await press.focus();
      await page.keyboard.press("Enter");
      await expect(asking(page)).toHaveCount(0);
    }
    // Numbers that move on are not read out.
    await expect(card(page).getByRole("status")).toHaveText(title.replace(/，.*/, ""));
  });
}

test("the card adds up what is indexed", async ({ page }) => {
  await start(page);
  const summary = card(page).locator("p").last();
  await expect(summary).toHaveText("1,284,306 个项目，2 分钟前更新，占用 412 MB");
  await expect(line(page, "Studio NAS")).toContainText("每 30 分钟检查一次更改");
  await expect(line(page, "Data (D:)")).toContainText("实时更新");
  await expect(line(page, "Data (D:)")).toContainText("612,904 个项目");
  await place(page, "Data (D:)").click();
  await expect(line(page, "Data (D:)")).not.toContainText("个项目");
  await expect(summary).toHaveText("671,402 个项目，2 分钟前更新，占用 412 MB");
});

test("indexing stops and goes on", async ({ page }) => {
  await start(page, "building");
  const button = card(page).getByRole("button");
  await button.focus();
  await page.keyboard.press("Enter");
  await expect(button).toHaveText("继续索引");
  await expect(card(page)).toContainText("索引已暂停");
  // The same button all along, so that it keeps the keyboard.
  await expect(button).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(button).toHaveText("暂停索引");
  await expect(card(page)).toContainText("已完成 26%");
});

test("the index is built again after a question, and a notice tells the end", async ({ page }) => {
  await start(page);
  const button = card(page).getByRole("button");
  await button.focus();
  await page.keyboard.press("Enter");
  await expect(asking(page)).toContainText("重建期间仍可搜索，结果可能不是最新。");
  expect(await asking(page).evaluate((element) => (element as HTMLElement).offsetWidth)).toBe(500);
  await asking(page).getByRole("button", { name: "取消" }).click();
  await expect(asking(page)).toHaveCount(0);
  await expect(button).toBeFocused();
  await expect(card(page)).toContainText("索引已是最新");
  await page.keyboard.press("Enter");
  await asking(page).getByRole("button", { name: "重建索引" }).click();
  await expect(card(page)).toContainText("正在重建索引，已完成 30%");
  await expect(card(page)).toContainText("已完成 80%");
  await expect(notice(page)).toContainText("索引已重建");
  await expect(card(page)).toContainText("索引已是最新");
});

test("an index that cannot be built again says why", async ({ page }) => {
  await start(page, "refuses");
  await card(page).getByRole("button").click();
  await asking(page).getByRole("button", { name: "重建索引" }).click();
  await expect(dialog(page).getByRole("alert")).toContainText("索引未能更新");
  await expect(asking(page)).toHaveCount(0);
  const button = card(page).getByRole("button", { name: "重建索引" });
  await expect(button).toBeEnabled();
  await expect(button).not.toHaveAttribute("aria-busy");
});

test("while a question is open, the keys belong to it", async ({ page }) => {
  await start(page);
  await card(page).getByRole("button").click();
  const buttons = asking(page).getByRole("button");
  await expect(asking(page)).toBeVisible();
  await page.keyboard.press("Control+f");
  await expect(dialog(page).getByRole("combobox", { name: "搜索设置" })).not.toBeFocused();
  const inside = () => asking(page).evaluate((element) => element.contains(document.activeElement));
  for (const key of ["Tab", "Tab", "Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab"]) {
    await page.keyboard.press(key);
    expect(await inside(), key).toBe(true);
  }
  await expect(buttons).toHaveCount(2);
  await page.keyboard.press("Escape");
  await expect(asking(page)).toHaveCount(0);
  await expect(dialog(page)).toBeVisible();
  await expect(card(page).getByRole("button")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
});

test("quick changes do not undo each other", async ({ page }) => {
  await start(page, "slow");
  for (const name of ["Windows (C:)", "Data (D:)", "Studio NAS"]) await place(page, name).click();
  // At once, although each of them takes half a second.
  await expect(card(page)).toContainText("没有启用的索引位置", { timeout: 400 });
  // Meanwhile something changes on the other page.
  await dialog(page).getByRole("tab", { name: "隐私与权限" }).click();
  await dialog(page).getByRole("button", { name: "取消排除" }).first().click();
  await expect(page.locator("[data-folder]")).toHaveCount(1);
  await page.waitForTimeout(2300);
  await expect(page.locator("[data-folder]")).toHaveCount(1);
  await dialog(page).getByRole("tab", { name: "搜索与索引" }).click();
  for (const name of ["Windows (C:)", "Data (D:)", "Studio NAS"]) {
    await expect(place(page, name)).not.toBeChecked();
    await expect(place(page, name)).not.toHaveAttribute("aria-busy");
  }
});

test("a location that cannot be changed returns, and a notice says so", async ({ page }) => {
  await start(page, "refuses");
  await place(page, "Data (D:)").click();
  await expect(dialog(page).getByRole("alert")).toContainText("设置未能保存");
  await expect(place(page, "Data (D:)")).toBeChecked();
  await pick(page, "E:\\素材");
  await dialog(page).getByRole("button", { name: "添加位置" }).click();
  await expect(page.locator("[data-folder]")).toHaveCount(3);
});

test("a location inside another one follows it", async ({ page }) => {
  await start(page, "nested");
  const inner = place(page, "参考资料");
  await expect(line(page, "参考资料")).toContainText("包含在“Data (D:)”中");
  await expect(inner).toBeChecked();
  await expect(inner).toBeDisabled();
  await place(page, "Data (D:)").click();
  // It is what it was before.
  await expect(inner).toBeEnabled();
  await expect(inner).not.toBeChecked();
  await expect(line(page, "参考资料")).toContainText("实时更新");
});

test("a location that is not connected can still be switched off", async ({ page }) => {
  await start(page, "nested");
  await expect(line(page, "Studio NAS")).toContainText("未连接");
  await place(page, "Studio NAS").click();
  await expect(place(page, "Studio NAS")).not.toBeChecked();
});

test("a location that failed says so itself", async ({ page }) => {
  await start(page, "failed");
  await expect(line(page, "Data (D:)")).toContainText("无法更新");
  await expect(line(page, "Data (D:)")).not.toContainText("实时更新");
  await expect(place(page, "Data (D:)")).toHaveAccessibleDescription("无法更新");
  await expect(line(page, "Windows (C:)")).toContainText("实时更新");
});

test("folders of the same name are told apart by their paths", async ({ page }) => {
  await start(page);
  const add = dialog(page).getByRole("button", { name: "添加位置" });
  for (const path of ["E:\\素材", "F:\\素材"]) {
    await pick(page, path);
    await add.click();
    await expect(page.locator(`[data-folder="${path.replace("\\", "\\\\")}"]`)).toBeVisible();
  }
  const same = place(page, "素材");
  await expect(same.first()).toHaveAccessibleDescription("E:\\素材 实时更新");
  await expect(same.last()).toHaveAccessibleDescription("F:\\素材 实时更新");
  // Also for those who see the page, but have no mouse.
  await same.first().focus();
  await page.keyboard.press("Tab");
  await expect(same.last()).toBeFocused();
  await expect(page.locator("[class*=tooltip]")).toHaveText("F:\\素材");
});

test("a location that is switched off is switched on by adding it again", async ({ page }) => {
  await start(page);
  await place(page, "Studio NAS").click();
  await expect(place(page, "Studio NAS")).not.toBeChecked();
  await pick(page, "\\\\nas\\studio");
  await dialog(page).getByRole("button", { name: "添加位置" }).click();
  await expect(place(page, "Studio NAS")).toBeChecked();
  await expect(place(page, "Studio NAS")).toBeFocused();
  await expect(place(page, "Studio NAS")).not.toHaveAttribute("aria-busy");
  await expect(place(page, "Studio NAS")).toBeChecked();
  await expect(page.locator("[data-folder]")).toHaveCount(3);
});

test("numbers that change do not move the text after them", async ({ page }) => {
  await start(page, "building");
  const numbers = [card(page).locator("p").first(), card(page).locator("p").last()];
  for (const each of [...numbers, page.getByText("486,120 个项目")]) {
    await expect(each).toHaveCSS("font-variant-numeric", "tabular-nums");
  }
});

test("a folder is added once, and leaves through its menu", async ({ page }) => {
  await start(page);
  const add = dialog(page).getByRole("button", { name: "添加位置" });
  // Nothing was picked.
  await add.click();
  await expect(page.locator("[data-folder]")).toHaveCount(3);
  await pick(page, "D:\\工作\\归档");
  await add.click();
  await expect(place(page, "Data (D:)")).toBeFocused();
  await pick(page, "E:\\素材");
  await add.click();
  await expect(place(page, "素材")).toBeChecked();
  await expect(add).toBeFocused();
  await pick(page, "e:\\素材\\");
  await add.click();
  await expect(place(page, "素材")).toBeFocused();
  await expect(page.locator("[data-folder]")).toHaveCount(4);
  // Drives are only switched off.
  await place(page, "Data (D:)").focus();
  await page.keyboard.press("Shift+F10");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await place(page, "素材").focus();
  await page.keyboard.press("Shift+F10");
  await expect(page.getByRole("menuitem", { name: "移除" })).toHaveAttribute("data-active");
  // One press closes one thing.
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(place(page, "素材")).toBeFocused();
  await line(page, "素材").click({ button: "right" });
  await page.getByRole("menuitem", { name: "移除" }).click();
  await expect(page.locator("[data-folder]")).toHaveCount(3);
  await expect(add).toBeFocused();
});

test("without the first setting, the others about pinyin wait", async ({ page }) => {
  await start(page);
  const readings = dialog(page).getByRole("switch", { name: "多音字" });
  const sound = (name: string) => dialog(page).getByRole("button", { name, exact: true });
  await expect(sound("z / zh")).toHaveAttribute("aria-pressed", "true");
  await expect(sound("n / l")).toHaveAttribute("aria-pressed", "false");
  await sound("n / l").click();
  await expect(sound("n / l")).toHaveAttribute("aria-pressed", "true");
  await dialog(page).getByRole("switch", { name: "全拼与首字母" }).click();
  await expect(readings).toBeDisabled();
  await expect(readings).toBeChecked();
  await expect(sound("n / l")).toBeDisabled();
  await page.reload();
  await expect(readings).toBeDisabled();
  await dialog(page).getByRole("switch", { name: "全拼与首字母" }).click();
  await expect(readings).toBeEnabled();
  await expect(sound("n / l")).toHaveAttribute("aria-pressed", "true");
});

test("without an index, the page says so and tries again", async ({ page }) => {
  await start(page, "unavailable");
  await expect(card(page)).toContainText("无法读取索引状态");
  // There is no switch for it in the settings.
  await expect(card(page)).toContainText(
    "索引功能当前不可用。请重试；如果问题仍然存在，请重新启动 GoodFiles。",
  );
  await expect(dialog(page).getByRole("button", { name: "添加位置" })).toBeDisabled();
  await card(page).getByRole("button", { name: "重试" }).click();
  await expect(card(page)).toContainText("无法读取索引状态");
  // What does not need it still works.
  await dialog(page).getByRole("switch", { name: "搜索文件内容" }).click();
  await expect(dialog(page).getByRole("switch", { name: "搜索文件内容" })).not.toBeChecked();
  await dialog(page).getByRole("tab", { name: "隐私与权限" }).click();
  await expect(dialog(page).getByRole("button", { name: "添加文件夹" })).toBeDisabled();
});

test("what can be done on the page is found", async ({ page }) => {
  await start(page);
  for (const [text, result, focused] of [
    ["重建索引", "重建索引搜索与索引", "重建索引"],
    ["暂停索引", "重建索引搜索与索引 · 暂停索引", "重建索引"],
    ["添加位置", "索引位置搜索与索引 · 添加位置", "Windows (C:)"],
    ["索引位置", "索引位置搜索与索引", "Windows (C:)"],
  ] as const) {
    await dialog(page).getByRole("combobox", { name: "搜索设置" }).fill(text);
    await expect(page.getByRole("option").first()).toHaveText(result);
    await page.keyboard.press("Enter");
    const control = page.locator("#settings-panel :focus");
    await expect(control).toHaveAccessibleName(focused);
    await expect(page.locator("[data-found]")).toHaveCount(1);
  }
});

for (const [width, below] of [
  [1440, false],
  [1280, false],
  [800, true],
] as const) {
  test(`the sounds have room, ${width} wide`, async ({ page }) => {
    await page.setViewportSize({ width, height: 720 });
    await start(page, "", { lang: "en" });
    // Not while the window is still growing.
    await expect(dialog(page)).toHaveCSS("transform", "none");
    const row = page.locator("[id='settings.index.fuzzySounds']");
    const title = await row.getByText("Fuzzy Pinyin").boundingBox();
    const first = await row.getByRole("button").first().boundingBox();
    const last = await row.getByRole("button").last().boundingBox();
    if (!title || !first || !last) throw new Error("Not on screen");
    expect(first.y >= title.y + title.height).toBe(below);
    if (!below) expect(last.y).toBe(first.y);
    const wide = await page
      .locator("#settings-panel [data-scroll-area]")
      .evaluate((view) => view.scrollWidth - view.clientWidth);
    expect(wide).toBe(0);
  });
}
