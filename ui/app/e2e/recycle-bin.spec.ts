import { expect, type Page, test } from "@playwright/test";

const open = async (page: Page, state = "none", more = "") => {
  await page.goto(`/?page=recycleBin&state=${state}&lang=en&now=2026-12-30T10:20${more}`);
  await expect(page.getByRole("grid")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name });
const selected = (page: Page) => page.locator("[role='row'][aria-selected='true']");
const panel = (page: Page) => page.getByRole("region", { name: "Details of the selection" });

test("a single drive is chosen with the arrow keys, and list and totals follow", async ({
  page,
}) => {
  await open(page);
  await expect(page.getByText("23 items, 4.6 GB", { exact: true })).toBeVisible();
  await page.getByRole("radio", { name: /All drives/ }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("radio", { name: /\(C:\)/ })).toBeFocused();
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "8");
  await expect(page.getByText("8 items, 1.2 GB", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Empty for this drive…" })).toBeVisible();
});

test("items are selected with the keyboard, and Esc takes the selection back", async ({ page }) => {
  await open(page);
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(selected(page)).toHaveCount(1);
  await expect(panel(page).getByRole("heading")).toHaveText("画册版式 V1.pdf");
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Shift+ArrowDown");
  await expect(panel(page).getByRole("heading")).toHaveText("3 items selected");
  await expect(page.getByRole("toolbar", { name: "3 selected" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(selected(page)).toHaveCount(0);
  await expect(page.getByRole("toolbar")).toHaveCount(0);
  await page.keyboard.press("Control+a");
  await expect(panel(page).getByRole("heading")).toHaveText("23 items selected");
});

test("a restored item leaves the list and the totals", async ({ page }) => {
  await open(page);
  await row(page, "字体备份.zip").click();
  await panel(page).getByRole("button", { name: "Restore", exact: true }).click();
  await expect(row(page, "字体备份.zip")).toHaveCount(0);
  await expect(page.getByText("22 items, 4 GB", { exact: true })).toBeVisible();
});

test("a click with Ctrl adds an item, and the menu is for all that are selected", async ({
  page,
}) => {
  await open(page);
  await row(page, "IMG_4029.jpg").click();
  await row(page, "拍摄笔记.md").click({ modifiers: ["ControlOrMeta"] });
  await row(page, "拍摄笔记.md").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Restore", exact: true }).click();
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "21");
});

test("what cannot be undone is not started without a question", async ({ page }) => {
  await open(page);
  await row(page, "字体备份.zip").click();
  for (const key of ["Delete", "Control+d", "Shift+Delete"]) await page.keyboard.press(key);
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "23");
});

test("everything of a drive can be restored at once", async ({ page }) => {
  await open(page);
  await page.getByRole("radio", { name: /\(C:\)/ }).click();
  await page.getByRole("button", { name: "Restore all" }).click();
  await expect(page.getByText("The Recycle Bin is empty")).toBeVisible();
  await page.getByRole("radio", { name: /All drives/ }).click();
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "15");
});

test("a heading sorts by its column, and again in the other direction", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Size" }).click();
  const first = page.locator("[aria-rowindex='1']");
  await expect(first).toContainText("试拍_0918.mp4");
  await page.getByRole("button", { name: "Size" }).click();
  await expect(first).toContainText("样张说明.txt");
});

test("many items are all there, and the keyboard reaches the last one", async ({ page }) => {
  await open(page, "none", "&rows=5000");
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "5000");
  await page.keyboard.press("End");
  await expect(page.locator("[aria-rowindex='5000']")).toBeInViewport();
});
