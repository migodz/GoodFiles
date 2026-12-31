import { expect, type Page, test } from "@playwright/test";

/** Opens the page about MCP. `state` is one of those in features/mcp/mock.ts. */
async function start(page: Page, state = "connected", query: Record<string, string> = {}) {
  const all = {
    page: "folder",
    path: "D:\\工作",
    now: "2026-12-30T11:00",
    settings: "settings.mcp",
    state: `mcp-${state}`,
    ...query,
  };
  await page.goto(`/?${new URLSearchParams(all)}`);
  await expect(dialog(page).getByRole("tab", { selected: true })).toBeFocused();
  await expect(enable(page)).toBeVisible();
}
const dialog = (page: Page) => page.getByRole("dialog", { name: /^(设置|Settings)$/ });
const enable = (page: Page) => dialog(page).getByRole("switch", { name: "启用 MCP 服务" });
const access = (page: Page, app: string) =>
  dialog(page).getByRole("combobox", { name: app, exact: true });
const more = (page: Page) => dialog(page).getByRole("button", { name: "更多操作" });
const option = (page: Page, name: string) => page.getByRole("option", { name });
const copy = (page: Page) => dialog(page).getByRole("button", { name: "复制", exact: true });
/** The dialog for the folders of an application. */
const folders = (page: Page) => page.getByRole("dialog", { name: "可访问的文件夹" });
const rows = (page: Page) => folders(page).locator("[data-folder]");
const paths = (page: Page) =>
  rows(page).evaluateAll((all) => all.map((row) => (row as HTMLElement).dataset.folder));
const save = (page: Page) => folders(page).getByRole("button", { name: "保存" });
/** Adds a folder, which the window of Windows would return. */
async function pick(page: Page, path: string) {
  await page.evaluate((picked) => sessionStorage.setItem("picked", picked), path);
  await folders(page).getByRole("button", { name: "添加文件夹" }).click();
}
const tooltip = (page: Page) => page.locator("[popover][aria-hidden='true']");
const notices = (page: Page) => dialog(page).getByRole("log");

test.use({ locale: "zh-CN", colorScheme: "light" });

test("the command is copied as it is shown", async ({ page }) => {
  await start(page);
  await expect(copy(page)).toHaveAccessibleDescription("goodfiles mcp --stdio");
  await copy(page).click();
  await expect(notices(page)).toContainText("命令已复制");
  expect(await page.evaluate(() => sessionStorage.getItem("copied"))).toBe("goodfiles mcp --stdio");
});

test("an application gets another permission, and keeps it", async ({ page }) => {
  await start(page);
  const desk = access(page, "Claude Desktop");
  await expect(desk).toHaveText("读取与整理");
  await expect(desk).toHaveAccessibleDescription("5 分钟前使用，可访问 D:\\工作");
  await desk.focus();
  await page.keyboard.press("Enter");
  await option(page, "停用").click();
  await expect(desk).toHaveText("停用");
  await expect(desk).toBeFocused();
  await dialog(page).getByRole("tab", { name: "隐私与权限" }).click();
  await expect(page.locator("#privacy-status")).toContainText("1 个应用");
  await dialog(page).getByRole("tab", { name: "MCP 服务" }).click();
  await expect(desk).toHaveText("停用");
});

test("a permission that is refused returns, and a notice says so", async ({ page }) => {
  await start(page, "refuses");
  const editor = access(page, "Visual Studio Code");
  await editor.click();
  await option(page, "停用").click();
  await expect(dialog(page).getByRole("alert")).toContainText("设置未能保存");
  await expect(editor).toHaveText("只读");
});

test("an application leaves after a question, and the keyboard goes on", async ({ page }) => {
  await start(page);
  const asking = page.getByRole("dialog", { name: "断开与“Claude Desktop”的连接？" });
  const leave = async () => {
    await page.keyboard.press("Enter");
    await expect(page.getByRole("menuitem")).toHaveText(["更改可访问的文件夹…", "断开连接"]);
    await page.getByRole("menuitem", { name: "断开连接" }).click();
  };
  await more(page).first().focus();
  await leave();
  await asking.getByRole("button", { name: "取消" }).click();
  await expect(access(page, "Claude Desktop")).toBeVisible();
  await expect(more(page).first()).toBeFocused();
  await leave();
  await asking.getByRole("button", { name: "断开连接" }).click();
  await expect(notices(page)).toContainText("“Claude Desktop”已断开连接");
  await expect(access(page, "Claude Desktop")).toHaveCount(0);
  await expect(more(page)).toHaveCount(1);
  await expect(more(page)).toBeFocused();
  await leave();
  await page
    .getByRole("dialog", { name: "断开与“Visual Studio Code”的连接？" })
    .getByRole("button", { name: "断开连接" })
    .click();
  const empty = dialog(page).getByText("尚无已连接的应用。");
  await expect(empty).toBeVisible();
  await expect(empty).toBeFocused();
});

test("an application without a folder is allowed something only with one", async ({ page }) => {
  await start(page, "many");
  const app = access(
    page,
    "Catalogue and Correspondence Assistant for Small Publishing Houses and Studios",
  );
  await expect(app).toHaveAccessibleDescription("没有可访问的文件夹");
  await app.click();
  await option(page, "只读").click();
  await expect(save(page)).toBeDisabled();
  await expect(save(page)).toHaveAccessibleDescription("至少选择一个文件夹。");
  await page.keyboard.press("Escape");
  await expect(folders(page)).toHaveCount(0);
  await expect(app).toHaveText("停用");
  await expect(app).toBeFocused();

  await app.click();
  await option(page, "只读").click();
  await pick(page, "D:\\图片");
  await save(page).click();
  await expect(app).toHaveText("只读");
  await expect(app).toHaveAccessibleDescription(/可访问 D:\\图片$/);
  await expect(app).toBeFocused();
});

test("the folders of an application change together, with a press on the button", async ({
  page,
}) => {
  await start(page);
  await more(page).first().click();
  await page.getByRole("menuitem", { name: "更改可访问的文件夹…" }).click();
  await expect.poll(() => paths(page)).toEqual(["D:\\工作"]);
  await expect(save(page)).toBeFocused();
  await pick(page, "D:\\下载");
  await expect(rows(page)).toHaveCount(2);
  await pick(page, "D:\\图片");
  await expect.poll(() => paths(page)).toEqual(["D:\\工作", "D:\\下载", "D:\\图片"]);
  // One inside another is there already.
  await pick(page, "D:\\工作\\网站");
  await expect(rows(page)).toHaveCount(3);
  await expect(rows(page).first().getByRole("button", { name: "移除" })).toBeFocused();
  // The keyboard goes on with the next one.
  await page.keyboard.press("Enter");
  await expect.poll(() => paths(page)).toEqual(["D:\\下载", "D:\\图片"]);
  await expect(rows(page).first().getByRole("button", { name: "移除" })).toBeFocused();
  await expect(access(page, "Claude Desktop")).toHaveAccessibleDescription(/可访问 D:\\工作$/);
  await save(page).click();
  await expect(access(page, "Claude Desktop")).toHaveAccessibleDescription(/可访问 2 个文件夹/);
  await expect(more(page).first()).toBeFocused();
});

test("a folder that is excluded from the search is not added", async ({ page }) => {
  await start(page);
  await more(page).first().click();
  await page.getByRole("menuitem", { name: "更改可访问的文件夹…" }).click();
  await pick(page, "D:\\财务\\2026");
  await expect(folders(page).getByRole("alert")).toHaveText("此文件夹已被排除，其他应用不能访问。");
  await expect(rows(page)).toHaveCount(1);
  await pick(page, "D:\\下载");
  await expect(folders(page).getByRole("alert")).toHaveCount(0);
  await expect(rows(page)).toHaveCount(2);
});

test("many folders scroll, and the buttons stay in view", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 480 });
  await start(page);
  await more(page).first().click();
  await page.getByRole("menuitem", { name: "更改可访问的文件夹…" }).click();
  for (const name of ["下载", "图片", "音乐", "视频", "展览"]) {
    await pick(page, `D:\\${name}`);
    await expect.poll(async () => (await paths(page)).at(-1)).toBe(`D:\\${name}`);
  }
  await expect(rows(page).last()).toBeInViewport({ ratio: 1 });
  await expect(rows(page).first()).not.toBeInViewport();
  await expect(save(page)).toBeInViewport({ ratio: 1 });
});

test("applications with the same name differ by their program", async ({ page }) => {
  await start(page, "many");
  const status = (id: string) => dialog(page).locator(`[id="mcp.app.${id}.status"]`).locator("..");
  /** Again when the page had to scroll, because that takes the tooltip away. */
  const says = (id: string, text: string) =>
    expect(async () => {
      await page.mouse.move(0, 0);
      await status(id).hover();
      await expect(tooltip(page)).toHaveText(text, { timeout: 1000 });
    }).toPass();
  await says("editor", "C:\\Program Files\\Microsoft VS Code\\Code.exe");
  await expect(access(page, "Visual Studio Code").first()).toHaveAccessibleDescription(
    /Microsoft VS Code\\Code\.exe$/,
  );
  // All folders of one that has several.
  await says("desk", "D:\\工作\nD:\\下载\n\\\\nas\\studio");
});

test("a server that did not start can be started again", async ({ page }) => {
  await start(page, "failed");
  const problem = dialog(page).getByText("MCP 服务未能启动。请重试，或查看详细信息。");
  await expect(problem).toBeVisible();
  await dialog(page).getByRole("button", { name: "重试" }).click();
  await expect(problem).toBeHidden();
  await expect(dialog(page).getByText("允许支持 MCP 的应用搜索和整理本机文件。")).toBeVisible();
});

test("while it is off, applications can only be disconnected", async ({ page }) => {
  await start(page, "off");
  await expect(copy(page)).toBeDisabled();
  await copy(page).focus();
  await expect(copy(page)).toHaveAccessibleDescription("需要先启用 MCP 服务。");
  await expect(access(page, "Claude Desktop")).toBeDisabled();
  await expect(more(page).first()).toBeEnabled();
  await enable(page).click();
  await expect(copy(page)).toBeEnabled();
  await expect(access(page, "Claude Desktop")).toBeEnabled();
});

test("what cannot be read can be asked for again", async ({ page }) => {
  await start(page, "unavailable");
  await expect(copy(page)).toBeDisabled();
  await expect(dialog(page).getByRole("heading", { name: "已连接的应用" })).toHaveCount(0);
  await expect(dialog(page).getByRole("button", { name: "重试" })).toBeVisible();
});

test("every part can be found, and each result leads to it", async ({ page }) => {
  await start(page);
  for (const [query, id] of [
    ["启用 MCP 服务", "mcp.enable"],
    ["连接命令", "mcp.sectionCommand"],
    ["已连接的应用", "settings.mcp.apps"],
    ["批量重命名", "mcp.sectionTools"],
  ] as const) {
    await dialog(page).getByRole("combobox", { name: "搜索设置" }).fill(query);
    await page.getByRole("option").filter({ hasText: "MCP 服务" }).first().click();
    await expect(page.locator(`[id="${id}"]`), query).toHaveAttribute("data-found", "");
  }
});
