import { expect, type Page, test } from "@playwright/test";
import { allRead } from "./host";

const open = async (page: Page, more = "") => {
  const folder = encodeURIComponent("D:\\工作\\秋季画册项目");
  await page.goto(`/?page=folder&path=${folder}&lang=en&now=2026-12-30T10:20${more}`);
  await allRead(page);
  await expect(page.getByRole("grid")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name });
const selected = (page: Page) => page.locator("[role='row'][aria-selected='true']");
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });

test("the menu selects the item under the pointer, and keeps a selection it belongs to", async ({
  page,
}) => {
  await open(page);
  await row(page, "封面设计").click();
  await row(page, "封面备选").click({ modifiers: ["ControlOrMeta"] });
  await row(page, "封面设计").click({ button: "right" });
  await expect(selected(page)).toHaveCount(2);
  await expect(item(page, "Batch rename…")).toBeVisible();
  await page.keyboard.press("Escape");
  await row(page, "拍摄脚本").click({ button: "right" });
  await expect(selected(page)).toHaveCount(1);
  await expect(item(page, "Batch rename…")).toHaveCount(0);
});

test("the menu does not wait for other apps, and nothing moves when they answer", async ({
  page,
}) => {
  await open(page, "&state=slow-apps");
  await row(page, "画册版式 V3").click({ button: "right" });
  const others = item(page, "Other apps");
  await others.hover();
  await expect(item(page, "Loading")).toBeVisible();
  const before = await others.boundingBox();
  await expect(item(page, "上传到网盘")).toBeVisible();
  expect(await others.boundingBox()).toEqual(before);
});

test("the menu key opens the menu at the current item, with the keyboard in it", async ({
  page,
}) => {
  await open(page);
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("ContextMenu");
  await expect(page.getByRole("menu").first()).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(page.getByRole("grid")).toBeFocused();
});

test("a new folder gets a free name, is selected, and can be made again", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Control+Shift+n");
  await expect(selected(page)).toContainText("New folder");
  // Its name is asked for, and this key would not be meant for files then.
  await page.keyboard.press("Enter");
  await page.keyboard.press("Control+Shift+n");
  await expect(selected(page)).toContainText("New folder (2)");
  await page.getByRole("button", { name: "New", exact: true }).click();
  await item(page, "Markdown document").click();
  await expect(selected(page)).toContainText("New Markdown document");
});

test("selected items go into a new folder together", async ({ page }) => {
  await open(page);
  await row(page, "封面设计").click();
  await row(page, "封面备选").click({ modifiers: ["ControlOrMeta"] });
  await row(page, "封面设计").click({ button: "right" });
  await item(page, "New folder with selection").click();
  await expect(row(page, "封面设计")).toHaveCount(0);
  await expect(selected(page)).toHaveCount(1);
  await expect(selected(page)).toContainText("New folder");
});

test("Delete moves to the recycle bin, and does nothing without a selection", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Delete");
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "16");
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Delete");
  await expect(row(page, "拍摄脚本")).toHaveCount(0);
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "15");
});

test("Shift and Delete delete nothing without a question", async ({ page }) => {
  await open(page);
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Shift+Delete");
  await expect(row(page, "拍摄脚本")).toHaveCount(1);
});

test("copied items are pasted and then selected", async ({ page }) => {
  await open(page);
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("Control+v");
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "16");
  await row(page, "封面设计").click();
  await page.keyboard.press("Control+c");
  await page.keyboard.press("Control+v");
  await expect(selected(page)).toContainText("项目 1");
});

test("F2 with several items leads to the batch rename", async ({ page }) => {
  await open(page);
  await row(page, "封面设计").click();
  await row(page, "封面备选").click({ modifiers: ["ControlOrMeta"] });
  await page.keyboard.press("F2");
  await expect(page.getByRole("heading", { name: "Batch rename", level: 1 })).toBeVisible();
  await expect(page.getByRole("option")).toHaveCount(2);
});

test("an archive offers to be unpacked, and an empty place what belongs to the folder", async ({
  page,
}) => {
  await open(page);
  await row(page, "印刷素材").click({ button: "right" });
  await expect(item(page, "Extract here")).toBeVisible();
  await expect(item(page, "Compress to ZIP file")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await page.getByRole("heading", { level: 1 }).click({ button: "right" });
  await expect(item(page, "Paste")).toHaveAttribute("aria-disabled", "true");
  await expect(item(page, "Refresh")).toBeVisible();
  await expect(item(page, "Delete")).toHaveCount(0);
});

test("types of installed apps can be made, the well-known ones first", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "New", exact: true }).click();
  await expect(item(page, "Word document")).toBeVisible();
  const names = await page.getByRole("menuitem").allInnerTexts();
  const order = ["Markdown document", "Word document", "Excel workbook", "PowerPoint presentation"];
  expect(names.slice(2, 6)).toEqual(order);
  await item(page, "Word document").click();
  await expect(selected(page)).toContainText("New Word document.docx");
});

test("the menu of the empty space turns the selection round", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1400 });
  await open(page);
  const all = page.locator("[role='row'][aria-selected]");
  const count = await all.count();
  await row(page, "封面设计").click();
  await row(page, "封面设计").click({ modifiers: ["ControlOrMeta"] });
  await expect(selected(page)).toHaveCount(0);
  await page.mouse.click(700, 1250, { button: "right" });
  await item(page, "Invert selection").click();
  await expect(selected(page)).toHaveCount(count);
});
