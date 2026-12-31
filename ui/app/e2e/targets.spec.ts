// What a command works on is settled when its key is pressed, and a question that comes late opens
// only for whoever still waits for it.
import { expect, type Page, test } from "@playwright/test";
import { allRead, sentTo, started } from "./host";

const FOLDER = "D:\\工作\\秋季画册项目";
const NOTHING = { state: "", slow: "", readAhead: true };
const openFolder = async (page: Page, given: Partial<typeof NOTHING>) => {
  const { state, slow, readAhead } = { ...NOTHING, ...given };
  if (!readAhead) {
    await page.addInitScript(() => Object.assign(window, { requestIdleCallback: () => 0 }));
  }
  await page.goto(
    `/?${new URLSearchParams({ page: "folder", path: FOLDER, lang: "en", state, slow })}`,
  );
  if (readAhead) await allRead(page);
  await expect(page.getByRole("grid")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name }).first();
const dialog = (page: Page) => page.getByRole("dialog");
const field = (page: Page) => page.getByRole("grid").getByRole("textbox");
const copyAndPaste = async (page: Page) => {
  await row(page, "图片清单").click();
  await page.keyboard.press("Control+c");
  await expect.poll(() => sentTo(page, "shell.setClipboard")).toHaveLength(1);
  await page.keyboard.press("Control+v");
  await expect.poll(() => started(page)).toHaveLength(1);
};

test("a question about names whose dialog is read late does not take keys for a name", async ({
  page,
}) => {
  await page.route(/conflict-dialog-.*\.js/, async (route) => {
    await new Promise((go) => setTimeout(go, 1300));
    await route.continue();
  });
  await openFolder(page, { state: "conflicts", readAhead: false });
  await copyAndPaste(page);
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("report 1", { delay: 40 });
  const review = page.getByRole("alert").getByRole("button", { name: "Review" });
  await expect(review).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
  await expect(field(page)).toHaveValue("report 1.md");
  await page.keyboard.press("Enter");
  expect(await sentTo(page, "ops.resolve")).toEqual([]);
  await review.click();
  await expect(dialog(page)).toBeVisible();
});

test("the dialog about names opens for whoever waits, however late it is read", async ({
  page,
}) => {
  await page.route(/conflict-dialog-.*\.js/, async (route) => {
    await new Promise((go) => setTimeout(go, 700));
    await route.continue();
  });
  await openFolder(page, { state: "conflicts", readAhead: false });
  await copyAndPaste(page);
  await expect(dialog(page)).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("when the dialog about names cannot be read, it is read again, and others still open", async ({
  page,
}) => {
  let works = false;
  let asked = 0;
  await page.route(/conflict-dialog-.*\.js/, (route) => {
    asked++;
    return works ? route.continue() : route.abort();
  });
  await openFolder(page, { state: "conflicts", readAhead: false });
  await copyAndPaste(page);
  const review = page.getByRole("alert").getByRole("button", { name: "Review" });
  await expect(review).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Shift+Delete");
  await expect(dialog(page)).toContainText("拍摄脚本");
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  const before = asked;
  await review.click();
  // It still cannot be read, so that it is told once more.
  await expect.poll(() => asked).toBeGreaterThan(before);
  await expect(review).toBeVisible();
  works = true;
  await review.click();
  await expect(dialog(page)).toBeVisible();
});

const enter = async (page: Page) => {
  await openFolder(page, { slow: "browse.open:400" });
  await row(page, "图片清单").click();
  await page.keyboard.press("Control+c");
  await row(page, "版式设计").click();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab", { selected: true })).toContainText("版式设计");
};

for (const [name, key] of [
  ["pasting", "Control+v"],
  ["making a folder", "Control+Shift+N"],
  ["deleting", "Delete"],
] as const) {
  test(`${name} while another folder opens does nothing to the one before`, async ({ page }) => {
    await enter(page);
    await page.keyboard.press(key);
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("版式设计");
    await page.waitForTimeout(300);
    expect(await started(page)).toEqual([]);
  });
}

test("files and folders open as they were selected", async ({ page }) => {
  await openFolder(page, { slow: "shell.open:800" });
  await row(page, "版式设计").click();
  await row(page, "拍摄脚本").click({ modifiers: ["Control"] });
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab")).toHaveCount(2, { timeout: 500 });
  await row(page, "归档").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("Archive");
  await page.waitForTimeout(1000);
  await expect(page.getByRole("tab")).toHaveCount(2);
  await expect(page.getByRole("tab").filter({ hasText: "归档" })).toHaveCount(0);
  await expect(field(page)).toHaveValue("Archive");
  expect(await started(page)).toEqual([]);
});

for (const [what, open] of [
  [
    "the menu of tags",
    async (page: Page) => {
      await page.keyboard.press("Control+k");
      await page.getByRole("combobox").fill("add tag");
      await page
        .getByRole("option")
        .filter({ hasText: /^Add tag/ })
        .first()
        .click();
    },
  ],
  ["the dialog of properties", (page: Page) => page.keyboard.press("Alt+Enter")],
] as const)
  test(`${what} does not open under a name that is typed`, async ({ page }) => {
    await page.goto(
      `/?${new URLSearchParams({ page: "folder", path: "::{library}", lang: "en", slow: "browse.itemPaths:900" })}`,
    );
    await allRead(page);
    await row(page, "拍摄脚本").click();
    await open(page);
    await expect.poll(() => sentTo(page, "browse.itemPaths")).toHaveLength(1);
    await row(page, "归档").click();
    await page.keyboard.press("F2");
    await page.keyboard.type("Plan ");
    await page.waitForTimeout(1100);
    await page.keyboard.type("2");
    await expect(field(page)).toHaveValue("Plan 2");
    await expect(dialog(page)).toHaveCount(0);
    expect(await sentTo(page, "library.assignTags")).toEqual([]);
  });

const slowly = (page: Page, part: RegExp, ms: number) =>
  page.route(part, async (route) => {
    await new Promise((go) => setTimeout(go, ms));
    await route.continue();
  });

test("whoever has gone on while the dialog about names is read again is told again", async ({
  page,
}) => {
  let works = false;
  await page.route(/conflict-dialog-.*\.js/, async (route) => {
    if (!works) return route.abort();
    await new Promise((go) => setTimeout(go, 700));
    return route.continue();
  });
  await openFolder(page, { state: "conflicts", readAhead: false });
  await copyAndPaste(page);
  const review = page.getByRole("alert").getByRole("button", { name: "Review" });
  await expect(review).toBeVisible();
  works = true;
  await review.click();
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("report");
  await page.waitForTimeout(900);
  await expect(dialog(page)).toHaveCount(0);
  await expect(review).toBeVisible();
  await expect(field(page)).toHaveValue("report.md");
});

for (const [what, goOn] of [
  ["another item was selected", (page: Page) => row(page, "归档").click()],
  [
    "another place was opened",
    (page: Page) =>
      page.locator("[data-area=sidebar]").getByRole("button", { name: "Recycle Bin" }).click(),
  ],
] as const) {
  test(`the menu does not open when ${what} while it was read`, async ({ page }) => {
    await slowly(page, /folder-entries-.*\.js/, 700);
    await openFolder(page, { readAhead: false });
    if (what.startsWith("another item")) await row(page, "图片清单").click({ button: "right" });
    else await page.getByRole("heading", { level: 1 }).click({ button: "right" });
    await goOn(page);
    await page.waitForTimeout(1000);
    await expect(page.getByRole("menu")).toHaveCount(0);
  });
}

test("a menu that could not be read opens the next time", async ({ page }) => {
  let works = false;
  await page.route(/folder-entries-.*\.js/, (route) => (works ? route.continue() : route.abort()));
  await openFolder(page, { readAhead: false });
  await row(page, "图片清单").click();
  await page.keyboard.press("ContextMenu");
  await expect(page.getByRole("alert")).toBeVisible();
  works = true;
  await page.keyboard.press("ContextMenu");
  await expect(page.getByRole("menu")).toBeVisible();
});

test("keys that are held back while a command is read do not stop its question", async ({
  page,
}) => {
  await slowly(page, /deletion-.*\.js/, 500);
  await openFolder(page, { readAhead: false });
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Shift+Delete");
  await page.keyboard.press("Tab");
  await expect(dialog(page)).toContainText("拍摄脚本");
});

test("what was cut later cannot be moved twice, though the first has arrived", async ({ page }) => {
  await openFolder(page, { state: "slow-operations", slow: "ops.start:1500" });
  const cutInto = async (name: string) => {
    const before = (await sentTo(page, "shell.setClipboard")).length;
    await row(page, name).click();
    await page.keyboard.press("Control+x");
    await expect.poll(() => sentTo(page, "shell.setClipboard")).toHaveLength(before + 1);
    await pasteInto();
  };
  const pasteInto = async () => {
    await row(page, "归档").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Paste", exact: true }).click();
  };
  await cutInto("图片清单");
  await page.waitForTimeout(1200);
  await cutInto("拍摄脚本");
  await expect.poll(() => sentTo(page, "shell.finishPaste")).toHaveLength(1);
  await pasteInto();
  await expect(page.getByText(/^The items you cut are still being moved/)).toBeVisible();
  expect(await started(page)).toHaveLength(2);
});
