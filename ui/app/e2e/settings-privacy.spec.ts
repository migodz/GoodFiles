import { expect, type Page, test } from "@playwright/test";

/** Opens the page about privacy. The states are in mock-activity.ts and mock-index.ts. */
async function start(page: Page, state = "", query: Record<string, string> = {}) {
  const all = {
    page: "folder",
    path: "D:\\工作",
    now: "2026-12-30T11:00",
    settings: "settings.privacy",
    state,
    ...query,
  };
  await page.goto(`/?${new URLSearchParams(all)}`);
  await expect(dialog(page).getByRole("tab", { selected: true })).toBeFocused();
}
const dialog = (page: Page) => page.getByRole("dialog", { name: /^(设置|Settings)$/ });
const heading = (page: Page) => dialog(page).getByRole("heading", { level: 2 });
const search = (page: Page) => dialog(page).getByRole("combobox", { name: "搜索设置" });
const folders = (page: Page) => page.locator("[data-folder]");
const include = (page: Page, path: string) =>
  folders(page).filter({ hasText: path }).getByRole("button", { name: "取消排除" });
const addFolder = (page: Page) => dialog(page).getByRole("button", { name: "添加文件夹" });
const view = (page: Page) =>
  page.locator("#settings-panel [data-scroll-area]").filter({ visible: true });
const list = (page: Page) => dialog(page).getByRole("grid", { name: "操作记录" });
const picture = (page: Page, name: string) =>
  page.screenshot({ animations: "disabled", path: `test-results/screenshots/${name}.png` });
const pick = (page: Page, path: string) =>
  page.evaluate((picked) => sessionStorage.setItem("picked", picked), path);

test.use({ locale: "zh-CN", colorScheme: "light" });

test("the card says who can read what", async ({ page }) => {
  const card = page.locator("#privacy-status");
  await start(page);
  await expect(card).toContainText("GoodFiles 仅在本机处理和保存数据");
  await expect(card).toContainText("没有应用可以访问您的文件。");
  // There is no page about applications yet, so nothing leads to it.
  await expect(card.getByRole("button")).toHaveCount(0);
  await search(page).fill("管理应用");
  await expect(dialog(page).getByText("没有与“管理应用”匹配的设置")).toBeVisible();
  await start(page, "apps-connected");
  await expect(card).toContainText("2 个应用可通过 MCP 服务访问您指定的文件夹。");
  await start(page, "apps-cloud");
  await expect(card).toContainText("使用云端模型时，部分文件内容会发送至云端服务商");
  await expect(card).toContainText("2 个应用");
});

test("nothing is claimed about privacy while it cannot be read", async ({ page }) => {
  const card = page.locator("#privacy-status");
  await start(page, "apps-unknown");
  await expect(card).toContainText("无法读取隐私状态");
  await expect(card).not.toContainText("仅在本机处理");
  await expect(card).not.toContainText("个应用");
  await expect(card.getByRole("status")).toHaveText("无法读取隐私状态");
  await card.getByRole("button", { name: "重试" }).focus();
  await page.keyboard.press("Enter");
  await expect(card).toContainText("使用云端模型时，部分文件内容会发送至云端服务商");
  await expect(card).toContainText("2 个应用");
  // The button is gone, and the keyboard goes on from here.
  await expect(card).toBeFocused();
});

test("nothing is promised that is not there", async ({ page }) => {
  await start(page);
  await expect(dialog(page).getByRole("radio", { name: "每次询问" })).toBeChecked();
  await expect(dialog(page).getByText("错误报告")).toHaveCount(0);
});

test("excluded folders leave one by one, and the keyboard goes on", async ({ page }) => {
  await start(page);
  await expect(folders(page)).toHaveText([/1,204 个项目$/, /\D36 个项目$/]);
  await expect(include(page, "财务")).toHaveAccessibleDescription("D:\\财务");
  await include(page, "财务").focus();
  await page.keyboard.press("Enter");
  await expect(include(page, "证件")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(folders(page)).toHaveCount(0);
  await expect(addFolder(page)).toBeFocused();
});

test("a folder is excluded once", async ({ page }) => {
  await start(page);
  for (const path of ["d:\\财务\\", "D:\\财务\\2026\\发票"]) {
    await pick(page, path);
    await addFolder(page).click();
    await expect(include(page, "财务")).toBeFocused();
  }
  await expect(folders(page)).toHaveCount(2);
  await pick(page, "D:\\财务报告");
  await addFolder(page).click();
  // Only what is there already takes the keyboard.
  await expect(addFolder(page)).toBeFocused();
  await expect(folders(page)).toHaveCount(3);
  await expect(include(page, "财务报告")).toHaveAccessibleDescription("D:\\财务报告");
  await expect(folders(page).last()).toHaveText(/124 个项目$/);
});

test("a folder that cannot be excluded goes again, and a notice says so", async ({ page }) => {
  await start(page, "index-refuses");
  await include(page, "财务").click();
  await expect(dialog(page).getByRole("alert")).toContainText("设置未能保存");
  await expect(folders(page)).toHaveCount(2);
});

test("folders are not counted while another page covers them", async ({ page }) => {
  await start(page, "index-counts-slow");
  await expect(folders(page)).toHaveCount(2);
  await dialog(page).getByRole("button", { name: "查看" }).click();
  await expect(heading(page)).toHaveText("操作记录");
  // Long enough for both.
  await page.waitForTimeout(2500);
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(heading(page)).toHaveText("隐私与权限");
  await expect(folders(page).first()).not.toContainText("个项目", { timeout: 1 });
  await expect(folders(page)).toHaveText([/1,204 个项目$/, /36 个项目$/]);
});

test("a folder that is not there says so", async ({ page }) => {
  await start(page, "index-nested");
  await expect(folders(page)).toContainText(["未找到", "未找到"]);
  await expect(include(page, "财务")).toHaveAccessibleDescription("D:\\财务 未找到");
});

test("a long path is folded in its middle", async ({ page }) => {
  await page.setViewportSize({ width: 940, height: 720 });
  await start(page, "index-nested");
  const long = folders(page).last();
  const shown = long.getByText("…");
  await expect(shown).toHaveText(
    "D:\\…\\Contracts and quotations of the autumn catalogue\\证件扫描件",
    { useInnerText: true },
  );
  // The folder itself says most, so the one before it gives way.
  await page.setViewportSize({ width: 800, height: 720 });
  await expect(shown).toHaveText(/^D:\\…\\Contracts.+….+\\证件扫描件$/, { useInnerText: true });
  expect(await shown.evaluate((element) => element.scrollWidth - element.clientWidth)).toBe(0);
  await expect(long.getByRole("button")).toHaveAccessibleDescription(
    "D:\\工作\\归档\\2024\\Contracts and quotations of the autumn catalogue\\证件扫描件 未找到",
  );
  // Not while the window is still growing.
  await expect(dialog(page)).toHaveCSS("transform", "none");
  await shown.hover();
  await expect(page.locator("[class*=tooltip]")).toHaveText(
    "D:\\工作\\归档\\2024\\Contracts and quotations of the autumn catalogue\\证件扫描件",
  );
});

test("how long the activity is kept can be chosen", async ({ page }) => {
  await start(page);
  const kept = dialog(page).getByRole("combobox", { name: "操作记录" });
  await expect(kept).toHaveText("保留 30 天");
  await kept.click();
  await expect(page.getByRole("option")).toHaveText([
    "保留 7 天",
    "保留 30 天",
    "保留 90 天",
    "保留 365 天",
    "不自动清除",
  ]);
  await page.getByRole("option", { name: "不自动清除" }).click();
  const stored = await page.evaluate(() => sessionStorage.getItem("settings"));
  expect(JSON.parse(stored ?? "{}")).toEqual({ "settings.historyDays": 0 });
  await page.reload();
  await expect(kept).toHaveText("不自动清除");
});

test.describe("clearing everything", () => {
  const button = (page: Page) => dialog(page).getByRole("button", { name: "清除记录…" });
  const question = (page: Page) => page.getByRole("dialog", { name: "清除全部记录？" });
  const confirm = (page: Page) => question(page).getByRole("button", { name: "清除记录" });

  test("is asked about, with the safe answer first", async ({ page }) => {
    await start(page);
    await button(page).focus();
    await page.keyboard.press("Enter");
    await expect(question(page).getByRole("button", { name: "取消" })).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(question(page)).toHaveCount(0);
    await expect(button(page)).toBeFocused();
    await button(page).click();
    await confirm(page).click();
    await expect(dialog(page).getByRole("log")).toContainText("记录已清除");
    await dialog(page).getByRole("button", { name: "查看" }).click();
    await expect(dialog(page).getByText("没有操作记录")).toBeVisible();
  });

  test("goes on after a failure, and tells each of them", async ({ page }) => {
    await start(page, "history-in-use");
    await button(page).click();
    await confirm(page).click();
    const alerts = dialog(page).getByRole("alert");
    // The one after it was tried as well.
    await expect(alerts).toContainText(["无法清除操作记录", "无法清除保存的文件夹内容"]);
    await expect(button(page)).not.toHaveAttribute("aria-busy");
  });

  test("a second time takes back what the first one said", async ({ page }) => {
    await start(page, "history-in-use-once");
    await button(page).click();
    await confirm(page).click();
    const alerts = dialog(page).getByRole("alert");
    // One more is waiting for its turn.
    await expect(alerts).toHaveCount(3);
    await expect(button(page)).not.toHaveAttribute("aria-busy");
    await button(page).click();
    await confirm(page).click();
    await expect(dialog(page).getByRole("log")).toContainText("记录已清除");
    await expect(alerts).toHaveCount(0);
    await page.waitForTimeout(500);
    await expect(alerts).toHaveCount(0);
  });

  test("also empties the activity that was opened meanwhile", async ({ page }) => {
    await start(page, "history-clear-slow");
    await button(page).click();
    await confirm(page).click();
    await dialog(page).getByRole("button", { name: "查看" }).click();
    await expect(page.locator("#activity-0")).toBeVisible();
    await list(page).focus();
    await expect(dialog(page).getByText("没有操作记录")).toBeVisible();
    await expect(list(page)).toHaveCount(0);
    // The keyboard is still in the page.
    expect(await view(page).evaluate((element) => element.contains(document.activeElement))).toBe(
      true,
    );
  });
});

test("buttons say what they are for, and are found by their text", async ({ page }) => {
  await start(page);
  await expect(dialog(page).getByRole("button", { name: "查看" })).toHaveAccessibleDescription(
    "用于撤销，以及查看 AI 和 MCP 应用所做的更改。",
  );
  await expect(dialog(page).getByRole("button", { name: "清除记录…" })).toHaveAccessibleDescription(
    "包括最近使用、搜索和操作记录，清除后无法撤销此前的操作。",
  );
  await search(page).fill("清除记录");
  await expect(page.getByRole("option").first()).toContainText("清除全部记录");
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByRole("button", { name: "清除记录…" })).toBeFocused();
});

test.describe("the activity", () => {
  const open = (page: Page) => dialog(page).getByRole("button", { name: "查看" });
  const back = (page: Page) => dialog(page).getByRole("button", { name: "后退", exact: true });

  test("opens in the page and gives everything back", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 560 });
    await start(page);
    const title = () => heading(page).evaluate((element) => element.getBoundingClientRect().left);
    // Not while the window is still growing.
    await expect(dialog(page)).toHaveCSS("transform", "none");
    const before = await title();
    await view(page).evaluate((element) => element.scrollTo(0, 200));
    await open(page).focus();
    const scrolled = await view(page).evaluate((element) => element.scrollTop);
    expect(scrolled).toBeGreaterThan(0);
    for (const leave of [
      () => page.keyboard.press("Alt+ArrowLeft"),
      () => back(page).click(),
      () => page.keyboard.press("Enter"),
    ]) {
      await page.keyboard.press("Enter");
      await expect(heading(page)).toHaveText("操作记录");
      await expect(back(page)).toBeFocused();
      expect(await back(page).evaluate((element) => (element as HTMLElement).offsetWidth)).toBe(28);
      expect(await title()).toBe(before + 36);
      await expect(dialog(page).getByRole("tab", { selected: true })).toHaveText("隐私与权限");
      expect(await view(page).evaluate((element) => element.scrollTop)).toBe(0);
      await leave();
      await expect(heading(page)).toHaveText("隐私与权限");
      await expect(open(page)).toBeFocused();
      expect(await view(page).evaluate((element) => element.scrollTop)).toBe(scrolled);
    }
  });

  test("goes when another page or setting is chosen", async ({ page }) => {
    await start(page);
    await open(page).click();
    await expect(heading(page)).toHaveText("操作记录");
    // Also the page it belongs to.
    await dialog(page).getByRole("tab", { name: "隐私与权限" }).click();
    await expect(heading(page)).toHaveText("隐私与权限");
    await open(page).click();
    await search(page).fill("最近使用的文件");
    await page.keyboard.press("Enter");
    await expect(heading(page)).toHaveText("隐私与权限");
    await expect(dialog(page).getByRole("switch", { name: "最近使用的文件" })).toBeFocused();
    await open(page).click();
    await search(page).fill("重建");
    await expect(heading(page)).toHaveText("操作记录");
    // One press closes one thing.
    await search(page).press("Escape");
    await expect(search(page)).toHaveValue("");
    await expect(heading(page)).toHaveText("操作记录");
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toBeHidden();
    await page.keyboard.press("Control+,");
    await expect(heading(page)).toHaveText("隐私与权限");
  });

  test("says what was done, by whom and when", async ({ page }) => {
    await start(page, "apps-connected");
    await open(page).click();
    const rows = list(page).getByRole("row");
    await expect(rows.nth(0)).toContainText("已将 12 个项目移到“样片”");
    await expect(rows.nth(0)).toContainText("您 · 今天 10:42");
    await expect(rows.nth(1)).toContainText("AI · 今天 05:42");
    await expect(rows.nth(4)).toContainText("Desk Assistant，通过 MCP 服务 · 昨天 14:42");
    await expect(rows.nth(3)).toContainText("已撤销");
    await expect(rows.nth(3).getByRole("button")).toHaveCount(0);
    // It cannot be undone, and nothing says that it could.
    await expect(rows.nth(8)).toContainText("已永久删除 1,204 个项目");
    await expect(rows.nth(8).getByRole("button")).toHaveCount(0);
  });

  test("is one stop for the keyboard, and takes changes back", async ({ page }) => {
    await start(page);
    await open(page).click();
    // It is there a moment later.
    await expect(heading(page)).toHaveText("操作记录");
    await page.keyboard.press("Tab");
    await expect(dialog(page).getByRole("button", { name: "关闭设置" })).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(list(page)).toBeFocused();
    await expect(page.locator("#activity-0")).toBeVisible();
    await page.keyboard.press("ArrowDown");
    const second = page.locator("#activity-1");
    await expect(list(page)).toHaveAttribute("aria-activedescendant", "activity-1");
    await page.keyboard.press("Enter");
    await expect(second).toContainText("已撤销");
    await expect(second.getByRole("button")).toHaveCount(0);
    await expect(list(page)).toBeFocused();
    await page.locator("#activity-2").getByRole("button", { name: "撤销" }).click();
    await expect(page.locator("#activity-2")).toContainText("已撤销");
    await expect(list(page)).toBeFocused();
    await expect(list(page)).toHaveAttribute("aria-activedescendant", "activity-2");
    // The row with the keyboard is never under the faded end.
    for (let i = 0; i < 12; i++) await page.keyboard.press("ArrowDown");
    const room = await view(page).evaluate((element) => {
      const row = document.querySelector("#activity-14")?.getBoundingClientRect();
      return element.getBoundingClientRect().bottom - (row?.bottom ?? Number.NaN);
    });
    expect(room).toBeGreaterThanOrEqual(56);
  });

  test("keys that come before the first rows do no harm", async ({ page }) => {
    await start(page, "history-slow");
    await open(page).click();
    await list(page).focus();
    for (const key of ["ArrowDown", "End", "Enter"]) await page.keyboard.press(key);
    await expect(list(page)).toHaveAttribute("aria-busy", "true");
    await expect(page.locator("#activity-0")).toBeVisible();
    await expect(list(page)).toHaveAttribute("aria-activedescendant", "activity-0");
    await expect(page.locator("#activity-0").getByRole("button")).toBeVisible();
  });

  test("a change that cannot be taken back says why", async ({ page }) => {
    await start(page, "history-changed");
    await open(page).click();
    const undo = page.locator("#activity-0").getByRole("button", { name: "撤销" });
    await undo.click();
    await expect(dialog(page).getByRole("alert")).toBeVisible();
    await expect(undo).toBeVisible();
    await expect(undo).not.toHaveAttribute("aria-busy");
  });

  test("says when a change is taken back, and why one cannot be", async ({ page }) => {
    await start(page);
    await open(page).click();
    await expect(page.locator("#activity-0")).toBeVisible();
    await list(page).focus();
    const status = view(page).getByRole("status");
    await expect(status).toHaveText("");
    await page.keyboard.press("Enter");
    await expect(status).toHaveText("已撤销");
    for (let i = 0; i < 8; i++) await page.keyboard.press("ArrowDown");
    await expect(page.locator("#activity-8")).toContainText("已永久删除");
    await page.keyboard.press("Enter");
    await expect(dialog(page).getByRole("log")).toContainText("永久删除的项目无法还原");
  });

  test("knows what is still being taken back when it is opened again", async ({ page }) => {
    await start(page, "history-undo-slow");
    await open(page).click();
    const first = page.locator("#activity-0");
    await first.getByRole("button", { name: "撤销" }).click();
    await page.keyboard.press("Alt+ArrowLeft");
    await expect(heading(page)).toHaveText("隐私与权限");
    await open(page).click();
    await expect(first.getByRole("button", { name: "撤销" })).toHaveAttribute("aria-busy", "true");
    await expect(first).toContainText("已撤销");
    await expect(first.getByRole("button")).toHaveCount(0);
  });

  for (const [lang, width, before, after] of [
    ["zh-CN", 1440, "已将“《山与水》", ".docx”移到“归档”"],
    ["zh-CN", 800, "已将“《山与水》", ".docx”移到“归档”"],
    ["en", 800, "Moved “《山与水》", ".docx” to “归档”"],
  ] as const) {
    test(`a long name leaves room for what was done, ${lang}, ${width} wide`, async ({ page }) => {
      await page.setViewportSize({ width, height: 560 });
      await start(page, "", { lang });
      await dialog(page)
        .getByRole("button", { name: /^(查看|View)$/ })
        .click();
      const rows = dialog(page).getByRole("grid");
      await expect(page.locator("#activity-0")).toBeVisible();
      // Not while the window is still growing.
      await expect(dialog(page)).toHaveCSS("transform", "none");
      await rows.focus();
      for (let i = 0; i < 13; i++) await page.keyboard.press("ArrowDown");
      const line = page.locator("#activity-13").getByText(/…/).first();
      const text = (await line.textContent()) ?? "";
      expect(text.startsWith(before), text).toBe(true);
      // Two letters of the name as well, which tell versions apart.
      expect(text.endsWith(`求）${after}`), text).toBe(true);
      expect(await line.evaluate((each) => each.scrollWidth - each.clientWidth)).toBe(0);
      // All of it for the keyboard, and for screen readers.
      const whole = "后期调色要求）.docx";
      await expect(page.locator("[class*=tooltip]")).toContainText(whole);
      await expect(page.locator("#activity-13").getByRole("gridcell").first()).toContainText(whole);
    });
  }

  test("shows the row that the keyboard is at when more is read", async ({ page }) => {
    await start(page);
    await open(page).click();
    await expect(page.locator("#activity-0")).toBeVisible();
    await list(page).focus();
    await page.keyboard.press("End");
    const at = Number((await list(page).getAttribute("aria-activedescendant"))?.split("-")[1]);
    await expect(page.locator(`#activity-${at + 1}`)).toBeAttached();
    const below = () =>
      view(page).evaluate((element, id) => {
        const row = document.getElementById(id)?.getBoundingClientRect();
        return element.getBoundingClientRect().bottom - (row?.bottom ?? Number.NaN);
      }, `activity-${at}`);
    await expect.poll(below).toBeGreaterThanOrEqual(56);
  });

  test("is read in parts, and draws only what is seen", async ({ page }) => {
    await start(page, "history-long");
    await open(page).click();
    await expect(list(page).getByRole("row").first()).toBeVisible();
    await expect(list(page)).toHaveAttribute("aria-rowcount", "-1");
    const height = () => view(page).evaluate((element) => element.scrollHeight);
    const first = await height();
    // Not all of it at once.
    expect(first).toBeLessThan(53 * 151);
    await list(page).focus();
    for (let i = 0; i < 4; i++) {
      const before = await height();
      await page.keyboard.press("End");
      await expect.poll(height).toBeGreaterThan(before);
    }
    expect(await list(page).getByRole("row").count()).toBeLessThan(60);
  });

  test("ends where nothing more is there", async ({ page }) => {
    await start(page);
    await open(page).click();
    await expect(list(page)).toBeVisible();
    await expect
      .poll(async () => {
        await list(page).press("End");
        return list(page).getAttribute("aria-rowcount");
      })
      .toBe("130");
    await page.keyboard.press("End");
    await expect(page.locator("#activity-129")).toBeInViewport({ ratio: 1 });
  });

  test("can be read again after a failure", async ({ page }) => {
    await start(page, "history-fails");
    await open(page).click();
    await expect(dialog(page).getByRole("alert")).toContainText("无法读取操作记录");
    await picture(page, "settings-activity-failed");
    await dialog(page).getByRole("button", { name: "重试" }).press("Enter");
    await expect(page.locator("#activity-0")).toBeVisible();
    await expect(list(page)).toBeFocused();
  });

  test("keeps what it has when the rest cannot be read", async ({ page }) => {
    await start(page, "history-breaks");
    await open(page).click();
    await expect(list(page)).toBeVisible();
    await list(page).press("End");
    const retry = dialog(page).getByRole("button", { name: "重试" });
    await expect(page.locator("#activity-49")).toBeVisible();
    const alert = dialog(page).getByRole("alert");
    await expect(alert).toContainText("无法读取其余的操作记录");
    await expect(alert).toContainText("发生内部错误。请重试");
    await retry.click();
    await expect(retry).toHaveCount(0);
    await list(page).press("End");
    await expect(page.locator("#activity-99")).toBeAttached();
  });

  test("says when there is nothing", async ({ page }) => {
    await start(page, "history-empty");
    await open(page).click();
    await expect(dialog(page).getByText("没有操作记录")).toBeVisible();
    await picture(page, "settings-activity-empty");
  });

  for (const [id, query, size] of [
    ["light-zh", { theme: "light" }, [1440, 900]],
    ["dark-zh", { theme: "dark" }, [1440, 900]],
    ["dark-en", { theme: "dark", lang: "en" }, [1280, 720]],
    ["light-en-small", { theme: "light", lang: "en" }, [800, 560]],
  ] as const) {
    test(`in pictures, ${id}`, async ({ page }) => {
      const [width, height] = size;
      await page.setViewportSize({ width, height });
      await start(page, "apps-connected", query);
      await dialog(page)
        .getByRole("button", { name: /^(查看|View)$/ })
        .click();
      await expect(page.locator("#activity-0")).toBeVisible();
      await picture(page, `settings-activity-${id}`);
    });
  }
});
