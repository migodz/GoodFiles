import { expect, type Page, test } from "@playwright/test";

/** Opens the page about AI. `state` is one of those in features/ai/mock.ts. */
async function start(page: Page, state = "ready", query: Record<string, string> = {}) {
  const all = {
    page: "folder",
    path: "D:\\工作",
    now: "2026-12-30T11:00",
    settings: "settings.ai",
    state: `ai-${state}`,
    ...query,
  };
  await page.goto(`/?${new URLSearchParams(all)}`);
  await expect(dialog(page).getByRole("tab", { selected: true })).toBeFocused();
  await expect(models(page)).toBeVisible();
}
const dialog = (page: Page) => page.getByRole("dialog", { name: /^(设置|Settings)$/ });
const models = (page: Page) => dialog(page).getByRole("radiogroup", { name: "模型" });
const model = (page: Page, name: "本地模型" | "云端模型") =>
  models(page).getByRole("radio", { name });
const action = (page: Page, name: string) =>
  models(page).getByRole("button", { name, exact: true });
const allowed = (page: Page, setting: string, value: string) =>
  page.locator(`[id="ai.${setting}"]`).getByRole("radio", { name: value, exact: true });
const notices = (page: Page) => dialog(page).getByRole("log");
const stored = (page: Page) =>
  page.evaluate(() => JSON.parse(sessionStorage.getItem("settings") ?? "{}"));

test.use({ locale: "zh-CN", colorScheme: "light" });

test("the keyboard reaches everything, and the models are one stop", async ({ page }) => {
  await start(page, "allowed");
  await dialog(page).getByRole("switch", { name: "启用 AI 功能" }).focus();
  await page.keyboard.press("Tab");
  await expect(model(page, "本地模型")).toBeFocused();
  await expect(model(page, "本地模型")).toHaveAccessibleDescription(
    "在本机处理，无需联网，文件内容不会离开此设备。 已安装，占用 4.2 GB",
  );
  await page.keyboard.press("Tab");
  await expect(action(page, "删除模型")).toBeFocused();
  await expect(action(page, "删除模型")).toHaveAccessibleDescription("本地模型");
  await page.keyboard.press("Tab");
  await expect(action(page, "配置…")).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(allowed(page, "readNames", "允许")).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("ArrowRight");
  await expect(model(page, "云端模型")).toBeFocused();
  await expect(model(page, "云端模型")).toBeChecked();
  await page.keyboard.press("ArrowLeft");
  await expect(model(page, "本地模型")).toBeChecked();
});

test("what may be read is asked again before anything leaves the device", async ({ page }) => {
  await start(page, "allowed");
  await expect(allowed(page, "readContents", "允许")).toBeChecked();
  await model(page, "云端模型").click();
  await expect(model(page, "云端模型")).toBeChecked();
  await expect(allowed(page, "readContents", "每次询问")).toBeChecked();
  await expect(allowed(page, "readImages", "每次询问")).toBeChecked();
  await expect(allowed(page, "readNames", "允许")).toBeChecked();
  await expect(notices(page)).toContainText("部分 AI 读取权限已恢复为“每次询问”");
  expect(await stored(page)).toEqual({
    "ai.model": "cloud",
    "ai.readContents": "ask",
    "ai.readImages": "ask",
  });
});

test("a cloud model that is not set up stays unchosen without a setup", async ({ page }) => {
  await start(page);
  const setup = page.getByRole("dialog", { name: "云端模型", exact: true });
  await expect(models(page).getByRole("button")).toHaveText(["删除模型", "配置…"]);
  await expect(action(page, "配置…")).toHaveAccessibleDescription("云端模型");
  await model(page, "云端模型").click();
  await setup.getByRole("button", { name: "取消" }).click();
  await expect(model(page, "本地模型")).toBeChecked();
  await expect(model(page, "云端模型")).not.toBeChecked();
  await model(page, "本地模型").focus();
  await page.keyboard.press("ArrowRight");
  await expect(setup).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(setup).toBeHidden();
  await expect(model(page, "本地模型")).toBeChecked();
  expect(await stored(page)).toEqual({});
});

test("a download can be paused, resumed and cancelled in one place", async ({ page }) => {
  await start(page, "missing");
  const spoken = dialog(page)
    .getByRole("status")
    .filter({ hasText: /下载|安装|校验/ });
  await expect(allowed(page, "readNames", "允许")).toBeDisabled();
  await action(page, "下载模型").focus();
  await page.keyboard.press("Enter");
  await expect(action(page, "暂停")).toBeFocused();
  await expect(models(page).getByRole("progressbar", { name: "本地模型" })).toBeVisible();
  await expect(allowed(page, "readNames", "允许")).toBeEnabled();
  await page.keyboard.press("Enter");
  await expect(action(page, "继续")).toBeFocused();
  await expect(models(page).getByRole("progressbar")).toHaveCount(0);
  await expect(spoken).toContainText("下载已暂停");
  await page.keyboard.press("Enter");
  await expect(action(page, "暂停")).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(action(page, "取消")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(action(page, "下载模型")).toBeFocused();
  // Without its actions the card itself has the keyboard, until they come back.
  await page.keyboard.press("Enter");
  await expect(models(page)).toContainText("正在校验下载的文件", { timeout: 15_000 });
  await expect(model(page, "本地模型")).toBeFocused();
  await expect(models(page)).toContainText("已安装，占用 4.2 GB");
  await expect(spoken).toHaveText("已安装，占用 4.2 GB");
});

test("while a download goes on, only its numbers are drawn again", async ({ page }) => {
  await start(page, "paused");
  await action(page, "继续").click();
  await expect(action(page, "暂停")).toBeVisible();
  const changed = await page.evaluate(async () => {
    const panel = document.querySelector("#settings-panel section")?.parentElement;
    if (!panel) throw new Error("There is no page");
    const places = new Set<string>();
    const observer = new MutationObserver((changes) => {
      for (const { target } of changes) {
        const element = target instanceof Element ? target : target.parentElement;
        places.add(
          element?.closest("[id$='.status'], [role='progressbar']")?.id ||
            element?.closest("[role='progressbar']")?.getAttribute("role") ||
            `${element?.tagName}`,
        );
      }
    });
    const all = { attributes: true, characterData: true, childList: true, subtree: true };
    observer.observe(panel, all);
    await new Promise((done) => setTimeout(done, 500));
    observer.disconnect();
    return [...places].sort();
  });
  expect(changed).toEqual(["ai.local.status", "progressbar"]);
});

for (const [state, line, reason] of [
  ["failed", "下载未完成，1.3 GB，共 4.2 GB", "模型下载未完成。请检查网络连接后重试。"],
  ["no-space", "下载未完成，1.3 GB，共 4.2 GB", "磁盘空间不足，模型下载未完成。请释放空间后重试。"],
  ["damaged", "下载未完成，0 B，共 4.2 GB", "下载的文件未通过校验，已删除。请重新下载。"],
] as const) {
  test(`a download that ended early says why: ${state}`, async ({ page }) => {
    await start(page, state);
    await expect(models(page)).toContainText(line);
    await expect(dialog(page).getByText(reason)).toBeVisible();
    await action(page, "重试").click();
    await expect(dialog(page).getByText(reason)).toBeHidden();
    await expect(action(page, "暂停")).toBeFocused();
  });
}

test("a model is only deleted after a question", async ({ page }) => {
  await start(page);
  const asking = page.getByRole("dialog", { name: "删除本地模型？" });
  await action(page, "删除模型").click();
  await expect(asking).toContainText("4.2 GB");
  // Enter does not delete.
  await page.keyboard.press("Enter");
  await expect(asking).toBeHidden();
  await expect(action(page, "删除模型")).toBeFocused();
  await expect(models(page)).toContainText("已安装");
  await page.keyboard.press("Enter");
  await asking.getByRole("button", { name: "删除模型" }).click();
  await expect(models(page)).toContainText("未安装，需下载 4.2 GB");
  await expect(action(page, "下载模型")).toBeFocused();
});

test("a model that is in use stays, and a notice says why", async ({ page }) => {
  await start(page, "refuses");
  await action(page, "删除模型").click();
  await page
    .getByRole("dialog", { name: "删除本地模型？" })
    .getByRole("button", { name: "删除模型" })
    .click();
  await expect(dialog(page).getByRole("alert")).toBeVisible();
  await expect(models(page)).toContainText("已安装");
});

test("without AI only the space can be freed", async ({ page }) => {
  await start(page, "off");
  const reason = "需要先启用 AI 功能。";
  await expect(model(page, "本地模型")).toBeDisabled();
  await model(page, "本地模型").focus();
  await expect(model(page, "本地模型")).toHaveAccessibleDescription(reason);
  await model(page, "云端模型").click({ force: true });
  await expect(model(page, "本地模型")).toBeChecked();
  await expect(allowed(page, "readContents", "不允许")).toBeDisabled();
  await expect(action(page, "删除模型")).toBeEnabled();
  await dialog(page).getByRole("switch", { name: "启用 AI 功能" }).click();
  await expect(model(page, "本地模型")).toBeEnabled();
  await expect(allowed(page, "readContents", "不允许")).toBeEnabled();
  expect(await stored(page)).toEqual({ "ai.enabled": true });
});

test("a download stops when AI is turned off", async ({ page }) => {
  await start(page, "downloading");
  await dialog(page).getByRole("switch", { name: "启用 AI 功能" }).click();
  await expect(models(page)).toContainText("下载已暂停");
  await expect(action(page, "继续")).toBeDisabled();
  await action(page, "继续").focus();
  await page.keyboard.press("Enter");
  await expect(models(page)).toContainText("下载已暂停");
});

test("the service that gets the data is named", async ({ page }) => {
  await start(page, "cloud");
  await expect(models(page)).toContainText("已配置，Anthropic");
  await expect(model(page, "云端模型")).toBeChecked();
  // It needs nothing on this device.
  await expect(allowed(page, "readNames", "不允许")).toBeEnabled();
});

test("every row can be found, and each result leads to its row", async ({ page }) => {
  await start(page);
  for (const [query, id] of [
    ["启用 AI 功能", "ai.enable"],
    ["本地模型", "ai.sectionModel"],
    ["云端模型", "ai.sectionModel"],
    ["文件名和属性", "ai.readNames"],
    ["文件内容", "ai.readContents"],
    ["图片画面", "ai.readImages"],
    ["重命名和移动文件", "ai.changeFiles"],
    ["删除文件", "ai.deleteFiles"],
  ] as const) {
    await dialog(page).getByRole("combobox", { name: "搜索设置" }).fill(query);
    // The page is named after a result, with its group.
    await page
      .getByRole("option")
      .filter({ hasText: /AI( · .*)?$/ })
      .first()
      .click();
    await expect(page.locator(`[id="${id}"]`), query).toHaveAttribute("data-found", "");
  }
});
