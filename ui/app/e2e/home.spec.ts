import type { Location } from "@goodfiles/contracts";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { hostSays, sentTo } from "./host";

const start = async (page: Page, query: Record<string, string> = {}) => {
  const all = { lang: "zh-CN", theme: "light", now: "2026-12-30T11:00", ...query };
  await page.goto(`/?${new URLSearchParams(all)}`);
  await page.getByRole("heading", { level: 1 }).waitFor();
};
const files = (page: Page) => page.getByRole("listbox", { name: "最近使用" }).getByRole("option");
const folders = (page: Page) =>
  page.getByRole("listbox", { name: "常用文件夹" }).getByRole("option");
const locations = (page: Page) => page.getByRole("listbox", { name: "位置" }).getByRole("option");
const notice = (page: Page) => page.getByRole("log").filter({ hasText: "已从列表中移除" });
const title = (page: Page, name: string) => page.getByRole("heading", { level: 1, name });
const scrollTop = (page: Page) =>
  page.evaluate(() => document.querySelector("main [data-scroll-area]")?.scrollTop ?? 0);
const press = async (page: Page, ...keys: string[]) => {
  for (const key of keys) await page.keyboard.press(key);
};
const isSelected = (item: Locator) => expect(item).toHaveAttribute("aria-selected", "true");

test("a tab starts at home, which shows files, folders and locations", async ({ page }) => {
  await start(page);
  await expect(page.getByRole("tab")).toHaveText(["主页"]);
  await expect(files(page)).toHaveCount(4);
  await expect(files(page).first()).toContainText("项目计划书.docx");
  await expect(files(page).first()).toContainText("秋季画册项目，今天 10:42");
  await expect(files(page).nth(3)).toContainText("昨天 17:20");
  // Favourites first, then what is used often. None twice and none that is excluded.
  await expect(folders(page)).toHaveText([
    /^秋季画册项目/,
    /^样片/,
    /^参考资料/,
    /^下载/,
    /^春季画册项目/,
    /^品牌规范/,
  ]);
  await expect(folders(page).first()).toContainText("14");
  await expect(locations(page).first()).toHaveText(/Windows \(C:\).*67%.*可用 168 GB，共 512 GB/);
  expect(await sentTo(page, "library.recent")).toContainEqual({ limit: 4, folders: false });
});

test("the arrow keys go through the rows, with one stop for Tab", async ({ page }) => {
  await start(page);
  await expect(files(page).first()).toBeFocused();
  // Nothing is marked before a key is used, and the first one selects what is there.
  await expect(page.locator("[role='option'][aria-selected='true']")).toHaveCount(0);
  await press(page, "ArrowRight");
  await isSelected(files(page).first());
  await press(page, "ArrowRight");
  await isSelected(files(page).nth(1));
  await expect(files(page).nth(1)).toBeFocused();
  await expect(page.locator("[role='option'][aria-selected='true']")).toHaveCount(1);
  await press(page, "ArrowDown");
  await expect(page.getByRole("button", { name: "管理" })).toBeFocused();
  await press(page, "ArrowDown", "ArrowDown");
  await isSelected(locations(page).nth(2));
  await press(page, "Home");
  await expect(page.getByRole("button", { name: "查看全部" })).toBeFocused();
  expect(await scrollTop(page)).toBe(0);
  await press(page, "Tab");
  await expect(page.locator("main [data-key]:focus")).toHaveCount(0);
  await expect(page.locator("main [data-key][tabindex='0']")).toHaveCount(1);
});

test("Enter and a double click open, and going back finds everything as it was", async ({
  page,
}) => {
  await page.setViewportSize({ width: 900, height: 560 });
  await start(page);
  await folders(page).nth(4).click();
  await isSelected(folders(page).nth(4));
  await expect(title(page, "主页")).toBeVisible();
  const top = await scrollTop(page);
  expect(top).toBeGreaterThan(0);
  await folders(page).nth(4).dblclick();
  await expect(title(page, "春季画册项目")).toBeVisible();
  await press(page, "Alt+ArrowLeft");
  await isSelected(folders(page).nth(4));
  await expect(folders(page).nth(4)).toBeFocused();
  expect(await scrollTop(page)).toBe(top);

  await files(page).first().dblclick();
  await expect
    .poll(() => sentTo(page, "shell.open"))
    .toEqual([
      { items: [{ kind: "path", path: "D:\\工作\\秋季画册项目\\项目计划书.docx" }], app: null },
    ]);
  await expect
    .poll(async () => (await sentTo(page, "library.recordOpened")).at(-1)?.paths)
    .toEqual(["D:\\工作\\秋季画册项目\\项目计划书.docx"]);
  await press(page, "Enter");
  await expect.poll(async () => (await sentTo(page, "shell.open")).length).toBe(2);
});

test("a folder opens in a tab of its own with Ctrl or the wheel button", async ({ page }) => {
  await start(page);
  await folders(page)
    .first()
    .dblclick({ modifiers: ["Control"] });
  await folders(page).nth(1).click({ button: "middle" });
  await expect(page.getByRole("tab")).toHaveText(["主页", "样片", "秋季画册项目"]);
  await expect(page.getByRole("tab", { name: "主页" })).toHaveAttribute("aria-selected", "true");
});

test("a location opens here, and View all leads to the recent files", async ({ page }) => {
  await start(page);
  await locations(page).nth(1).dblclick();
  await expect(title(page, "Data (D:)")).toBeVisible();
  await press(page, "Alt+Home");
  await page.getByRole("button", { name: "查看全部" }).click();
  await expect(title(page, "最近使用")).toBeVisible();
});

test("a press on an empty place selects nothing, and keys go on working", async ({ page }) => {
  await start(page);
  await files(page).nth(2).click();
  await title(page, "主页").click();
  await expect(page.locator("[role='option'][aria-selected='true']")).toHaveCount(0);
  await press(page, "ArrowRight");
  await isSelected(files(page).nth(2));
});

test("folders are hidden and shown again, and stay in their order", async ({ page }) => {
  await start(page);
  await folders(page).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "不在主页显示" }).click();
  await expect(folders(page).first()).toContainText("样片");
  // Another one moves up.
  await expect(folders(page)).toHaveCount(6);
  await isSelected(folders(page).first());
  await expect
    .poll(() => sentTo(page, "library.setHiddenFolders"))
    .toEqual([{ paths: ["D:\\工作\\秋季画册项目"] }]);

  await page.getByRole("button", { name: "管理" }).click();
  const menu = page.getByRole("menu", { name: "管理常用文件夹" });
  const entry = menu.getByRole("menuitemcheckbox", { name: "秋季画册项目" });
  await expect(entry).toHaveAttribute("aria-checked", "false");
  await entry.click();
  await expect(entry).toHaveAttribute("aria-checked", "true");
  await expect(folders(page).first()).toContainText("秋季画册项目");
  await press(page, "Escape");
  await expect(menu).toHaveCount(0);
});

test("a file leaves the list, but not the disk, and comes back", async ({ page }) => {
  await start(page);
  await files(page).nth(1).click();
  await press(page, "Shift+F10");
  await page.getByRole("menuitem", { name: "从最近使用中移除" }).click();
  await expect(files(page).nth(1)).toContainText("会议纪要");
  await isSelected(files(page).nth(1));
  await expect(notice(page)).toBeVisible();
  expect(await sentTo(page, "ops.start")).toEqual([]);
  await page.getByRole("button", { name: "撤销" }).click();
  await expect(files(page).nth(1)).toContainText("微信图片");
  await expect(page.getByText("已将 1 个项目恢复到列表")).toBeAttached();
  await expect(page.locator("main [data-key]:focus")).toHaveCount(1);
});

test("the folder of a file opens with the file selected", async ({ page }) => {
  await start(page);
  await files(page).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "打开所在位置" }).click();
  await expect(title(page, "秋季画册项目")).toBeVisible();
  await isSelected(page.getByRole("row").filter({ hasText: "项目计划书.docx" }));
});

test("parts that take long neither hide nor move the others", async ({ page }) => {
  await start(page, { state: "library-slow" });
  await expect(locations(page)).toHaveCount(3);
  await expect(files(page)).toHaveCount(0);
  const before = await locations(page).first().boundingBox();
  await expect(files(page)).toHaveCount(4);
  await expect(folders(page)).toHaveCount(6);
  expect(await locations(page).first().boundingBox()).toEqual(before);
});

test("without records the page says why", async ({ page }) => {
  await start(page, { state: "nothing-yet" });
  await expect(page.getByText("没有最近使用的文件")).toBeVisible();
  await expect(page.getByRole("button", { name: "查看全部" })).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "常用文件夹" })).toHaveCount(0);
  await expect(locations(page).first()).toBeFocused();

  await start(page, { state: "recent-off" });
  await expect(page.getByText("未记录最近使用的文件")).toBeVisible();
  await expect(page.getByRole("button", { name: "查看全部" })).toHaveCount(0);
  await expect(folders(page)).toHaveCount(3);
});

test("a part that fails is read again by itself", async ({ page }) => {
  await start(page, { state: "recent-fails" });
  await expect(page.getByText("无法读取最近使用的文件")).toBeVisible();
  await expect(folders(page)).toHaveCount(6);
  await page.getByRole("button", { name: "重试" }).click();
  await expect(files(page)).toHaveCount(4);
});

test("locations that are away or nearly full can be told apart", async ({ page }) => {
  await start(page);
  await expect(locations(page)).toHaveCount(3);
  const at = (change: Partial<Location>): Location => ({
    kind: "fixed",
    path: "C:\\",
    label: "Windows (C:)",
    online: true,
    totalBytes: 1000 * 1024 ** 3,
    freeBytes: 50 * 1024 ** 3,
    ...change,
  });
  const away = { path: "\\\\nas\\studio", label: "Studio NAS", online: false };
  await hostSays(page, "browse.locationsChanged", {
    items: [at({}), at({ kind: "network", ...away, totalBytes: null, freeBytes: null })],
  });
  await expect(locations(page)).toHaveCount(2);
  await expect(locations(page).first()).toContainText("95%");
  await expect(locations(page).first().locator("[data-state='failed']")).toHaveCount(1);
  await expect(locations(page).nth(1)).toContainText("未连接");
  await expect(locations(page).nth(1)).not.toContainText("%");
});

test("a folder without access and one that is away say so with a symbol", async ({ page }) => {
  await start(page, { state: "folders-away" });
  const symbols = folders(page).locator("span[class*=front] svg");
  await expect(symbols).toHaveCount(2);
  await expect(folders(page).nth(1)).not.toContainText("86");
});

test("as many cards stand in a row as there is room for", async ({ page }) => {
  await start(page);
  await expect(files(page)).toHaveCount(4);
  await page.setViewportSize({ width: 800, height: 560 });
  await expect(files(page)).toHaveCount(3);
  const tops = async (items: Locator) => {
    const boxes = await Promise.all((await items.all()).map((item) => item.boundingBox()));
    return new Set(boxes.map((box) => Math.round(box?.y ?? 0))).size;
  };
  await expect(folders(page)).toHaveCount(6);
  expect(await tops(folders(page))).toBe(2);
  const wide = await page.evaluate(() => {
    const view = document.querySelector("main [data-scroll-area]");
    return view ? view.scrollWidth - view.clientWidth : 1;
  });
  expect(wide).toBe(0);
});

test("pictures that are still on their way are let go with the page", async ({ page }) => {
  await page.route("**/*.jpg*", () => undefined);
  await start(page);
  await expect.poll(async () => (await sentTo(page, "media.visuals")).length).toBeGreaterThan(0);
  await expect(files(page).nth(1).locator("img")).toBeAttached();
  await press(page, "Alt+Home");
  await locations(page).nth(1).dblclick();
  await expect
    .poll(async () => (await sentTo(page, "media.release")).flatMap(({ urls }) => urls).length)
    .toBeGreaterThan(1);
});

test("entered folders are written down, drives are not", async ({ page }) => {
  await start(page);
  await locations(page).nth(1).dblclick();
  await expect(title(page, "Data (D:)")).toBeVisible();
  await press(page, "Alt+ArrowLeft");
  await folders(page).first().dblclick();
  await expect(title(page, "秋季画册项目")).toBeVisible();
  await expect
    .poll(() => sentTo(page, "library.recordOpened"))
    .toEqual([{ paths: ["D:\\工作\\秋季画册项目"] }]);
});

test("a host without a library leaves the locations and says what is missing", async ({ page }) => {
  const errors: Error[] = [];
  page.on("pageerror", (error) => errors.push(error));
  await start(page, { state: "library-missing" });
  await expect(page.getByText("无法读取最近使用的文件")).toBeVisible();
  await expect(page.getByText("无法读取常用文件夹")).toBeVisible();
  await locations(page).nth(1).dblclick();
  await expect(title(page, "Data (D:)")).toBeVisible();
  await press(page, "Alt+Home");
  await page.getByRole("button", { name: "查看全部" }).waitFor({ state: "detached" });
  await page.getByRole("button", { name: "最近使用", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("无法读取最近使用的文件");
  expect(errors).toEqual([]);
});

/** The part of an element that a press reaches, from 0 to 1. */
const reachable = (item: Locator) =>
  item.evaluate((element) => {
    const { left, top, width, height } = element.getBoundingClientRect();
    const steps = Array.from({ length: 10 }, (_, index) => (index + 0.5) / 10);
    const points = steps.flatMap((x) => steps.map((y) => [left + x * width, top + y * height]));
    const own = points.filter(([x = 0, y = 0]) =>
      element.contains(document.elementFromPoint(x, y)),
    );
    return own.length / points.length;
  });

test("what looks out of a folder does not cover what stands above it", async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1080 });
  await start(page);
  await expect(folders(page).nth(4).locator("img").first()).toBeAttached();
  const manage = page.getByRole("button", { name: "管理" });
  expect(await reachable(manage)).toBeGreaterThan(0.95);
  await manage.click();
  await expect(page.getByRole("menu", { name: "管理常用文件夹" })).toBeVisible();

  await press(page, "Escape");
  await page.setViewportSize({ width: 800, height: 700 });
  expect(await reachable(folders(page).first())).toBeGreaterThan(0.95);
});

for (const key of ["Enter", "Space"]) {
  test(`a part that failed is read again with ${key}`, async ({ page }) => {
    await start(page, { state: "recent-fails" });
    await expect(folders(page)).toHaveCount(6);
    await expect(folders(page).first()).toBeFocused();
    await press(page, "Shift+Tab");
    await expect(page.getByRole("button", { name: "重试" })).toBeFocused();
    await press(page, key);
    await expect(files(page)).toHaveCount(4);
    await expect(title(page, "主页")).toBeVisible();
  });
}

test("a part that failed says what to do next", async ({ page }) => {
  await start(page, { state: "library-missing" });
  await expect(page.getByText("请重试；如果问题仍然存在，请重新启动 GoodFiles。")).toHaveCount(2);
});

test("a folder opens in a tab of its own with Ctrl+Shift+Enter", async ({ page }) => {
  await start(page);
  await folders(page).nth(1).click();
  await press(page, "Control+Shift+Enter");
  await expect(page.getByRole("tab")).toHaveText(["主页", "样片"]);
  await expect(page.getByRole("tab", { name: "主页" })).toHaveAttribute("aria-selected", "true");
  await files(page).first().click();
  await press(page, "Control+Shift+Enter");
  await expect(page.getByRole("tab")).toHaveCount(2);
  expect(await sentTo(page, "shell.open")).toEqual([]);
});

test("F5 reads everything again", async ({ page }) => {
  await start(page);
  await expect(files(page)).toHaveCount(4);
  await expect.poll(async () => (await sentTo(page, "browse.itemDetails")).length).toBe(1);
  const read = ["library.recent", "library.frequent", "browse.locations"] as const;
  const before = await Promise.all(read.map((method) => sentTo(page, method)));
  await press(page, "F5");
  for (const [index, method] of read.entries()) {
    await expect
      .poll(async () => (await sentTo(page, method)).length)
      .toBeGreaterThan(before[index]?.length ?? 0);
  }
  await expect.poll(async () => (await sentTo(page, "browse.itemDetails")).length).toBe(2);
});

for (const { width, height } of [
  { width: 1440, height: 900 },
  { width: 800, height: 560 },
]) {
  test(`a tooltip stands below what it belongs to, ${width} × ${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await start(page);
    const items = [
      files(page).first().getByText("秋季画册项目，"),
      files(page).nth(2).getByText("下载，"),
      locations(page).first().getByText("Windows (C:)"),
    ];
    for (const item of items) {
      await item.scrollIntoViewIfNeeded();
      await item.hover();
      const tip = page.locator("[class*=tooltip]:popover-open");
      await expect(tip).toBeVisible();
      const [box, own] = [await tip.boundingBox(), await item.boundingBox()];
      if (!box || !own) throw new Error("not on screen");
      const below = box.y - (own.y + own.height);
      const above = own.y - (box.y + box.height);
      expect(Math.max(below, above)).toBeGreaterThanOrEqual(0);
      expect(Math.max(below, above)).toBeLessThan(12);
      expect(box.x).toBeLessThan(own.x + own.width);
      expect(box.x + box.width).toBeGreaterThan(own.x);
      await title(page, "主页").hover();
      await expect(tip).toHaveCount(0);
    }
  });
}

for (const { width, height } of [
  { width: 1180, height: 800 },
  { width: 1100, height: 720 },
  { width: 900, height: 640 },
  { width: 1440, height: 900 },
]) {
  test(`cards appear where their outlines were, ${width} × ${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await start(page, { state: "library-slow" });
    await expect(locations(page)).toHaveCount(3);
    const place = () => locations(page).first().boundingBox();
    const outlines = page.locator("main [aria-hidden='true'][class*=outlines] > *");
    const boxes = (items: Locator) =>
      items.evaluateAll((all) =>
        all.map((each) => {
          const { x, y, width: w, height: h } = each.getBoundingClientRect();
          return [x, y, w, h].map(Math.round);
        }),
      );
    const [before, outlined] = [await place(), await boxes(outlines)];
    await expect(folders(page)).toHaveCount(6);
    await expect(files(page).first()).toBeVisible();
    expect(await place()).toEqual(before);
    expect([...(await boxes(files(page))), ...(await boxes(folders(page)))]).toEqual(outlined);
  });
}

test("outlines can be seen and change slowly, unless motion is reduced", async ({ page }) => {
  const look = () =>
    page
      .locator("main [class*=block]")
      .first()
      .evaluate((block) => {
        const probe = document.createElement("i");
        probe.style.background = "var(--surface-track)";
        document.body.append(probe);
        const track = getComputedStyle(probe).backgroundColor;
        probe.remove();
        const running: Animation[] = [];
        for (let each: Element | null = block; each; each = each.parentElement) {
          running.push(...each.getAnimations());
        }
        const endless = running.filter((each) => each.effect?.getTiming().iterations === Infinity);
        return {
          isTrack: getComputedStyle(block).backgroundColor === track,
          periods: endless.map((each) => each.effect?.getTiming().duration),
        };
      });
  await start(page, { state: "library-loading", theme: "dark" });
  await expect(page.getByRole("heading", { name: "常用文件夹" })).toBeVisible();
  expect(await look()).toEqual({ isTrack: true, periods: [1400] });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await start(page, { state: "library-loading", theme: "dark" });
  await expect(page.getByRole("heading", { name: "常用文件夹" })).toBeVisible();
  const still = await look();
  expect(still.isTrack).toBe(true);
  expect(still.periods.every((each) => each === 0)).toBe(true);
});

test("changes meanwhile are read when the page is opened again", async ({ page }) => {
  await start(page);
  await expect(files(page)).toHaveCount(4);
  await page.getByRole("button", { name: "查看全部" }).click();
  await expect(page.getByRole("grid")).toBeVisible();
  await press(page, "Alt+ArrowLeft");
  await expect(files(page)).toHaveCount(4);
  await locations(page).nth(1).dblclick();
  await expect(title(page, "Data (D:)")).toBeVisible();
  const reads = async () =>
    (await sentTo(page, "library.recent")).filter(({ limit }) => limit === 4).length;
  const before = await reads();
  const none = { tags: false, favorites: false, searches: false, paths: [], more: false };
  for (let i = 0; i < 5; i++) {
    await hostSays(page, "library.changed", { ...none, recent: true });
  }
  await page.waitForTimeout(200);
  expect(await reads()).toBe(before);
  await press(page, "Alt+Home");
  await expect.poll(reads).toBe(before + 1);
});

test("a network location says that it is being looked for", async ({ page }) => {
  await start(page);
  await expect(locations(page)).toHaveCount(3);
  const nas = { path: "\\\\nas\\studio", label: "Studio NAS", online: false, checking: true };
  await hostSays(page, "browse.locationsChanged", {
    items: [{ kind: "network", ...nas, totalBytes: null, freeBytes: null }],
  });
  await expect(locations(page)).toHaveText(["Studio NAS正在检查连接"]);
});

test("in high contrast, a selected folder has one ring", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await start(page);
  await folders(page).first().click();
  await isSelected(folders(page).first());
  await expect(folders(page).first()).toHaveCSS("outline-style", "solid");
  const shadows = await folders(page)
    .first()
    .locator("[class*=ring]")
    .evaluateAll((rings) => rings.map((ring) => getComputedStyle(ring).boxShadow));
  expect(shadows).toEqual(["none"]);
});

for (const { width, height } of [
  { width: 1280, height: 720 },
  { width: 1440, height: 900 },
  { width: 1920, height: 1080 },
]) {
  test(`pictures are about as wide as pages, ${width} × ${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await start(page);
    const pictures = files(page).locator("[data-shown] img");
    await expect(pictures).toHaveCount(4);
    // The second one is a photograph.
    const [document = 0, photograph = 0] = await pictures.evaluateAll((all) =>
      all.map((each) => Math.round(each.clientWidth)),
    );
    if (width < 1920) expect(photograph).toBe(204);
    else expect(Math.abs(document - photograph)).toBeLessThanOrEqual(8);
  });
}
