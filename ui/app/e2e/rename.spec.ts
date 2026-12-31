import { expect, type Page, test } from "@playwright/test";
import { allRead, sentTo, started } from "./host";

const open = async (page: Page, state = "rename", rows = 0) => {
  const query = new URLSearchParams({
    page: "folder",
    path: "D:\\工作\\秋季画册项目\\样片",
    state,
    lang: "zh-CN",
    theme: "light",
    ...(rows && { rows: String(rows) }),
  });
  await page.goto(`/?${query}`);
  await allRead(page);
  await expect(page.getByRole("listbox")).toBeVisible();
};
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const card = (page: Page, name: string) => page.getByRole("group", { name, exact: true });
const row = (page: Page, from: string) => page.getByRole("option", { name: from }).first();
const apply = (page: Page) => page.getByRole("button", { name: /^应用/ });

test("typing shows the new names at once", async ({ page }) => {
  await open(page, "renamenew");
  await expect(page.getByLabel("查找")).toBeFocused();
  await expect(apply(page)).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.type("img_");
  await page.keyboard.press("Tab");
  await page.keyboard.type("湖畔 ");
  await expect(row(page, "IMG_4021.jpg")).toContainText("湖畔 4021.jpg");
  await expect(row(page, "DSC00318.JPG")).toContainText("DSC00318.JPG");
  await expect(apply(page)).toHaveText(/应用 6 项更改/);
});

test("numbers count the chosen items only", async ({ page }) => {
  await open(page, "renameoptions");
  await expect(row(page, "IMG_4037.jpg")).toContainText("秋季_003_4037.jpg");
  await page.getByRole("listbox").focus();
  await page.keyboard.press("Space");
  await expect(row(page, "IMG_4021.jpg")).toHaveAttribute("aria-selected", "false");
  await expect(row(page, "IMG_4037.jpg")).toContainText("秋季_002_4037.jpg");
  await expect(apply(page)).toHaveText(/应用 9 项更改/);
  await button(page, "全选").click();
  await expect(apply(page)).toHaveText(/应用 10 项更改/);
  await button(page, "全选").click();
  await expect(apply(page)).toHaveText(/应用 0 项更改/);
});

test("a rule is added, moved and removed with the keyboard", async ({ page }) => {
  await open(page);
  await button(page, "添加规则").focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("文字", { exact: true })).toBeFocused();
  await page.keyboard.type("新");
  await expect(row(page, "IMG_4021.jpg")).toContainText("新20261018_样片_4021.jpg");
  await page.keyboard.press("Alt+Shift+ArrowUp");
  await page.keyboard.press("Alt+Shift+ArrowUp");
  await expect(row(page, "IMG_4021.jpg")).toContainText("20261018_新样片_4021.jpg");
  await expect(page.getByText("“添加文字”已移到第 2 位")).toBeAttached();
  await expect(page.getByLabel("文字", { exact: true })).toBeFocused();
  await card(page, "添加文字").getByRole("button", { name: "移除规则" }).click();
  await expect(card(page, "添加文字")).toHaveCount(0);
  await expect(card(page, "添加日期").getByRole("button").first()).toBeFocused();
});

test("dragging changes the order", async ({ page }) => {
  await open(page);
  const names = () =>
    page.getByRole("group").evaluateAll((all) => all.map((each) => each.ariaLabel));
  expect(await names()).toEqual(["替换文字", "添加日期", "更改大小写"]);
  const handle = card(page, "更改大小写").getByRole("button", { name: "拖动排序" });
  const from = await handle.boundingBox();
  const to = await card(page, "替换文字").boundingBox();
  if (!from || !to) throw new Error("Not visible");
  await page.mouse.move(from.x + 10, from.y + 10);
  await page.mouse.down();
  await page.mouse.move(from.x + 10, to.y + 10, { steps: 12 });
  await page.mouse.up();
  expect(await names()).toEqual(["更改大小写", "替换文字", "添加日期"]);
  await expect(card(page, "更改大小写")).toHaveCSS("transform", "none");
});

test("names that are invalid or taken keep the rules from being applied", async ({ page }) => {
  await open(page, "renameproblems");
  await expect(page.getByText("名称重复")).toHaveCount(2);
  await expect(page.getByText("名称无效")).toHaveCount(1);
  await expect(apply(page)).toHaveAttribute("aria-disabled", "true");
  await page.getByText("名称无效").hover();
  await expect(page.locator("[class*=tooltip]")).toContainText("名称不能包含下列字符");
  await page.keyboard.press("Control+Enter");
  await expect(page.getByRole("listbox")).toBeVisible();
});

test("a button leads to the names that cannot be used, one after the other", async ({ page }) => {
  await open(page, "renameproblems");
  const current = page.locator("[role='option'][data-current]");
  const next = page.getByRole("button", { name: "查看下一个问题（共 3 个）" });
  await next.click();
  const first = await current.getAttribute("id");
  await expect(current).toContainText(/名称(重复|无效)/);
  await next.click();
  await next.click();
  await expect(current).toContainText(/名称(重复|无效)/);
  await next.click();
  expect(await current.getAttribute("id")).toBe(first);
});

test("Ctrl Enter applies from a text field, and Enter alone does not", async ({ page }) => {
  await open(page);
  await expect(page.getByLabel("查找")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("listbox")).toBeVisible();
  await page.keyboard.press("Control+Enter");
  await expect(page.getByRole("heading", { name: "样片", exact: true })).toBeVisible();
  await expect(page.getByRole("listbox")).toHaveCount(0);
});

test("Esc closes a menu first, then the page", async ({ page }) => {
  await open(page);
  await button(page, "添加规则").click();
  await expect(page.getByRole("menu")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(page.getByRole("listbox")).toBeVisible();
  await page.getByLabel("查找").focus();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("listbox")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "样片", exact: true })).toBeVisible();
});

test("only one rule stays open when there is no room for more", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 640 });
  await open(page, "renameoptions");
  await card(page, "添加序号").getByRole("button").first().click();
  await expect(page.getByLabel("位数")).toBeVisible();
  await expect(page.getByLabel("字符数")).toHaveCount(0);
});

test("typing stays smooth with a hundred thousand names", async ({ page }) => {
  await open(page, "renamenew", 100_000);
  await page.getByLabel("查找").fill("IMG_");
  await page.getByLabel("替换为").focus();
  await page.evaluate(() => {
    const lasted: number[] = [];
    Object.assign(window, { lasted });
    new PerformanceObserver((list) => {
      for (const { duration } of list.getEntries()) lasted.push(duration);
    }).observe({ type: "longtask" });
  });
  await page.keyboard.type("sample_", { delay: 60 });
  await expect(row(page, "IMG_4021 0.jpg")).toContainText("sample_4021 0.jpg");
  const lasted = await page.evaluate(() => (window as unknown as { lasted: number[] }).lasted);
  // Generous, because the computers of the tests are slow. Nothing may depend on all names.
  expect(Math.max(0, ...lasted)).toBeLessThan(150);
});

test("the names that were shown are the ones that are applied", async ({ page }) => {
  await open(page);
  await page.getByRole("option").first().waitFor();
  await page.keyboard.press("Control+Enter");
  await expect(page.getByRole("listbox")).toHaveCount(0);
  const [operation] = await started(page);
  const folder = "D:\\工作\\秋季画册项目\\样片";
  expect(operation).toMatchObject({ kind: "rename" });
  expect((operation as { changes: unknown[] }).changes).toHaveLength(10);
  expect((operation as { changes: unknown[] }).changes[0]).toEqual({
    item: { kind: "path", path: `${folder}\\IMG_4021.jpg` },
    newName: "20261018_样片_4021.jpg",
  });
});

test("names are applied in the tab where they were made", async ({ page }) => {
  await open(page, "rename-slow");
  await page.keyboard.press("Control+Enter");
  await page.keyboard.press("Control+t");
  await page.waitForTimeout(1000);
  await page.keyboard.press("Control+Shift+Tab");
  await expect(page.getByRole("heading", { name: "样片", exact: true })).toBeVisible();
  await expect(page.getByRole("listbox")).toHaveCount(0);
});

for (const how of ["Escape", "取消"]) {
  test(`names that are being applied can be stopped: ${how}`, async ({ page }) => {
    await open(page, "rename-slow");
    await page.keyboard.press("Control+Enter");
    await expect.poll(() => started(page)).toHaveLength(1);
    if (how === "Escape") await page.keyboard.press("Escape");
    else await button(page, how).click();
    await expect(page.getByText("已停止。已重命名 3 个项目，其余项目未更改。")).toBeVisible();
    await expect(button(page, "撤销")).toBeVisible();
    await expect(page.getByRole("listbox")).toHaveCount(0);
    expect(await sentTo(page, "ops.cancel")).toHaveLength(1);
  });
}

test("names that could not be checked are checked again before they are applied", async ({
  page,
}) => {
  await open(page, "rename-unchecked");
  await expect(page.getByRole("alert")).toContainText("无法检查新名称");
  await page.keyboard.press("Control+Enter");
  await expect(apply(page)).toHaveText(/应用 10 项更改/);
  await expect(page.getByRole("alert")).toHaveCount(0);
  expect(await started(page)).toEqual([]);
  await apply(page).click();
  await expect.poll(() => started(page)).toHaveLength(1);
});

test("items of a library are renamed where they are", async ({ page }) => {
  await page.goto(`/?lang=zh-CN&page=folder&path=${encodeURIComponent("::{library}")}`);
  await allRead(page);
  await page.getByRole("row").filter({ hasText: "图片清单" }).click();
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("F2");
  await card(page, "替换文字").getByRole("textbox").first().fill(".");
  await card(page, "替换文字").getByRole("textbox").first().fill("单");
  await expect(apply(page)).toHaveText(/应用 1 项更改/);
  await page.keyboard.press("Control+Enter");
  await expect.poll(() => started(page)).toHaveLength(1);
  const [operation] = await started(page);
  expect(operation).toMatchObject({
    changes: [{ item: { kind: "path", path: "C:\\Users\\Public\\图片清单.json" } }],
  });
});

test("the narrowest window still tells which name becomes which", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 480 });
  await open(page, "renamenew");
  const [old, renamed] = [page.getByText("原名称"), page.getByText("新名称", { exact: true })];
  const names = row(page, "IMG_4021.jpg").getByText("IMG_4021.jpg");
  await expect(names.first()).toBeVisible();
  const left = async (of: typeof old) => Math.round((await of.boundingBox())?.x ?? 0);
  expect(await left(names.first())).toBe(await left(old));
  expect(await left(row(page, "IMG_4021.jpg").locator("svg + span"))).toBe(await left(renamed));
});
