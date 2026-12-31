import { expect, type Locator, type Page, test } from "@playwright/test";
import { sentTo } from "./host";

const start = async (page: Page, query: Record<string, string> = {}) => {
  const all = { page: "recent", lang: "zh-CN", theme: "light", now: "2026-12-30T11:00", ...query };
  await page.goto(`/?${new URLSearchParams(all)}`);
  await page.getByRole("heading", { level: 1, name: "最近使用" }).waitFor();
};
const grid = (page: Page) => page.getByRole("grid", { name: "最近使用" });
const row = (page: Page, text: string) => grid(page).getByRole("row").filter({ hasText: text });
const card = (page: Page, text: string) =>
  grid(page).locator("[role='gridcell'][aria-selected]").filter({ hasText: text });
const heading = (page: Page, text: string) =>
  grid(page).locator("[role='row'][aria-expanded]").filter({ hasText: text });
const selected = (page: Page) => grid(page).locator("[aria-selected='true']");
const isSelected = (item: Locator) => expect(item).toHaveAttribute("aria-selected", "true");
const isCurrent = async (page: Page, item: Locator) =>
  expect(grid(page)).toHaveAttribute(
    "aria-activedescendant",
    (await item.getAttribute("id")) ?? "",
  );
const press = async (page: Page, ...keys: string[]) => {
  for (const key of keys) await page.keyboard.press(key);
};
const scroller = (page: Page) => page.locator("main [data-scroll-area]");
const PLAN = "D:\\工作\\秋季画册项目\\项目计划书.docx";

test("files stand in groups by the day they were used", async ({ page }) => {
  await start(page);
  await expect(page.getByText("42 个项目，过去 30 天")).toBeVisible();
  await expect(card(page, "")).toHaveCount(4);
  await expect(grid(page).getByText("文件，38 项")).toBeVisible();
  await expect(heading(page, "今天")).toContainText("3");
  await expect(heading(page, "")).toHaveCount(5);
  await expect(row(page, "项目计划书")).toContainText(/工作 \/ 秋季画册项目10:42/);
  await expect(row(page, "章节页_林海")).toContainText(/秋季画册项目 \/ 版式设计17:20/);
  await expect(row(page, "封面设计")).toContainText("12 月 28 日 15:12");
  await expect(row(page, "封面草图_02")).toContainText("文件已移动或删除");
  await expect(row(page, "项目计划书").getByText("10:42")).toHaveAttribute("data-tip", /10:42/);
});

test("the arrow keys go through cards, headings and files", async ({ page }) => {
  await start(page);
  await expect(grid(page)).toBeFocused();
  await expect(selected(page)).toHaveCount(0);
  await press(page, "ArrowRight");
  await isSelected(card(page, "秋季画册项目"));
  await press(page, "ArrowRight");
  await isSelected(card(page, "样片"));
  await press(page, "ArrowDown");
  await isCurrent(page, heading(page, "今天"));
  await expect(selected(page)).toHaveCount(0);
  await press(page, "ArrowDown");
  await isSelected(row(page, "项目计划书"));
  await press(page, "ArrowLeft");
  await isCurrent(page, heading(page, "今天"));
  await press(page, "ArrowLeft");
  await expect(heading(page, "今天")).toHaveAttribute("aria-expanded", "false");
  await expect(row(page, "项目计划书")).toHaveCount(0);
  await press(page, "ArrowDown");
  await isCurrent(page, heading(page, "昨天"));
  await press(page, "ArrowUp", "Enter");
  await expect(row(page, "项目计划书")).toBeVisible();
  await press(page, "Space");
  await expect(selected(page)).toHaveCount(3);
  await press(page, "End");
  await isSelected(row(page, "山谷 25.jpg"));
  await expect(row(page, "山谷 25.jpg")).toBeInViewport({ ratio: 1 });
  await press(page, "Home");
  await isSelected(card(page, "秋季画册项目"));
  await expect.poll(() => scroller(page).evaluate((view) => view.scrollTop)).toBe(0);
});

test("a row that the keyboard goes up to is not hidden below the headings", async ({ page }) => {
  await page.setViewportSize({ width: 1100, height: 600 });
  await start(page);
  await press(page, "End");
  for (let i = 0; i < 20; i++) await press(page, "ArrowUp");
  const box = await selected(page).boundingBox();
  const top = await heading(page, "本月早些时候").boundingBox();
  expect(box?.y).toBeGreaterThanOrEqual((top?.y ?? 0) + (top?.height ?? 0) - 1);
});

test("several files are selected and opened together", async ({ page }) => {
  await start(page);
  await row(page, "项目计划书").click();
  await row(page, "章节页_林海").click({ modifiers: ["Shift"] });
  // The heading between them does not count.
  await expect(selected(page)).toHaveCount(4);
  await row(page, "会议纪要").click({ modifiers: ["Control"] });
  await expect(selected(page)).toHaveCount(3);
  await press(page, "Enter");
  await expect.poll(async () => (await sentTo(page, "shell.open")).at(-1)?.items.length).toBe(3);
  await expect.poll(async () => (await sentTo(page, "library.recordOpened")).length).toBe(1);
  // Without Ctrl, a press on one of them selects only that one.
  await row(page, "章节页_林海").click();
  await expect(selected(page)).toHaveCount(1);
  await press(page, "Control+a");
  await expect(row(page, "章节页_林海")).toHaveAttribute("data-many");
  await press(page, "Escape");
  await expect(selected(page)).toHaveCount(0);
  await row(page, "章节页_林海").click();
  await page.getByText("仅记录在本机").click();
  await expect(selected(page)).toHaveCount(0);
});

test("a double click opens a file or a folder", async ({ page }) => {
  await start(page);
  await row(page, "印刷预算").dblclick();
  await expect.poll(async () => (await sentTo(page, "shell.open")).length).toBe(1);
  // It was used just now.
  await expect(heading(page, "今天")).toContainText("4");
  await card(page, "下载").dblclick();
  await expect(page.getByRole("heading", { level: 1, name: "下载" })).toBeVisible();
});

test("Delete removes only the records, and they can be brought back", async ({ page }) => {
  await start(page);
  await row(page, "微信图片").click();
  await press(page, "Shift+Delete");
  expect(await sentTo(page, "library.forgetRecent")).toEqual([]);
  await press(page, "Delete");
  await expect(row(page, "微信图片")).toHaveCount(0);
  await isSelected(row(page, "会议纪要"));
  await press(page, "Control+d");
  await expect(heading(page, "今天")).toContainText("1");
  await expect(page.getByText("41 个项目")).toHaveCount(0);
  await expect(page.getByText("40 个项目，过去 30 天")).toBeVisible();
  await page.getByRole("button", { name: "撤销" }).last().click();
  await expect(row(page, "会议纪要")).toContainText("09:12");
  await expect(page.getByText("已将 1 个项目恢复到列表")).toBeAttached();
  await expect(grid(page)).toBeFocused();
  const sent = await page.evaluate(() =>
    (globalThis as unknown as { sentToHost: { method: string }[] }).sentToHost
      .map(({ method }) => method)
      .filter((method) => method.startsWith("ops.")),
  );
  expect(sent).toEqual([]);
});

test("a file that is gone is not opened but can be looked for", async ({ page }) => {
  await start(page);
  await row(page, "封面草图_02").dblclick();
  const menu = page.getByRole("menu");
  await expect(menu.getByRole("menuitem")).toHaveText([/查找此文件/, /从列表中移除/]);
  expect(await sentTo(page, "shell.open")).toEqual([]);
  await menu.getByRole("menuitem", { name: "查找此文件" }).click();
  await expect(page.getByRole("combobox")).toHaveValue("封面草图_02.png");
});

test("the menu of a file leads to its folder", async ({ page }) => {
  await start(page);
  await row(page, "印刷预算").click({ button: "right" });
  await isSelected(row(page, "印刷预算"));
  await page.getByRole("menuitem", { name: "打开所在位置" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "秋季画册项目" })).toBeVisible();
  await isSelected(page.getByRole("row").filter({ hasText: "印刷预算.xlsx" }));
  await press(page, "Alt+ArrowLeft");
  await isSelected(row(page, "印刷预算"));
});

test("the filter narrows the list and says so", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "筛选", exact: true }).click();
  const panel = page.getByRole("dialog", { name: "筛选" });
  await panel.getByText("图片", { exact: true }).click();
  await expect(panel.getByRole("status")).toHaveText("27 项匹配");
  await panel.getByRole("button", { name: "过去 7 天" }).click();
  await expect(panel.getByRole("status")).toHaveText("2 项匹配");
  await panel.getByRole("button", { name: "完成" }).click();
  await expect(panel).toHaveCount(0);
  await expect(card(page, "")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "筛选，已启用" })).toBeVisible();
  // Each condition goes with a press.
  await page.getByRole("main").getByRole("button", { name: "图片", exact: true }).click();
  await expect(row(page, "项目计划书")).toBeVisible();
  await page.getByRole("main").getByRole("button", { name: "清除", exact: true }).click();
  await expect(card(page, "")).toHaveCount(4);
});

test("clearing asks first, and can be limited to a time", async ({ page }) => {
  await start(page);
  await page.getByRole("button", { name: "清除列表…" }).click();
  const dialog = page.getByRole("dialog", { name: "清除最近使用的记录？" });
  await expect(dialog.getByRole("button", { name: "清除" })).toBeFocused();
  await press(page, "Escape");
  await expect(dialog).toHaveCount(0);
  expect(await sentTo(page, "library.clearRecent")).toEqual([]);

  await page.getByRole("button", { name: "清除列表…" }).click();
  await dialog.getByRole("combobox", { name: "时间范围" }).click();
  await expect(page.getByRole("option")).toHaveText(["全部", "过去 1 小时", "今天", "过去 7 天"]);
  await page.getByRole("option", { name: "今天" }).click();
  await dialog.getByRole("button", { name: "清除" }).click();
  await expect(heading(page, "今天")).toHaveCount(0);
  await expect(heading(page, "昨天")).toBeVisible();
  const midnight = await page.evaluate(() => new Date("2026-12-30T00:00").getTime());
  expect(await sentTo(page, "library.clearRecent")).toEqual([{ sinceMs: midnight }]);

  await page.getByRole("button", { name: "清除列表…" }).click();
  await press(page, "Enter");
  await expect(page.getByText("没有最近使用的文件")).toBeVisible();
  await expect(page.getByRole("button", { name: "清除列表…" })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  expect((await sentTo(page, "library.clearRecent")).at(-1)).toEqual({});
});

test("when nothing is recorded, the page leads to the settings", async ({ page }) => {
  await start(page, { state: "recent-off" });
  await expect(page.getByText("未记录最近使用的文件")).toBeVisible();
  await expect(page.getByRole("button", { name: "清除列表…" })).toHaveCount(0);
  await expect(page.getByText("个项目")).toHaveCount(0);
  await page.getByRole("button", { name: "记录设置" }).click();
  await expect(page.getByRole("dialog", { name: "设置" })).toBeVisible();
});

test("a list that cannot be read is read again on request", async ({ page }) => {
  await start(page, { state: "recent-fails" });
  await expect(page.getByRole("alert")).toContainText("无法读取最近使用的文件");
  // The folders were read, but they are not the whole number.
  await expect(page.getByText("个项目")).toHaveCount(0);
  await page.getByRole("button", { name: "重试" }).click();
  await expect(row(page, "项目计划书")).toBeVisible();
});

test("only what can be seen of a long list is drawn and asked for", async ({ page }) => {
  await start(page, { rows: "10000" });
  await expect(grid(page).getByText("文件，10,000 项")).toBeVisible();
  await expect(row(page, "连拍 00001")).toBeVisible();
  expect(await grid(page).getByRole("row").count()).toBeLessThan(150);

  // The scroll bar goes to the end in one movement.
  const bar = page.locator("main [class*=thumb]");
  const box = await bar.boundingBox();
  if (!box) throw new Error("no scroll bar");
  await page.mouse.move(box.x + box.width / 2, box.y + 10);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2, 890, { steps: 20 });
  await expect(row(page, "连拍 10000")).toBeInViewport();
  await page.mouse.up();
  await page.waitForTimeout(400);
  const asked = (await sentTo(page, "browse.itemDetails")).flatMap(({ paths }) => paths);
  expect(asked.length).toBeLessThan(1500);
  expect(new Set(asked).size).toBe(asked.length);
});

test("going back finds the same place and selection", async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 600 });
  await start(page);
  await press(page, "End");
  await row(page, "山谷 22.jpg").click();
  const before = await scroller(page).evaluate((view) => view.scrollTop);
  expect(before).toBeGreaterThan(0);
  await press(page, "Alt+Home");
  await expect(page.getByRole("heading", { level: 1, name: "主页" })).toBeVisible();
  await press(page, "Alt+ArrowLeft");
  await isSelected(row(page, "山谷 22.jpg"));
  expect(await scroller(page).evaluate((view) => view.scrollTop)).toBe(before);
});

test("the first file opens with keys alone", async ({ page }) => {
  await start(page);
  await press(page, "ArrowDown", "ArrowDown", "ArrowDown", "Enter");
  await expect
    .poll(() => sentTo(page, "shell.open"))
    .toEqual([{ items: [{ kind: "path", path: PLAN }], app: null }]);
});
