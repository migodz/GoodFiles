import { expect, type Page, test } from "@playwright/test";
import { allRead } from "./host";

const FOLDER = "D:\\工作\\秋季画册项目";
const openFolder = async (page: Page, state = "") => {
  const query = `page=folder&path=${encodeURIComponent(FOLDER)}&state=${state}`;
  await page.goto(`/?lang=en&now=2026-12-30T10:20&${query}`);
  await allRead(page);
  await expect(page.getByRole("grid")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name });
const dialog = (page: Page) => page.getByRole("dialog");
const button = (page: Page, name: string) =>
  dialog(page).getByRole("button", { name, exact: true });
const says = (page: Page, text: string) => expect(page.getByText(text)).toBeVisible();

test("what was recycled is named, and the notice takes it back", async ({ page }) => {
  await openFolder(page);
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Delete");
  await says(page, "Moved “拍摄脚本.md” to the Recycle Bin");
  await page.getByRole("button", { name: "Undo", exact: true }).click();
  await says(page, "Restored 1 item from the Recycle Bin");
  // Nothing is left to undo, but it can be done again.
  await page.keyboard.press("Control+z");
  await says(page, "Nothing to undo");
  await page.keyboard.press("Control+y");
  await says(page, "Moved 1 item to the Recycle Bin again");
});

test("undoing with the keyboard says what is there again", async ({ page }) => {
  await openFolder(page);
  await page.getByRole("grid").focus();
  await page.keyboard.press("Control+Shift+n");
  await says(page, "Created folder “New folder”");
  await page.getByRole("grid").focus();
  await page.keyboard.press("Control+z");
  await says(page, "Undid creation of “New folder”");
});

test("a deletion for good offers no undo", async ({ page }) => {
  await openFolder(page);
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Shift+Delete");
  await button(page, "Delete permanently").click();
  await says(page, "Permanently deleted 1 item");
  await expect(page.getByRole("button", { name: "Undo", exact: true })).toHaveCount(0);
});

test("an undo that is not possible says why", async ({ page }) => {
  await openFolder(page, "undo-fails");
  await page.getByRole("grid").focus();
  await page.keyboard.press("Control+z");
  await says(page, "Can’t undo. The items were changed, moved or deleted.");
});

test("recycling asks first when the settings say so, until told not to", async ({ page }) => {
  await openFolder(page, "confirm-recycle");
  await expect(dialog(page)).toContainText("Move 3 items to the Recycle Bin?");
  await expect(button(page, "Move to Recycle Bin")).toBeFocused();
  // Without a yes, the answer about the next time does not count either.
  await dialog(page).getByRole("checkbox").click();
  await button(page, "Cancel").click();
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.locator("[role='row'][aria-selected='true']")).toHaveCount(3);
  await page.keyboard.press("Delete");
  await expect(button(page, "Move to Recycle Bin")).toBeFocused();
  await dialog(page).getByRole("checkbox").click();
  await button(page, "Move to Recycle Bin").click();
  await says(page, "Moved 3 items to the Recycle Bin");
  await row(page, "印刷素材").click();
  await page.keyboard.press("Delete");
  // One notice for both, because they follow each other.
  await says(page, "Moved 4 items to the Recycle Bin");
  await expect(dialog(page)).toHaveCount(0);
});

const transfers = async (page: Page) => {
  await page.goto("/?lang=en&now=2026-12-30T10:20&page=transfers");
  await allRead(page);
  await expect(page.getByRole("button", { name: "Pause all" })).toBeVisible();
};

test("a transfer goes on until its cancelling is confirmed", async ({ page }) => {
  await transfers(page);
  const tasks = page.getByRole("button", { name: "Cancel", exact: true });
  const count = await tasks.count();
  await tasks.first().click();
  await expect(dialog(page)).toContainText("Cancel this transfer?");
  await expect(button(page, "Continue transfer")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  await expect(tasks).toHaveCount(count);
  await tasks.first().click();
  await button(page, "Cancel transfer").click();
  await expect(tasks).toHaveCount(count - 1);
});

test("all transfers are cancelled from the menu of one", async ({ page }) => {
  await transfers(page);
  const tasks = page.getByRole("button", { name: "Cancel", exact: true });
  const count = await tasks.count();
  await page.getByRole("heading", { name: "花絮原片" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Cancel all" }).click();
  await expect(dialog(page)).toContainText(`${count} transfers will stop.`);
  await button(page, "Cancel all").click();
  await expect(tasks).toHaveCount(0);
});
