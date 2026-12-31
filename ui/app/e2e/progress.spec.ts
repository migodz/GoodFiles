import { expect, type Page, test } from "@playwright/test";
import { allRead, hostSays, sentTo } from "./host";

const open = async (page: Page, state = "long") => {
  const query = new URLSearchParams({
    page: "folder",
    path: "D:\\工作\\秋季画册项目",
    state,
    lang: "zh-CN",
    theme: "light",
  });
  await page.goto(`/?${query}`);
  await allRead(page);
  await expect(row(page, "样片")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name }).first();
const notices = (page: Page) => page.getByRole("log", { name: "通知" });
const working = (page: Page) => notices(page).getByRole("progressbar");

/** Another app comes to the front. */
const leave = (page: Page) =>
  page.evaluate(() => {
    document.hasFocus = () => false;
  });

const copyInto = async (page: Page) => {
  await row(page, "项目计划书").click();
  await page.keyboard.press("Control+c");
  await page.keyboard.press("Control+v");
};

test("a long copy shows how far it is, and then in the same place that it is done", async ({
  page,
}) => {
  await open(page);
  await copyInto(page);
  await expect(notices(page).getByText(/^正在复制/)).toBeVisible();
  await expect(notices(page).getByText(/^\d+%$/)).toBeVisible();
  await expect(notices(page).getByText(/^已/)).toBeVisible({ timeout: 8000 });
  await expect(working(page)).toHaveCount(0);
  await expect(notices(page).getByRole("button", { name: "撤销" })).toHaveCount(1);
});

test("a short copy shows no progress", async ({ page }) => {
  await open(page, "slow-operations");
  await page.evaluate(() => {
    const seen = globalThis as unknown as { bars: number };
    seen.bars = 0;
    new MutationObserver(() => {
      seen.bars += document.querySelectorAll("[role=log] [role=progressbar]").length;
    }).observe(document.body, { childList: true, subtree: true });
  });
  await copyInto(page);
  await expect(notices(page).getByText(/^已/)).toBeVisible();
  expect(await page.evaluate(() => (globalThis as unknown as { bars: number }).bars)).toBe(0);
});

test("progress that was closed stays closed", async ({ page }) => {
  await open(page);
  await copyInto(page);
  await notices(page)
    .getByRole("button", { name: /^正在复制/ })
    .focus();
  await page.keyboard.press("Escape");
  await expect(working(page)).toHaveCount(0);
  await page.waitForTimeout(900);
  await expect(working(page)).toHaveCount(0);
  await expect(notices(page).getByText(/^已/)).toBeVisible({ timeout: 8000 });
});

test("a press on it leads to the transfers, where it is not shown twice", async ({ page }) => {
  await open(page);
  await copyInto(page);
  await notices(page)
    .getByRole("button", { name: /^正在复制/ })
    .click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  await expect(working(page)).toHaveCount(0);
});

test("in the background, Windows tells about the end, and only then", async ({ page }) => {
  await open(page, "");
  await copyInto(page);
  await expect(notices(page).getByText(/^已/)).toBeVisible();
  expect(await sentTo(page, "shell.notify")).toEqual([]);
  await leave(page);
  await page.keyboard.press("Control+v");
  await expect.poll(() => sentTo(page, "shell.notify")).toHaveLength(1);
  const [told] = (await sentTo(page, "shell.notify")) as { id: string; title: string }[];
  expect(told).toMatchObject({ title: "传输已完成", body: expect.stringMatching(/^已/) });
  await hostSays(page, "shell.notificationActivated", { id: told?.id ?? "" });
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
});

test("a failure in the background says why, and a new folder says nothing", async ({ page }) => {
  await open(page, "denied-paste");
  await leave(page);
  await page.keyboard.press("Control+Shift+n");
  await page.keyboard.press("Escape");
  await copyInto(page);
  await expect.poll(() => sentTo(page, "shell.notify")).toHaveLength(1);
  expect((await sentTo(page, "shell.notify"))[0]).toMatchObject({ title: "传输未完成" });
});

test("several copies in a row are told as one", async ({ page }) => {
  await open(page, "");
  await copyInto(page);
  await expect(notices(page).getByText(/^已/)).toHaveCount(1);
  await page.keyboard.press("Control+v");
  await expect(notices(page).getByText(/^已将 2 个项目/)).toBeVisible();
  await expect(notices(page).getByText(/^已/)).toHaveCount(1);
});

test("a file opens in its app by a double click or Enter", async ({ page }) => {
  await open(page, "");
  await row(page, "项目计划书").dblclick();
  await expect.poll(() => sentTo(page, "shell.open")).toHaveLength(1);
  await page.keyboard.press("Enter");
  await expect.poll(() => sentTo(page, "shell.open")).toHaveLength(2);
});

test("a folder opens in a new window from the menu", async ({ page }) => {
  await open(page, "");
  await row(page, "样片").click({ button: "right" });
  await page.getByRole("menuitem", { name: "在新窗口中打开" }).click();
  await expect
    .poll(() => sentTo(page, "app.openWindow"))
    .toEqual([{ path: "D:\\工作\\秋季画册项目\\样片" }]);
});
