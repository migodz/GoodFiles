// What must not go wrong when several things happen at the same time.
import { expect, type Page, test } from "@playwright/test";
import { allRead, sentTo, started } from "./host";

const FOLDER = "D:\\工作\\秋季画册项目";
const openFolder = async (page: Page, state = "") => {
  const query = `page=folder&path=${encodeURIComponent(FOLDER)}&state=${state}`;
  await page.goto(`/?lang=en&now=2026-12-30T10:20&${query}`);
  await allRead(page);
  await expect(page.getByRole("grid")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name });
const selected = (page: Page) => page.locator("[role='row'][aria-selected='true']");
const dialog = (page: Page) => page.getByRole("dialog");
const button = (page: Page, name: string) =>
  dialog(page).getByRole("button", { name, exact: true });
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });
const copyAndPaste = async (page: Page) => {
  await row(page, "图片清单").click();
  await page.keyboard.press("Control+c");
  await page.keyboard.press("Control+v");
};

test("what is pasted does not take the selection from what was chosen meanwhile", async ({
  page,
}) => {
  await openFolder(page, "slow-operations");
  await copyAndPaste(page);
  await row(page, "拍摄脚本").click();
  await expect(row(page, "项目 1")).toHaveCount(1);
  await page.waitForTimeout(200);
  await expect(selected(page)).toHaveCount(1);
  await expect(selected(page)).toContainText("拍摄脚本");
});

test("a menu keeps what it was opened for", async ({ page }) => {
  await openFolder(page, "slow-operations");
  await copyAndPaste(page);
  await row(page, "图片清单").click({ button: "right" });
  await expect(row(page, "项目 1")).toHaveCount(1);
  await item(page, "Delete").click();
  await expect(page.getByText("Moved “图片清单.json” to the Recycle Bin")).toBeVisible();
  await expect(row(page, "项目 1")).toHaveCount(1);
});

test("a key that is held down creates or deletes once", async ({ page }) => {
  await openFolder(page);
  await page.getByRole("grid").focus();
  await page.keyboard.down("Control");
  await page.keyboard.down("Shift");
  for (let i = 0; i < 4; i++) await page.keyboard.down("N");
  await page.keyboard.up("N");
  await page.keyboard.up("Shift");
  await page.keyboard.up("Control");
  await expect(row(page, "New folder")).toHaveCount(1);
  await page.waitForTimeout(200);
  expect(await started(page)).toHaveLength(1);
});

test("Delete twice in quick succession deletes once", async ({ page }) => {
  await openFolder(page, "slow-operations");
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Delete");
  await page.keyboard.press("Delete");
  await expect(page.getByText("Moved “拍摄脚本.md” to the Recycle Bin")).toBeVisible();
  expect(await started(page)).toHaveLength(1);
});

test("Delete works in the page and not in the bars around it", async ({ page }) => {
  await openFolder(page);
  await row(page, "拍摄脚本").click();
  await page.getByRole("button", { name: "工作" }).first().focus();
  await page.keyboard.press("Delete");
  await page.waitForTimeout(200);
  expect(await started(page)).toHaveLength(0);
});

test("missing rights do not take the place of a question", async ({ page }) => {
  await openFolder(page, "denied-paste");
  await copyAndPaste(page);
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Shift+Delete");
  await expect(button(page, "Cancel")).toBeFocused();
  await expect(page.getByRole("alert")).toContainText("administrator", { timeout: 4000 });
  await expect(dialog(page)).toContainText("Permanently delete “拍摄脚本.md”?");
  await expect(button(page, "Cancel")).toBeFocused();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Retry as administrator" }).click();
  await expect.poll(() => sentTo(page, "ops.retryElevated")).toHaveLength(1);
});

test("in a read-only folder, nothing can be pasted into a folder either", async ({ page }) => {
  await openFolder(page, "read-only");
  await row(page, "图片清单").click();
  await page.keyboard.press("Control+c");
  await row(page, "版式设计").click({ button: "right" });
  await expect(item(page, "Paste")).toHaveAttribute("aria-disabled", "true");
});

test("copies are compared when the settings say so", async ({ page }) => {
  await openFolder(page, "verify-copies");
  await row(page, "图片清单").click();
  await page.waitForTimeout(300);
  await copyAndPaste(page);
  await expect
    .poll(() => started(page))
    .toEqual([expect.objectContaining({ options: { verify: true, onConflict: null } })]);
});

test("each answer about a taken name goes to the host as it was given", async ({ page }) => {
  await openFolder(page, "conflicts");
  await copyAndPaste(page);
  await expect(dialog(page)).toContainText("(1 of 3)");
  await dialog(page).getByRole("checkbox").click();
  await page.keyboard.press("3");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("(2 of 3)");
  await page.keyboard.press("1");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("(3 of 3)");
  await page.keyboard.press("4");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  const answers = await sentTo(page, "ops.resolve");
  const one = (conflict: number, resolution: string) =>
    expect.objectContaining({ decisions: [{ conflict, resolution }], rest: null });
  expect(answers).toEqual([one(1, "skip"), one(2, "replace"), one(3, "keepNewer")]);
});

test("one answer for all others is sent as such", async ({ page }) => {
  await openFolder(page, "conflicts");
  await copyAndPaste(page);
  await expect(dialog(page)).toContainText("(1 of 3)");
  await page.keyboard.press("3");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  expect(await sentTo(page, "ops.resolve")).toEqual([
    expect.objectContaining({ decisions: [{ conflict: 1, resolution: "skip" }], rest: "skip" }),
  ]);
});

test("a file is not offered to replace a folder that would be gone for good", async ({ page }) => {
  await openFolder(page, "conflicts-mixed-for-good");
  await copyAndPaste(page);
  await expect(dialog(page)).toContainText("folder with this name");
  await expect(dialog(page).getByRole("radio")).toHaveCount(2);
  await expect(dialog(page).getByText("Replace")).toHaveCount(0);
});

test("taken names that are found late are told with a way to answer", async ({ page }) => {
  await openFolder(page, "conflicts-late");
  await copyAndPaste(page);
  await expect(page.getByRole("alert")).toContainText("3");
  await expect(dialog(page)).toHaveCount(0);
  await page.getByRole("button", { name: "Review" }).click();
  await page.keyboard.press("1");
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  expect(await sentTo(page, "ops.cancel")).toHaveLength(0);
});

test("what is pasted leaves the selection alone in a folder that was opened meanwhile", async ({
  page,
}) => {
  await openFolder(page, "slow-operations");
  await copyAndPaste(page);
  await page.keyboard.press("Home");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab", { name: "版式设计" })).toBeVisible();
  await page.waitForTimeout(1200);
  await expect(selected(page)).toHaveCount(0);
});

test("the menu of Windows acts on what it was opened for", async ({ page }) => {
  await openFolder(page, "system-delete");
  await row(page, "图片清单").click();
  await page.keyboard.press("Shift+F10");
  await row(page, "拍摄脚本").click();
  await expect(page.getByText("Moved “图片清单.json” to the Recycle Bin")).toBeVisible();
  await expect(row(page, "拍摄脚本")).toHaveCount(1);
});

test("the menu of Windows does nothing in another folder", async ({ page }) => {
  await openFolder(page, "system-delete");
  await row(page, "图片清单").click();
  await page.keyboard.press("Shift+F10");
  await page.keyboard.press("Alt+ArrowUp");
  await expect(page.getByRole("tab", { name: "工作", exact: true })).toBeVisible();
  await page.waitForTimeout(1000);
  expect(await started(page)).toEqual([]);
});

test("the menu of Windows renames one item in its place", async ({ page }) => {
  await openFolder(page, "system-rename");
  await row(page, "图片清单").click();
  await page.keyboard.press("Shift+F10");
  await expect(page.getByRole("textbox", { name: /^New name of .*图片清单.json/ })).toBeFocused();
});

for (const [state, told] of [
  ["conflicts-slow", /already/],
  ["denied-paste", /administrator/],
] as const) {
  test(`no question opens under the hands of someone who types: ${state}`, async ({ page }) => {
    await openFolder(page, state);
    await copyAndPaste(page);
    await row(page, "拍摄脚本").click();
    await page.keyboard.press("F2");
    await page.keyboard.type("脚");
    await expect(page.getByRole("alert")).toContainText(told, { timeout: 4000 });
    await page.keyboard.type("本 2");
    await expect(dialog(page)).toHaveCount(0);
    await expect(page.getByRole("textbox", { name: /^New name of/ })).toHaveValue("脚本 2.md");
  });
}

test("a question that was not asked is there to be answered later", async ({ page }) => {
  await openFolder(page, "conflicts-slow");
  await copyAndPaste(page);
  await row(page, "拍摄脚本").click();
  await page.getByRole("button", { name: "Review" }).click();
  await expect(dialog(page)).toContainText("(1 of 3)");
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  expect(await sentTo(page, "ops.cancel")).toEqual([]);
});

const cutAndPaste = async (page: Page, times = 1) => {
  await row(page, "图片清单").click();
  await page.keyboard.press("Control+x");
  for (let i = 0; i < times; i++) await page.keyboard.press("Control+v");
};

test("what was cut is moved once, however often it is pasted meanwhile", async ({ page }) => {
  await openFolder(page, "slow-operations");
  // Pretends that the items come from elsewhere: here they lie in the folder above.
  await cutAndPaste(page, 2);
  await expect.poll(() => sentTo(page, "shell.finishPaste")).toHaveLength(1);
  expect(await started(page)).toHaveLength(1);
});

test("the clipboard keeps what was cut when something was skipped", async ({ page }) => {
  await openFolder(page, "conflicts");
  await cutAndPaste(page);
  await expect(dialog(page)).toContainText("(1 of 3)");
  await page.keyboard.press("3");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByText("Skipped 3 items. Nothing was changed")).toBeVisible();
  expect(await sentTo(page, "shell.finishPaste")).toEqual([]);
});

test("the clipboard keeps what was cut when the move fails", async ({ page }) => {
  await openFolder(page, "denied-paste");
  await cutAndPaste(page);
  await expect(dialog(page)).toContainText("administrator", { timeout: 4000 });
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  expect(await sentTo(page, "shell.finishPaste")).toEqual([]);
});

test("a notice undoes its own operation, not another one like it", async ({ page }) => {
  await openFolder(page);
  await copyAndPaste(page);
  const undo = page.getByRole("button", { name: "Undo" });
  await expect(undo).toBeVisible();
  await undo.click();
  await expect.poll(() => sentTo(page, "ops.undoEntry")).toHaveLength(1);
  const [first] = await sentTo(page, "ops.undoEntry");
  await page.keyboard.press("Control+v");
  await expect.poll(() => started(page)).toHaveLength(2);
  await expect(undo).toBeVisible();
  await undo.click();
  await expect.poll(() => sentTo(page, "ops.undoEntry")).toHaveLength(2);
  const [, second] = await sentTo(page, "ops.undoEntry");
  expect(second).not.toEqual(first);
});

test("what was cut is not moved twice, which is said", async ({ page }) => {
  await openFolder(page, "conflicts-slow");
  await row(page, "图片清单").click();
  await page.keyboard.press("Control+x");
  await row(page, "归档").first().click({ button: "right" });
  await item(page, "Paste").click();
  await expect.poll(async () => (await started(page)).length).toBe(1);
  await row(page, "归档").first().click({ button: "right" });
  await item(page, "Paste").click();
  await expect(page.getByText(/^The items you cut are still being moved/)).toBeVisible();
  expect(await started(page)).toHaveLength(1);
});

test("the total before deleting says when folders could not be read", async ({ page }) => {
  await openFolder(page, "unreadable");
  await row(page, "版式设计").click();
  await page.keyboard.press("Shift+Delete");
  const totals = dialog(page).getByText("At least 96.4 MB");
  await expect(totals).toHaveCount(2);
  await totals.first().hover();
  await expect(page.locator("[popover][aria-hidden='true']")).toHaveText(
    "2 subfolders couldn’t be read and aren’t included.",
  );
});
