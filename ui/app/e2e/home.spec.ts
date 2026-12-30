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
const notice = (page: Page) => page.getByRole("status").filter({ hasText: "已从列表中移除" });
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
