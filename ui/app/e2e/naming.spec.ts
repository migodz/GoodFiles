import { expect, type Page, test } from "@playwright/test";
import { allRead, sentTo, started } from "./host";

const FOLDER = "D:\\工作\\秋季画册项目";
const open = async (page: Page, state = "") => {
  const query = `page=folder&path=${encodeURIComponent(FOLDER)}&state=${state}`;
  await page.goto(`/?lang=en&now=2026-12-30T10:20&${query}`);
  await allRead(page);
  await expect(page.getByRole("grid")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name });
const selected = (page: Page) => page.locator("[role='row'][aria-selected='true']");
const field = (page: Page) => page.getByRole("textbox", { name: /^New name of/ });
const textSelected = (page: Page) =>
  field(page).evaluate((input: HTMLInputElement) =>
    input.value.slice(input.selectionStart ?? 0, input.selectionEnd ?? 0),
  );
const names = async (page: Page) =>
  (await started(page)).flatMap(({ changes }) =>
    ((changes ?? []) as { newName: string }[]).map(({ newName }) => newName),
  );

test("F2 changes the name in its place, without the extension", async ({ page }) => {
  await open(page);
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await expect(field(page)).toBeFocused();
  await expect(field(page)).toHaveValue("图片清单.json");
  expect(await textSelected(page)).toBe("图片清单");
  await page.keyboard.type("清单");
  await page.keyboard.press("Enter");
  await expect(field(page)).toHaveCount(0);
  await expect(row(page, "图片清单")).toHaveCount(0);
  await expect(selected(page)).toContainText("清单.json");
  await expect(page.getByRole("grid")).toBeFocused();
  expect(await names(page)).toEqual(["清单.json"]);
});

test("Esc leaves the name as it was", async ({ page }) => {
  await open(page);
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("x");
  await page.keyboard.press("Escape");
  await expect(field(page)).toHaveCount(0);
  await expect(selected(page)).toContainText("图片清单.json");
  await expect(page.getByRole("grid")).toBeFocused();
  expect(await names(page)).toEqual([]);
});

test("a wrong name is told at once, and cannot be confirmed", async ({ page }) => {
  await open(page);
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await field(page).fill("a?.json");
  await expect(page.getByRole("alert")).toContainText("can’t contain");
  await page.keyboard.press("Enter");
  await expect(field(page)).toBeFocused();
  await field(page).fill("封面备选.png");
  await expect(page.getByRole("alert")).toContainText("already");
  // A click elsewhere gives it up, and says so.
  await row(page, "拍摄脚本").click();
  await expect(field(page)).toHaveCount(0);
  await expect(page.getByRole("alert")).toContainText("The name wasn’t changed");
  await expect(row(page, "图片清单.json")).toHaveCount(1);
  expect(await names(page)).toEqual([]);
});

test("another extension is allowed, with a note", async ({ page }) => {
  await open(page);
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await field(page).fill("图片清单.txt");
  await expect(page.getByText("the file might not open")).toBeVisible();
  await row(page, "拍摄脚本").click();
  await expect(row(page, "图片清单.txt")).toHaveCount(1);
  await expect(selected(page)).toHaveCount(1);
  await expect(selected(page)).toContainText("拍摄脚本");
});

test("Tab goes through the items in the order that they had", async ({ page }) => {
  await open(page);
  const files = page.locator("[id^='folder-row-']");
  const at = (index: number) => files.nth(index).getAttribute("id");
  expect(await at(0)).toBeTruthy();
  const before = await page.getByRole("row").evaluateAll((rows) =>
    rows
      .filter(({ id }) => id)
      .sort((a, b) => Number(a.id.split("-")[2]) - Number(b.id.split("-")[2]))
      .map((each) => each.querySelector("[role='gridcell']")?.textContent ?? ""),
  );
  const start = before.findIndex((name) => name.startsWith("图片清单"));
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  // It would be the last one after sorting.
  await field(page).fill("zzz.json");
  await page.keyboard.press("Tab");
  await expect(field(page)).toHaveValue(before[start + 1] ?? "");
  await expect(row(page, "zzz.json")).toHaveCount(1);
  await expect(field(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(field(page)).toHaveValue(before[start + 2] ?? "");
  await page.keyboard.press("Shift+Tab");
  await expect(field(page)).toHaveValue(before[start + 1] ?? "");
  await page.keyboard.press("Escape");
  expect(await names(page)).toEqual(["zzz.json"]);
});

test("the menu leads to the name, with the keyboard in it", async ({ page }) => {
  await open(page);
  await row(page, "图片清单").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Rename", exact: true }).click();
  await expect(field(page)).toBeFocused();
  await page.waitForTimeout(300);
  await expect(field(page)).toBeFocused();
  await page.keyboard.type("清单");
  await page.keyboard.press("Enter");
  await expect(row(page, "清单.json")).toHaveCount(1);
});

test("a new folder asks for its name", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Control+Shift+n");
  await expect(field(page)).toHaveValue("New folder");
  await page.waitForTimeout(200);
  await expect(field(page)).toBeFocused();
  await page.keyboard.type("客户反馈");
  await page.keyboard.press("Enter");
  await expect(selected(page)).toContainText("客户反馈");
});

test("keys for files stay text while a name is typed", async ({ page }) => {
  await open(page);
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await page.keyboard.press("Delete");
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+c");
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Home");
  await expect(field(page)).toBeFocused();
  expect(await started(page)).toEqual([]);
});

test("a failed change gives back the name", async ({ page }) => {
  await open(page, "denied-changes");
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("清单");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog", { name: /administrator/i })).toBeVisible();
  // It is not shown as done while the reader is asked.
  await expect(row(page, "图片清单.json")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(row(page, "图片清单.json").getByText("图片清单")).toBeVisible();
});

test("nothing can be renamed in a read-only folder", async ({ page }) => {
  await open(page, "read-only");
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await page.waitForTimeout(100);
  await expect(field(page)).toHaveCount(0);
});

test("a name confirmed by leaving the folder is given to the item in that folder", async ({
  page,
}) => {
  await open(page);
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("清单");
  await page.keyboard.press("Alt+ArrowUp");
  await expect(field(page)).toHaveCount(0);
  await expect.poll(async () => (await started(page)).length).toBe(1);
  const [operation] = (await started(page)) as unknown as {
    changes: { item: { kind: string; path?: string; listing?: number }; newName: string }[];
  }[];
  const change = operation?.changes[0];
  expect(change?.newName).toBe("清单.json");
  if (change?.item.kind === "path") expect(change.item.path).toBe(`${FOLDER}\\图片清单.json`);
});

test("shortcuts for files do nothing while a name is typed", async ({ page, context }) => {
  await open(page);
  // Other tests of the same browser leave text there, which Shift Insert would paste.
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.evaluate(() => navigator.clipboard.writeText(""));
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Control+c");
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("清单");
  for (const keys of [
    "Control+d",
    "Control+Shift+m",
    "Control+Shift+d",
    "Control+Insert",
    "Control+Shift+c",
    "Control+Shift+n",
    "Control+Shift+v",
    "Shift+Insert",
    "Alt+Enter",
    "F2",
  ]) {
    await page.keyboard.press(keys);
  }
  await page.waitForTimeout(200);
  await expect(field(page)).toHaveValue("清单.json");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(await started(page)).toEqual([]);
  expect(await sentTo(page, "shell.setClipboard")).toHaveLength(1);
  expect(await sentTo(page, "shell.setClipboardText")).toEqual([]);
});

test("a name that is being typed is kept when a new folder arrives", async ({ page }) => {
  await open(page, "slow-operations");
  await page.keyboard.press("Control+Shift+n");
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("清单");
  await expect(row(page, "New folder")).toHaveCount(1);
  await page.waitForTimeout(300);
  await expect(field(page)).toHaveValue("清单.json");
  await expect(field(page)).toBeFocused();
});

test("another name follows the one that is still on its way", async ({ page }) => {
  await open(page, "slow-operations");
  await row(page, "图片清单").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("清单");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("F2");
  await expect(field(page)).toHaveValue("清单.json");
});
