import type { McpDecision } from "@goodfiles/contracts";
import { expect, type Page, test } from "@playwright/test";

/**
 * Opens a folder with requests that wait. `state` is one of those in features/mcp/mock-requests.ts,
 * several with `+` between them, and `-open` at the end for the dialog of the first one.
 */
async function start(page: Page, state = "", query: Record<string, string> = {}) {
  const all = { page: "folder", path: "D:\\下载", state: `mcp-request-${state}`, ...query };
  await page.goto(`/?${new URLSearchParams(all)}`);
  await expect(page.locator("[role='row'][id]").first()).toBeVisible();
  if (state.endsWith("-open")) await expect(dialog(page)).toBeVisible();
}
/** What an application or the host does, see features/mcp/mock-requests.ts. */
const host = (page: Page, detail: Record<string, unknown>) =>
  page.evaluate((what) => {
    dispatchEvent(new CustomEvent("sample-request", { detail: what }));
  }, detail);
const failsWith = (page: Page, code: string) =>
  page.evaluate((error) => sessionStorage.setItem("answer-fails", error), code);
const answered = (page: Page): Promise<McpDecision | null> =>
  page.evaluate(() => JSON.parse(sessionStorage.getItem("answered") ?? "null"));

const dialog = (page: Page) => page.getByRole("dialog", { name: /请求(连接|移动|重命名|新建)/ });
const settings = (page: Page) => page.getByRole("dialog", { name: "设置" });
const notices = (page: Page) => page.getByRole("log");
const view = (page: Page) => notices(page).getByRole("button", { name: "查看" });
const button = (page: Page, name: string | RegExp) =>
  dialog(page).getByRole("button", { name, exact: true });
const box = (page: Page, name: string) => dialog(page).getByRole("checkbox", { name, exact: true });
const allow = (page: Page) => button(page, /^允许/);
/** Adds a folder, which the window of Windows would return. */
async function pick(page: Page, path: string) {
  await page.evaluate((picked) => sessionStorage.setItem("picked", picked), path);
  await button(page, "添加文件夹").click();
}
const folders = (page: Page) =>
  dialog(page)
    .locator("[data-folder]")
    .evaluateAll((all) => all.map((row) => (row as HTMLElement).dataset.folder));

test.use({ locale: "zh-CN", colorScheme: "light" });

test("a request is offered, and neither opens nor takes the keyboard", async ({ page }) => {
  await start(page);
  await page.getByRole("row", { name: "归档" }).click();
  const before = await page.evaluateHandle(() => document.activeElement);
  await host(page, { asks: "move" });
  await expect(notices(page)).toContainText("“Claude Desktop”请求移动 5 个项目");
  await expect(dialog(page)).toHaveCount(0);
  expect(await before.evaluate((element) => element === document.activeElement)).toBe(true);
  await view(page).click();
  await expect(dialog(page)).toBeVisible();
  await expect(box(page, "印刷资料")).toBeFocused();
  await expect(notices(page)).toBeEmpty();
});

test("requests come one at a time, and one that is put off comes last", async ({ page }) => {
  await start(page, "move+rename+connect");
  await expect(view(page)).toHaveCount(1);
  await expect(notices(page)).toContainText("请求移动 5 个项目");
  await view(page).click();
  // A press beside the dialog is not an answer, and does not close it.
  await page.mouse.click(5, 300);
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  expect(await answered(page)).toBeNull();
  await expect(view(page)).toHaveCount(1);
  await expect(notices(page)).toContainText("“Visual Studio Code”请求重命名 6 个项目");
  await view(page).click();
  await button(page, "拒绝").click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await answered(page)).toEqual({ kind: "decline" });
  await expect(notices(page)).toContainText("请求连接");
  await view(page).click();
  await button(page, "拒绝").click();
  await expect(notices(page)).toContainText("请求移动 5 个项目");
});

test("a request cannot be lost with the keyboard", async ({ page }) => {
  await start(page, "move");
  await view(page).focus();
  await page.keyboard.press("Escape");
  await expect(view(page)).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(view(page)).toBeVisible();
  // The notice that had the keyboard is another one now.
  await expect(page.locator("[data-area='page'] [data-page-focus]")).toBeFocused();
});

test("what was chosen is still there after the dialog was closed", async ({ page }) => {
  await start(page, "move-open");
  await box(page, "字体授权书.pdf").click();
  await expect(allow(page)).toHaveText("允许 4 项更改");
  await page.keyboard.press("Escape");
  await view(page).click();
  await expect(box(page, "字体授权书.pdf")).not.toBeChecked();
  await expect(allow(page)).toHaveText("允许 4 项更改");
});

test("other dialogs come first, except for the settings", async ({ page }) => {
  await start(page, "", { state: "mcp-connected", settings: "settings.mcp" });
  await expect(settings(page)).toBeVisible();
  await settings(page).getByRole("button", { name: "更多操作" }).first().click();
  await page.getByRole("menuitem", { name: "断开连接" }).click();
  const question = page.getByRole("dialog", { name: /^断开与/ });
  await expect(question).toBeVisible();
  await host(page, { asks: "move" });
  await host(page, { asks: "rename" });
  // Asked for in a notification of Windows, it waits as well.
  await host(page, { opens: "rename" });
  await expect(notices(page)).toBeEmpty();
  await expect(dialog(page)).toHaveCount(0);
  await question.getByRole("button", { name: "取消" }).click();
  await expect(dialog(page)).toHaveAccessibleName("“Visual Studio Code”请求重命名 6 个项目");
  await expect(settings(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(settings(page)).toBeVisible();
  await expect(settings(page).getByRole("button", { name: "更多操作" }).first()).toBeFocused();
  await expect(settings(page).getByRole("log")).toContainText("请求移动 5 个项目");
  await view(page).click();
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  // The notice is gone, and the keyboard goes on in the settings.
  await expect(settings(page).getByRole("tab", { name: "MCP 服务" })).toBeFocused();
});

test("an answer in another window ends the request without a word", async ({ page }) => {
  await start(page, "move+rename-open");
  await host(page, { ends: "move", reason: "answered" });
  await expect(dialog(page)).toHaveCount(0);
  await expect(notices(page)).toHaveText(/请求重命名 6 个项目/);
  await host(page, { ends: "rename", reason: "expired" });
  // It was not open, so there is nothing to explain.
  await expect(notices(page)).toBeEmpty();
});

for (const [reason, text] of [
  ["expired", "请求已超时，未执行任何更改。"],
  ["withdrawn", "来自“Claude Desktop”的请求已取消。"],
] as const) {
  test(`a request that is ${reason} takes its dialog away and says why`, async ({ page }) => {
    await start(page, "move-open");
    await host(page, { ends: "move", reason });
    await expect(dialog(page)).toHaveCount(0);
    await expect(notices(page)).toHaveText(text);
  });
}

for (const [code, text] of [
  ["changed", "部分项目已移动、删除或重命名，请求已取消，未执行任何更改。"],
  ["notFound", "请求已答复或已失效"],
] as const) {
  test(`an answer that is too late (${code}) says so once`, async ({ page }) => {
    await start(page, "move-open");
    await failsWith(page, code);
    await allow(page).click();
    await expect(dialog(page)).toHaveCount(0);
    await expect(notices(page)).toHaveText(text);
    expect(await answered(page)).toBeNull();
  });
}

test("after another error the dialog stays, and the answer can be given again", async ({
  page,
}) => {
  await start(page, "move-open");
  await box(page, "SourceHanSerif.zip").click();
  await failsWith(page, "internal");
  await allow(page).click();
  await expect(page.getByRole("alert")).toBeVisible();
  await expect(box(page, "SourceHanSerif.zip")).not.toBeChecked();
  await expect(allow(page)).toBeEnabled();
  await allow(page).click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await answered(page)).toMatchObject({ kind: "apply" });
});

test("a request that is over cannot be opened from Windows", async ({ page }) => {
  await start(page);
  await host(page, { opens: "gone" });
  await expect(notices(page)).toHaveText("请求已答复或已失效");
  await expect(dialog(page)).toHaveCount(0);
});

test("an application is connected with the folders and the permission of the user", async ({
  page,
}) => {
  await start(page, "connect-open");
  await expect(dialog(page)).toHaveAccessibleDescription(
    "选择该应用可以访问的文件夹和权限。 C:\\Program Files\\Claude\\Claude.exe",
  );
  await expect(dialog(page).getByRole("radio", { name: "只读" })).toBeFocused();
  await expect(allow(page)).toBeDisabled();
  await expect(allow(page)).toHaveAccessibleDescription("至少选择一个文件夹。");
  await pick(page, "D:\\财务\\2026");
  await expect(dialog(page).getByRole("alert")).toHaveText("此文件夹已被排除，其他应用不能访问。");
  await expect(allow(page)).toBeDisabled();
  await pick(page, "D:\\工作");
  await expect.poll(() => folders(page)).toEqual(["D:\\工作"]);
  await expect(dialog(page).getByRole("alert")).toHaveCount(0);
  await pick(page, "D:\\下载");
  await expect.poll(() => folders(page)).toEqual(["D:\\工作", "D:\\下载"]);
  await dialog(page).getByRole("button", { name: "移除" }).first().click();
  await expect.poll(() => folders(page)).toEqual(["D:\\下载"]);
  await dialog(page).getByRole("radio", { name: "读取与整理" }).click();
  await expect(dialog(page)).toContainText("每次更改均需确认。");
  await allow(page).click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await answered(page)).toEqual({
    kind: "connect",
    access: "readAndOrganise",
    folders: ["D:\\下载"],
  });
});

test("Enter allows nothing, unless the button has the keyboard", async ({ page }) => {
  await start(page, "connect-open");
  await pick(page, "D:\\工作");
  await expect(allow(page)).toBeEnabled();
  await dialog(page).getByRole("radio", { name: "只读" }).focus();
  await page.keyboard.press("Enter");
  await page.waitForTimeout(100);
  await expect(dialog(page)).toBeVisible();
  expect(await answered(page)).toBeNull();
  await host(page, { asks: "move" });
  await button(page, "拒绝").click();
  await view(page).click();
  await expect(box(page, "印刷资料")).toBeFocused();
  await page.evaluate(() => sessionStorage.removeItem("answered"));
  await page.keyboard.press("Enter");
  await page.waitForTimeout(100);
  await expect(dialog(page)).toBeVisible();
  expect(await answered(page)).toBeNull();
  await allow(page).focus();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  expect(await answered(page)).toEqual({ kind: "apply", changes: [1, 2, 3, 4, 5, 6] });
});

test("only what has a tick is allowed, with the folders that it needs", async ({ page }) => {
  await start(page, "move-open");
  await expect(allow(page)).toHaveText("允许 5 项更改");
  const group = box(page, "印刷资料");
  await box(page, "SourceHanSerif.zip").click();
  await expect(group).toBeChecked({ indeterminate: true });
  await expect(allow(page)).toHaveText("允许 4 项更改");
  // A press on a row is one on its box.
  await dialog(page).locator("bdi", { hasText: "印厂色彩规范 2026" }).click();
  await expect(box(page, "印厂色彩规范 2026.pdf")).not.toBeChecked();
  await group.click();
  await expect(group).toBeChecked();
  await expect(allow(page)).toHaveText("允许 5 项更改");
  await group.click();
  await expect(group).not.toBeChecked();
  await expect(box(page, "画册样张_扫描件.pdf")).not.toBeChecked();
  await expect(allow(page)).toHaveText("允许 2 项更改");
  await box(page, "合同与报价").click();
  await expect(allow(page)).toHaveText("允许 0 项更改");
  await expect(allow(page)).toBeDisabled();
  await box(page, "纸张报价单.xlsx").click();
  await allow(page).click();
  await expect(dialog(page)).toHaveCount(0);
  // Without the new folder, which nothing goes to any more.
  expect(await answered(page)).toEqual({ kind: "apply", changes: [6] });
});

test("a change that cannot be made says why, and never gets a tick", async ({ page }) => {
  await start(page, "problems-open");
  const one = box(page, "字体授权书.pdf");
  await expect(one).toBeDisabled();
  await expect(one).not.toBeChecked();
  await expect(one).toHaveAccessibleDescription(
    "D:\\下载\\字体授权书.pdf 文件正在被其他应用使用。请关闭该应用后重试。",
  );
  await dialog(page).locator("bdi", { hasText: "字体授权书" }).click();
  await expect(one).not.toBeChecked();
  await expect(box(page, "印厂色彩规范 2026.pdf")).toBeDisabled();
  await allow(page).click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await answered(page)).toEqual({ kind: "apply", changes: [2] });
});

test("the list is one stop for the Tab key, and the arrows go through it", async ({ page }) => {
  await start(page, "move");
  await view(page).focus();
  await page.keyboard.press("Enter");
  const tooltip = page.locator("[popover][aria-hidden='true']");
  await expect(box(page, "印刷资料")).toBeFocused();
  await expect(tooltip).not.toBeVisible();
  await page.keyboard.press("ArrowDown");
  await expect(box(page, "印厂色彩规范 2026.pdf")).toBeFocused();
  await expect(tooltip).toHaveText("D:\\下载\\印厂色彩规范 2026.pdf");
  await page.keyboard.press("Space");
  await expect(box(page, "印厂色彩规范 2026.pdf")).not.toBeChecked();
  await page.keyboard.press("End");
  await expect(box(page, "纸张报价单.xlsx")).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(button(page, "拒绝")).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(allow(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(box(page, "纸张报价单.xlsx")).toBeFocused();
  await page.keyboard.press("Home");
  await expect(box(page, "印刷资料")).toBeFocused();
});

test("the time that is left counts down, and is not read out", async ({ page }) => {
  await page.clock.install();
  await start(page);
  await host(page, { asks: "move", forMs: 150_000 });
  await view(page).click();
  const left = dialog(page).getByText(/后自动拒绝$/);
  await expect(left).toHaveText("3 分钟后自动拒绝");
  await page.clock.runFor(31_000);
  await expect(left).toHaveText("2 分钟后自动拒绝");
  await page.clock.runFor(61_000);
  await expect(left).toHaveText("60 秒后自动拒绝");
  await page.clock.runFor(10_000);
  await expect(left).toHaveText("50 秒后自动拒绝");
  await expect(dialog(page).locator("[aria-live]", { has: left })).toHaveCount(0);
});

test("everything can be reached in the smallest window, and names do not hide the request", async ({
  page,
}) => {
  await page.setViewportSize({ width: 720, height: 480 });
  await start(page, "long-open");
  const title = dialog(page).getByRole("heading");
  await expect(title).toHaveAccessibleName(/请求移动 2 个项目$/);
  // One line, once the dialog has grown to its size.
  await expect.poll(async () => (await title.boundingBox())?.height).toBe(28);
  await expect(title.getByText("请求移动 2 个项目")).toBeInViewport({ ratio: 1 });
  await expect(dialog(page)).toHaveAccessibleDescription(/\\bin\\Claude\\Claude\.exe$/);

  await start(page, "many-open");
  await expect(allow(page)).toBeInViewport({ ratio: 1 });
  await expect(dialog(page).getByRole("heading")).toBeInViewport({ ratio: 1 });
  await expect(dialog(page).getByRole("checkbox")).toHaveCount(500);
  await page.keyboard.press("End");
  await expect(dialog(page).getByRole("checkbox").last()).toBeFocused();
  await expect(dialog(page).getByText("2026-10-18_湖湾_500").last()).toBeInViewport({ ratio: 1 });
  await expect(dialog(page).getByRole("heading")).toBeInViewport({ ratio: 1 });
});

test("the program behind a request is always named", async ({ page }) => {
  await start(page, "unknown-open");
  await expect(dialog(page)).toContainText("无法确定发出请求的程序");
  await expect(dialog(page)).toHaveAccessibleDescription(/无法确定发出请求的程序$/);
  await start(page, "stranger-open");
  const program = dialog(page).getByText(/^C:\\…\\.*\\Claude\.exe$/);
  await program.hover();
  await expect(page.locator("[popover][aria-hidden='true']")).toHaveText(
    "C:\\Users\\Public\\Documents\\Catalogue and Correspondence Assistant\\Versions\\2026.12.4\\resources\\app\\bin\\Claude\\Claude.exe",
  );
});
