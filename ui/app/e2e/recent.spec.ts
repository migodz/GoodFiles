import { expect, type Locator, type Page, test } from "@playwright/test";
import { hostSays, sentTo } from "./host";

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
  // Both are one notice, and come back together.
  await expect(page.getByText("已从列表中移除 2 个项目")).toBeVisible();
  await page.getByRole("button", { name: "撤销" }).click();
  await expect(row(page, "会议纪要")).toContainText("09:12");
  await expect(row(page, "微信图片")).toContainText("09:47");
  await expect(page.getByText("已将 2 个项目恢复到列表")).toBeAttached();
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

const button = (page: Page, name: string) =>
  page.getByRole("main").getByRole("button", { name, exact: true });
const filterBy = async (page: Page, ...names: string[]) => {
  await button(page, "筛选").click();
  const panel = page.getByRole("dialog", { name: "筛选" });
  for (const name of names) await panel.getByText(name, { exact: true }).click();
  await panel.getByRole("button", { name: "完成" }).click();
  await expect(panel).toHaveCount(0);
};
/** How often the list was read. Others ask for recent items too. */
const reads = async (page: Page) =>
  (await sentTo(page, "library.recent")).filter(({ folders }) => folders === false).length;
const spoken = (page: Page, text: string) =>
  expect(page.getByRole("status").filter({ hasText: text })).toBeAttached();

for (const { width, height } of [
  { width: 1440, height: 900 },
  { width: 1920, height: 1080 },
]) {
  test(`conditions go with a press anywhere on them, ${width} × ${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await start(page);
    await filterBy(page, "过去 7 天");
    await expect(card(page, "").first().locator("img").first()).toBeAttached();
    const condition = button(page, "过去 7 天");
    const { width: w = 0, height: h = 0 } = (await condition.boundingBox()) ?? {};
    await condition.click({ position: { x: w / 2, y: h - 3 } });
    await expect(condition).toHaveCount(0);
    await expect(selected(page)).toHaveCount(0);
  });
}

test("the time of use is never cut", async ({ page }) => {
  for (const lang of ["zh-CN", "en"]) {
    for (const now of ["2026-12-30T11:00", "2027-01-10T11:00"]) {
      await page.goto(`/?${new URLSearchParams({ page: "recent", lang, now })}`);
      await page.getByRole("grid").getByRole("row").nth(3).waitFor();
      await page.evaluate(() => document.fonts.ready);
      expect(
        await page
          .getByRole("grid")
          .locator("[role='gridcell'][class*=time]")
          .evaluateAll((cells) => cells.filter((e) => e.scrollWidth > e.clientWidth).length),
      ).toBe(0);
      // The same column with every month and the longest numbers.
      const wide = await page.evaluate(
        ([language, isPast]) => {
          const cell = document.querySelector<HTMLElement>("[role='gridcell'][class*=time]");
          if (!cell) throw new Error("no rows");
          return Array.from({ length: 12 }, (_, month) => {
            const date = new Date(2026, month, 28, 22, 48);
            const zh = language === "zh-CN";
            const day = zh
              ? `${month + 1} 月 28 日`
              : date.toLocaleDateString("en", { month: "short", day: "numeric" });
            const past = zh ? `2026 年 ${day}` : `${day}, 2026`;
            cell.textContent = isPast ? past : zh ? `${day} 22:48` : `${day}, 10:48 PM`;
            return cell.scrollWidth > cell.clientWidth ? cell.textContent : "";
          }).filter(Boolean);
        },
        [lang, now.startsWith("2027")] as const,
      );
      expect(wide).toEqual([]);
    }
  }
});

test("the headings of the columns have the same size", async ({ page }) => {
  await start(page);
  const sizes = await grid(page)
    .getByRole("columnheader")
    .evaluateAll((all) => all.map((each) => getComputedStyle(each).fontSize));
  expect(sizes).toEqual(["12px", "12px", "12px"]);
});

for (const { width, height } of [
  { width: 1440, height: 900 },
  { width: 1280, height: 720 },
  { width: 800, height: 560 },
]) {
  test(`the list appears where its outlines were, ${width} × ${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await start(page, { state: "library-slow" });
    const outline = page.locator("main [aria-hidden='true'][class*=outline]");
    await expect(outline).toBeVisible();
    const left = (item: Locator) =>
      item.evaluateAll((all) =>
        all.map((each) => {
          const { x, y, width: w, height: h } = each.getBoundingClientRect();
          return [x, y, w, h].map(Math.round);
        }),
      );
    const parts = (area: Locator) =>
      Promise.all([
        left(area.locator("[class*=folder]:not([class*=folders]):not([role=row])")),
        left(area.locator("[class*=columns]")),
        left(area.locator("[class*=heading]").first()),
        left(area.locator("[class*=row]:not([class*=rows], [role=presentation])").first()),
        left(area.locator("[class*=row] > [class*=location]").first()),
        left(area.locator("[class*=row] > [class*=time]").first()),
      ]);
    const before = await parts(outline);
    expect(before.map((each) => each.length)).toEqual([4, 1, 1, 1, 1, 1]);
    await expect(row(page, "项目计划书")).toBeVisible();
    const after = await parts(grid(page));
    expect(after).toEqual(before);
  });
}

test("a condition that is taken away does not take the keyboard with it", async ({ page }) => {
  await start(page);
  await filterBy(page, "文档", "图片");
  await button(page, "文档").focus();
  await press(page, "Enter");
  await expect(button(page, "图片")).toBeFocused();
  await spoken(page, "筛选后显示 27 个项目");
  await press(page, "Enter");
  await expect(grid(page)).toBeFocused();
  await spoken(page, "筛选已清除");
  await press(page, "End");
  await isSelected(row(page, "山谷 25.jpg"));

  await filterBy(page, "图片");
  await button(page, "图片").click();
  await expect(grid(page)).toBeFocused();
});

test("the filter is used with the arrow keys, and Tab goes from part to part", async ({ page }) => {
  await start(page);
  await button(page, "筛选").focus();
  await press(page, "Enter");
  const panel = page.getByRole("dialog", { name: "筛选" });
  const box = (name: string) => panel.getByRole("checkbox", { name });
  await expect(box("文件夹")).toBeFocused();
  await press(page, "ArrowDown", "ArrowDown");
  await expect(box("图片")).toBeFocused();
  await press(page, "Enter");
  await expect(box("图片")).toBeChecked();
  await press(page, "Space");
  await expect(box("图片")).not.toBeChecked();
  await press(page, "Tab");
  await expect(panel.getByRole("button", { name: "今天" })).toBeFocused();
  await press(page, "ArrowRight", "Space");
  await expect(panel.getByRole("button", { name: "过去 7 天" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await press(page, "Shift+Tab");
  await expect(box("图片")).toBeFocused();
  await press(page, "Tab", "Tab", "ArrowRight");
  await expect(panel.getByRole("button", { name: "完成" })).toBeFocused();
  await press(page, "Tab");
  await expect(box("图片")).toBeFocused();
});

test("every row says which one of all it is", async ({ page }) => {
  await start(page, { rows: "5000" });
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "5008");
  const numbers = () =>
    grid(page)
      .getByRole("row")
      .evaluateAll((rows) =>
        rows.map((each) => Number(each.ariaRowIndex)).toSorted((a, b) => a - b),
      );
  const first = await numbers();
  expect(first.slice(0, 5)).toEqual([1, 2, 3, 4, 5]);
  await press(page, "End");
  await expect(row(page, "连拍 05000")).toHaveAttribute("aria-rowindex", "5008");
  expect((await numbers()).every((each) => each > 0)).toBe(true);
});

test("the row that the keyboard is at stays when it is scrolled away", async ({ page }) => {
  await start(page, { rows: "5000" });
  await expect(row(page, "连拍 00001")).toBeVisible();
  await press(page, "End");
  await expect(row(page, "连拍 05000")).toBeInViewport();
  await scroller(page).evaluate((view) => view.scrollTo(0, 0));
  await expect(row(page, "连拍 00001")).toBeVisible();
  const at = await grid(page).getAttribute("aria-activedescendant");
  await expect(page.locator(`[id=${JSON.stringify(at)}]`)).toHaveCount(1);
  await expect(row(page, "连拍 05000")).toHaveCount(1);
});

test("a message in place of the list can be answered with keys at once", async ({ page }) => {
  await start(page, { state: "recent-fails" });
  await expect(button(page, "重试")).toBeFocused();
  await press(page, "Enter");
  await expect(row(page, "项目计划书")).toBeVisible();
  await expect(grid(page)).toBeFocused();

  await start(page, { state: "recent-off" });
  await expect(button(page, "记录设置")).toBeFocused();

  await start(page, { state: "nothing-yet" });
  await expect(page.getByText("没有最近使用的文件")).toBeVisible();
  await expect(page.locator("main [data-page-focus]")).toBeFocused();
});

for (const [state, text] of [
  ["recent-off", "未记录最近使用的文件"],
  ["nothing-yet", "没有最近使用的文件"],
  ["recent-fails", "无法读取最近使用的文件"],
] as const) {
  test(`a message stands where the design has it: ${state}`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await start(page, { state });
    const message = page.getByRole("heading", { level: 2, name: text }).locator("..");
    // From 344 to 607 there. What is above it on the page makes no difference.
    await expect
      .poll(() =>
        message.evaluate((element) => {
          const first = element.firstElementChild?.getBoundingClientRect().top ?? 0;
          const last = element.lastElementChild?.getBoundingClientRect().bottom ?? 0;
          return Math.abs((first + last) / 2 - (344 + 607) / 2);
        }),
      )
      .toBeLessThanOrEqual(4);
  });
}

test("F5 reads the list again, and Ctrl+Shift+Enter opens folders in tabs", async ({ page }) => {
  await start(page);
  await expect(row(page, "项目计划书")).toBeVisible();
  const before = await reads(page);
  await press(page, "F5");
  await expect.poll(() => reads(page)).toBe(before + 1);
  await card(page, "参考资料").click();
  await press(page, "Control+Shift+Enter");
  await expect(page.getByRole("tab")).toHaveText(["最近使用", "参考资料"]);
  await card(page, "样片").click();
  await card(page, "下载").click({ modifiers: ["Control"] });
  await press(page, "Control+Shift+Enter");
  await expect(page.getByRole("tab")).toHaveText(["最近使用", "样片", "下载", "参考资料"]);
  await expect(page.getByRole("tab", { name: "最近使用" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
});

test("a line shows where rows go below what stays at the top", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await start(page);
  await expect(row(page, "项目计划书")).toBeVisible();
  const lines = page.locator("main [data-covers]");
  await expect(lines).toHaveCount(0);
  await scroller(page).evaluate((view) => view.scrollTo(0, 150));
  await expect(lines).toHaveCount(1);
  await expect(lines).toContainText("清除列表");
  await scroller(page).evaluate((view) => view.scrollTo(0, 1200));
  await expect(lines).toHaveCount(1);
  await expect(lines).toHaveText(/本月早些时候/);
  const height = await lines.evaluate((line) => getComputedStyle(line, "::after").height);
  expect(height).toBe("1px");
  await scroller(page).evaluate((view) => view.scrollTo(0, 0));
  await expect(lines).toHaveCount(0);
});

test("cards of folders are neither spread out nor too large", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await start(page);
  const boxOf = async (item: Locator) => {
    const box = await item.boundingBox();
    if (!box) throw new Error("not on screen");
    return box;
  };
  await expect(card(page, "")).toHaveCount(4);
  const art = await boxOf(card(page, "").first().locator("[class*=art]"));
  const name = await boxOf(card(page, "").first().locator("[class*=text]"));
  expect(name.y - (art.y + art.height)).toBeCloseTo(7, 0);
  const columns = await boxOf(grid(page).getByRole("columnheader").first().locator(".."));
  expect(columns.y - (name.y + name.height)).toBeCloseTo(10, 0);
  await page.setViewportSize({ width: 1920, height: 1080 });
  expect((await boxOf(card(page, "").first())).width).toBeLessThanOrEqual(264);
});

test("what was removed cannot be brought back once the list is cleared", async ({ page }) => {
  await start(page);
  await row(page, "微信图片").click();
  await press(page, "Delete");
  await expect(page.getByRole("button", { name: "撤销" })).toBeVisible();
  await button(page, "清除列表…").click();
  await page.getByRole("dialog").getByRole("button", { name: "清除" }).click();
  await expect(page.getByText("没有最近使用的文件")).toBeVisible();
  await expect(page.getByRole("button", { name: "撤销" })).toHaveCount(0);
});

test("changes meanwhile are read when the list is opened again", async ({ page }) => {
  await start(page);
  await expect(row(page, "项目计划书")).toBeVisible();
  await card(page, "下载").dblclick();
  await expect(page.getByRole("heading", { level: 1, name: "下载" })).toBeVisible();
  await page.waitForTimeout(200);
  const before = await reads(page);
  const none = { tags: false, favorites: false, searches: false, paths: [], more: false };
  for (let i = 0; i < 5; i++) {
    await hostSays(page, "library.changed", { ...none, recent: true });
  }
  await page.waitForTimeout(200);
  expect(await reads(page)).toBe(before);
  await press(page, "Alt+ArrowLeft");
  await expect.poll(() => reads(page)).toBeGreaterThan(before);
  await isSelected(card(page, "下载"));
});
