import { expect, type Page, test } from "@playwright/test";

/** Opens the page about the application. The states are in mock-about.ts. */
async function start(page: Page, state = "", query: Record<string, string> = {}) {
  const all = {
    page: "folder",
    path: "D:\\工作",
    now: "2026-12-30T11:00",
    settings: "settings.about",
    state,
    ...query,
  };
  await page.goto(`/?${new URLSearchParams(all)}`);
  await expect(dialog(page).getByRole("tab", { selected: true })).toBeFocused();
}
const dialog = (page: Page) => page.getByRole("dialog", { name: /^(设置|Settings)$/ });
const heading = (page: Page) => dialog(page).getByRole("heading", { level: 2 });
const card = (page: Page) => page.locator("#about-version");
const button = (page: Page, name: string) =>
  dialog(page).getByRole("button", { name, exact: true });
const search = (page: Page) => dialog(page).getByRole("combobox", { name: "搜索设置" });
const said = (page: Page) => dialog(page).getByRole("log");
const tooltip = (page: Page) => page.locator("[class*=tooltip]");
const stored = (page: Page) =>
  page.evaluate(() => JSON.parse(sessionStorage.getItem("settings") ?? "{}"));
const remember = (page: Page, key: string, value: string) =>
  page.evaluate(([name = "", text = ""]) => sessionStorage.setItem(name, text), [key, value]);
const recall = (page: Page, key: string) =>
  page.evaluate((name) => sessionStorage.getItem(name), key);
const picture = (page: Page, name: string) =>
  page.screenshot({ animations: "disabled", path: `test-results/screenshots/${name}.png` });

test.use({ locale: "zh-CN", colorScheme: "light" });

test("stands where the design has it", async ({ page }) => {
  await start(page);
  await expect(dialog(page)).toHaveCSS("transform", "none");
  const box = async (selector: string) => {
    const of = (each: string) =>
      page.locator(each).evaluate((element) => {
        const { x, y, width, height } = element.getBoundingClientRect();
        return { x, y, width, height };
      });
    const [own, window] = [await of(selector), await of("dialog[open]")];
    return [own.x - window.x, own.y - window.y, own.width, own.height];
  };
  expect(await box("#about-version")).toEqual([264, 74, 740, 120]);
  expect(await box("[id='settings.about.autoUpdate']")).toEqual([264, 200, 740, 53]);
  expect(await box("[id='settings.about.sectionSettings']")).toEqual([264, 321, 740, 22]);
  expect(await box("[id='settings.about.backup']")).toEqual([264, 347, 740, 53]);
  expect(await box("[id='settings.about.sectionSupport']")).toEqual([264, 468, 740, 22]);
  expect(await box("[id='settings.about.releaseNotes']")).toEqual([264, 494, 740, 46]);
  expect(await box("[id='settings.about.licenses']")).toEqual([264, 632, 740, 45]);
  // The card keeps its height without the line about the update.
  await start(page, "update-idle");
  await expect(dialog(page)).toHaveCSS("transform", "none");
  expect((await box("#about-version"))[3]).toBe(120);
});

test.describe("the update", () => {
  for (const [state, text, name] of [
    ["", "已是最新版本，上次检查：今天 09:30", "检查更新"],
    ["update-available", "有可用更新：1.1.0", "下载"],
    ["update-ready", "更新已下载，重新启动 GoodFiles 后安装。", "重新启动"],
    ["update-check-fails", "无法检查更新。请检查网络连接后重试。", "重试"],
    ["update-install-fails", "更新未能安装，当前版本可继续使用。请重试。", "重试"],
  ] as const) {
    test(`says what it is and what can be done, ${name} ${state}`, async ({ page }) => {
      await start(page, state);
      await expect(card(page).getByRole("paragraph").last()).toHaveText(text);
      await expect(card(page).getByRole("status")).toHaveText(text);
      await expect(card(page).getByRole("button")).toHaveText(name);
    });
  }

  test("has nothing to say before it was checked", async ({ page }) => {
    await start(page, "update-idle");
    await expect(card(page).getByRole("paragraph")).toHaveCount(2);
    await expect(button(page, "检查更新")).not.toHaveAttribute("aria-disabled");
  });

  test("is checked while the button keeps its text and says why it waits", async ({ page }) => {
    await start(page, "update-checking");
    const check = button(page, "检查更新");
    await expect(check).toHaveAttribute("aria-disabled", "true");
    await expect(check).toHaveAccessibleDescription("正在检查更新");
    await expect(check.locator("[class*=spinner]")).toHaveCount(0);
    await check.hover();
    await expect(tooltip(page)).toHaveText("正在检查更新");
  });

  test("is found, downloaded and installed by keyboard", async ({ page }) => {
    await start(page, "update-idle");
    await button(page, "检查更新").focus();
    await page.keyboard.press("Enter");
    await expect(card(page)).toContainText("正在检查更新");
    await expect(button(page, "检查更新")).toBeFocused();
    await expect(card(page)).toContainText("正在下载更新，已完成 35%");
    await expect(card(page).getByRole("button")).toHaveCount(0);
    // The button is gone, but not the place in the window.
    await expect(card(page)).toBeFocused();
    // The percent is not read out again and again.
    await expect(card(page).getByRole("status")).toHaveText("正在下载更新，已完成 0%");
    await expect(button(page, "重新启动")).toBeVisible();
    await page.keyboard.press("Tab");
    await expect(button(page, "重新启动")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect.poll(() => recall(page, "restarted")).toBe("yes");
  });

  test("waits for a press when it is not automatic", async ({ page }) => {
    await start(page, "update-idle");
    await dialog(page).getByRole("switch", { name: "自动更新" }).click();
    expect(await stored(page)).toEqual({ "settings.autoUpdate": false });
    await button(page, "检查更新").click();
    await button(page, "下载").click();
    await expect(card(page)).toContainText("正在下载更新");
    await expect(button(page, "重新启动")).toBeVisible();
  });

  test("is looked for again in another channel", async ({ page }) => {
    await start(page);
    await dialog(page).getByRole("radio", { name: "预览版" }).click();
    await expect(card(page)).toContainText("正在检查更新");
    expect(await stored(page)).toEqual({ "settings.updateChannel": "preview" });
  });

  test("belongs to the administrator where there is one", async ({ page }) => {
    await start(page, "update-managed");
    const reason = "更新由系统管理员管理。";
    await expect(button(page, "检查更新")).toHaveAccessibleDescription(reason);
    for (const control of [
      button(page, "检查更新"),
      dialog(page).getByRole("switch", { name: "自动更新" }),
      dialog(page).getByRole("radio", { name: "预览版" }),
    ]) {
      await expect(control).toHaveAttribute("aria-disabled", "true");
      await control.hover();
      await expect(tooltip(page)).toHaveText(reason);
      await control.click({ force: true });
    }
    expect(await stored(page)).toEqual({});
  });
});

test.describe("a restart while files are transferred", () => {
  const question = (page: Page) => page.getByRole("dialog", { name: "传输完成后重新启动？" });

  test("is asked about, waits, and can be called off", async ({ page }) => {
    await start(page, "update-transfers");
    await button(page, "重新启动").click();
    await expect(question(page)).toContainText("2 项传输尚未完成。");
    await question(page).getByRole("button", { name: "取消" }).click();
    await expect(question(page)).toHaveCount(0);
    await expect(button(page, "重新启动")).toBeFocused();
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect(question(page)).toHaveCount(0);
    await expect(card(page)).toContainText("传输全部完成后重新启动。");
    await expect(button(page, "取消")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(button(page, "重新启动")).toBeFocused();
    await expect(card(page)).toContainText("更新已下载");
    await button(page, "重新启动").click();
    await question(page).getByRole("button", { name: "完成后重新启动" }).click();
    await expect(question(page)).toHaveCount(0);
    await expect(button(page, "取消")).toBeVisible();
    expect(await recall(page, "restarted")).toBeNull();
    await page.evaluate(() => dispatchEvent(new Event("transfers-end")));
    await expect.poll(() => recall(page, "restarted")).toBe("yes");
  });
});

test.describe("the settings as a file", () => {
  test("are exported", async ({ page }) => {
    await start(page);
    // Nothing was chosen.
    await button(page, "导出…").click();
    await expect(button(page, "导出…")).not.toHaveAttribute("aria-busy");
    await expect(said(page)).toHaveText("");
    await remember(page, "picked", "D:\\备份\\我的设置.json");
    await button(page, "导出…").click();
    await expect(said(page)).toContainText("设置已导出到“我的设置.json”");
    expect(await recall(page, "exported")).toBe("D:\\备份\\我的设置.json");
  });

  test("are imported, and what the file does not have stays", async ({ page }) => {
    await start(page);
    await dialog(page).getByRole("switch", { name: "自动更新" }).click();
    await remember(page, "picked", "D:\\备份\\我的设置.json");
    await button(page, "导入…").click();
    await expect(said(page)).toContainText("设置已导入");
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await expect(dialog(page).getByRole("switch", { name: "自动更新" })).not.toBeChecked();
  });

  test("stay as they are when the file is none of ours", async ({ page }) => {
    await start(page, "backup-broken");
    await remember(page, "picked", "D:\\备份\\清单.json");
    await button(page, "导入…").click();
    await expect(dialog(page).getByRole("alert")).toContainText(
      "无法导入“清单.json”，该文件不是有效的 GoodFiles 设置文件。",
    );
    expect(await stored(page)).toEqual({});
  });
});

test.describe("the defaults", () => {
  const question = (page: Page) => page.getByRole("dialog", { name: "恢复默认设置？" });
  const change = async (page: Page) => {
    await remember(
      page,
      "settings",
      JSON.stringify({ "settings.theme": "dark", "settings.historyDays": 90 }),
    );
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  };

  test("return after a question, but not for how long the history is kept", async ({ page }) => {
    await start(page);
    await change(page);
    await button(page, "恢复默认…").focus();
    await page.keyboard.press("Enter");
    await expect(question(page).getByRole("button", { name: "恢复默认设置" })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(question(page)).toHaveCount(0);
    await expect(button(page, "恢复默认…")).toBeFocused();
    expect(await stored(page)).toHaveProperty(["settings.theme"], "dark");
    await page.keyboard.press("Enter");
    await question(page).getByRole("button", { name: "恢复默认设置" }).press("Enter");
    await expect(said(page)).toContainText("已恢复默认设置");
    await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
    expect(await stored(page)).toEqual({ "settings.historyDays": 90 });
  });

  test("do not return when they cannot be stored", async ({ page }) => {
    await start(page, "disk-full");
    await change(page);
    await button(page, "恢复默认…").click();
    await question(page).getByRole("button", { name: "恢复默认设置" }).click();
    await expect(dialog(page).getByRole("alert")).toContainText("设置未能保存");
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  });
});

test("pages in the web open in the browser", async ({ page, context }) => {
  await context.route("https://github.com/**", (route) => route.fulfill({ body: "" }));
  await start(page);
  for (const [name, address] of [
    ["更新日志", /GoodFiles\/releases$/],
    ["帮助文档", /GoodFiles#readme$/],
    ["反馈问题", /GoodFiles\/issues$/],
  ] as const) {
    const opened = context.waitForEvent("page");
    await button(page, name).click();
    await expect(await opened).toHaveURL(address);
  }
});

test("the search finds what the page has", async ({ page }) => {
  await start(page);
  for (const [text, id] of [
    ["检查更新", "about-version"],
    ["预览版", "settings.about.channel"],
    ["导出", "settings.about.backup"],
    ["开源许可", "settings.about.licenses"],
  ] as const) {
    await search(page).fill(text);
    await dialog(page).getByRole("option").filter({ hasText: "关于" }).first().click();
    const found = page.locator(`[id="${id}"]`);
    await expect(found).toHaveAttribute("data-found");
    await expect(found.locator(":focus")).toHaveCount(1);
  }
});

test.describe("the licences", () => {
  const list = (page: Page) => dialog(page).getByRole("grid", { name: "开源许可" });
  const row = (page: Page, at: number) => page.locator(`#license-${at}`);
  const view = (page: Page) =>
    page.locator("#settings-panel [data-scroll-area]").filter({ visible: true });
  const top = (page: Page) => view(page).evaluate((element) => element.scrollTop);
  const open = async (page: Page) => {
    await button(page, "开源许可").click();
    await expect(heading(page)).toHaveText("开源许可");
  };

  test("are a list of its own page", async ({ page }) => {
    await start(page);
    await open(page);
    await expect(button(page, "后退")).toBeFocused();
    await expect(row(page, 0)).toContainText("sample-library-001");
    await expect(row(page, 1)).toContainText("1.1.1");
    await expect(row(page, 1)).toContainText("MIT OR Apache-2.0");
    await expect(row(page, 4)).toContainText("按需下载");
    await expect(list(page).getByText("按需下载")).toHaveCount(1);
    await expect(list(page)).toHaveAttribute("aria-rowcount", "146");
    // Only what is seen, and a little around it.
    expect(await list(page).getByRole("row").count()).toBeLessThan(60);
    await page.keyboard.press("Alt+ArrowLeft");
    await expect(heading(page)).toHaveText("关于");
    await expect(button(page, "开源许可")).toBeFocused();
  });

  test("open their text in place, and nothing above moves", async ({ page }) => {
    await start(page);
    await open(page);
    const third = await row(page, 3).boundingBox();
    await row(page, 3).click();
    await expect(row(page, 3)).toHaveAttribute("aria-expanded", "true");
    await expect(list(page).getByText("8. This is sample text")).toBeVisible();
    expect(await row(page, 3).boundingBox()).toEqual(third);
    await expect(row(page, 4)).toHaveAttribute("aria-rowindex", "6");
    // Three licences, one after the other, are longer than the page.
    await row(page, 2).click();
    await expect(list(page).getByText("60. This is sample text")).toBeAttached();
    await expect(row(page, 3)).toHaveAttribute("aria-expanded", "true");
    await row(page, 2).click();
    await expect(list(page).getByText("60. This is sample text")).toHaveCount(0);
    // The rows below are back at once.
    await row(page, 3).click();
    await expect(row(page, 8)).toBeInViewport();
  });

  test("need only the keyboard", async ({ page }) => {
    await start(page);
    await open(page);
    await list(page).focus();
    for (const key of ["ArrowDown", "ArrowDown", "Enter"]) await page.keyboard.press(key);
    await expect(list(page)).toHaveAttribute("aria-activedescendant", "license-2");
    await expect(row(page, 2)).toHaveAttribute("aria-expanded", "true");
    // A long text is read page by page.
    await page.keyboard.press("PageDown");
    await expect.poll(() => top(page)).toBeGreaterThan(200);
    await page.keyboard.press("ArrowDown");
    await expect(row(page, 3)).toBeInViewport({ ratio: 1 });
    await page.keyboard.press("End");
    await expect(row(page, 145)).toBeInViewport({ ratio: 1 });
    await page.keyboard.press("ArrowRight");
    await expect(row(page, 145)).toHaveAttribute("aria-expanded", "true");
    await page.keyboard.press("ArrowLeft");
    await expect(row(page, 145)).toHaveAttribute("aria-expanded", "false");
    await page.keyboard.press("Home");
    await expect.poll(() => top(page)).toBe(0);
    // The row with the keyboard is never under the faded end.
    for (let i = 0; i < 2; i++) await page.keyboard.press("ArrowDown");
    await page.keyboard.press(" ");
    await expect(row(page, 2)).toHaveAttribute("aria-expanded", "false");
    for (let i = 0; i < 14; i++) await page.keyboard.press("ArrowDown");
    const room = await view(page).evaluate((element) => {
      const at = document.querySelector("#license-16")?.getBoundingClientRect();
      return element.getBoundingClientRect().bottom - (at?.bottom ?? Number.NaN);
    });
    expect(room).toBeGreaterThanOrEqual(56);
  });

  test("can be read again after a failure", async ({ page }) => {
    await start(page, "licenses-fail");
    await open(page);
    await expect(dialog(page).getByRole("alert")).toContainText("无法读取开源许可");
    await picture(page, "settings-licenses-failed");
    await button(page, "重试").press("Enter");
    await expect(row(page, 0)).toBeVisible();
    await expect(list(page)).toBeFocused();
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
      await start(page, "", query);
      await dialog(page)
        .getByRole("button", { name: /^(开源许可|Open source licenses)$/ })
        .click();
      await row(page, 1).click();
      await expect(row(page, 1)).toHaveAttribute("aria-expanded", "true");
      await picture(page, `settings-licenses-${id}`);
    });
  }
});

test("the button goes below the text in a narrow window", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 720 });
  await start(page);
  await expect(dialog(page)).toHaveCSS("transform", "none");
  const name = await card(page).getByRole("paragraph").first().boundingBox();
  const status = await card(page).getByRole("paragraph").last().boundingBox();
  const check = await button(page, "检查更新").boundingBox();
  expect(check?.x).toBe(name?.x);
  expect((check?.y ?? 0) - (status?.y ?? 0) - (status?.height ?? 0)).toBe(12);
});

/** A host in which only the start of the interface works. */
const bareHost = () => {
  const target = new EventTarget();
  const info = {
    version: "1.0.0",
    locale: "zh-CN",
    theme: "light",
    accessibility: { reduceMotion: false, highContrast: false },
  };
  const answers: Record<string, unknown> = {
    "app.getInfo": info,
    "app.windowAction": {},
    "settings.get": { values: {} },
    "app.updateStatus": { state: "idle" },
    "shell.setClipboardText": {},
  };
  const webview = Object.assign(target, {
    releaseBuffer: () => undefined,
    postMessage: ({ id, method }: { id: number; method: string }) => {
      const result = answers[method];
      const error = { code: method === "app.checkForUpdate" ? "unavailable" : "unknownCommand" };
      const data = result ? { id, result } : { id, error };
      queueMicrotask(() => target.dispatchEvent(new MessageEvent("message", { data })));
    },
  });
  Object.assign(window, { chrome: { webview } });
};

test.describe("in a host that cannot do all of it yet", () => {
  test.beforeEach(({ page }) => page.addInitScript(bareHost));

  test("says so, and offers nothing that would do harm", async ({ page }) => {
    const errors: Error[] = [];
    page.on("pageerror", (error) => errors.push(error));
    await start(page);
    await expect(card(page)).toContainText("版本 1.0.0（64 位）");
    await button(page, "检查更新").click();
    await expect(card(page)).toContainText("该功能当前不可用。");
    await expect(button(page, "检查更新")).toHaveAttribute("aria-disabled", "true");
    // An old file could bring back what AI was allowed to read, until the host leaves that out.
    await expect(button(page, "导入…")).toHaveCount(0);
    await button(page, "导出…").click();
    await expect(dialog(page).getByRole("alert").first()).toBeVisible();
    await button(page, "帮助文档").click();
    const notice = dialog(page).getByRole("alert").filter({ hasText: "无法打开浏览器" });
    await notice.getByRole("button", { name: "复制链接" }).click();
    await expect(said(page)).toContainText("链接已复制");
    expect(errors).toEqual([]);
  });

  test("reads the licences from beside the page", async ({ page }) => {
    const items = [{ name: "one", version: "1.0", license: "MIT", text: [0] }];
    await page.route("**/licenses.json", (route) =>
      route.fulfill({ json: { texts: ["The text of it"], items } }),
    );
    await start(page);
    await button(page, "开源许可").click();
    await page.locator("#license-0").click();
    await expect(dialog(page).getByText("The text of it")).toBeVisible();
  });
});
