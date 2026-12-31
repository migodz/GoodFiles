import { expect, type Page, test } from "@playwright/test";
import { allRead } from "./host";

const open = async (page: Page, more = "&state=tag") => {
  await page.goto(`/?page=tag&tag=review&lang=en&now=2026-12-30T10:20${more}`);
  await allRead(page);
  await expect(list(page)).toBeFocused();
};
const list = (page: Page) => page.getByRole("listbox", { name: "Items with this tag" });
const item = (page: Page, name: string) => list(page).getByRole("option").filter({ hasText: name });
const selected = (page: Page) => list(page).locator("[role='option'][aria-selected='true']");
const bar = (page: Page) => page.getByRole("toolbar");

test("items are grouped by folder, and the arrow keys go through the picture", async ({ page }) => {
  await open(page);
  await expect(page.getByText("15 items in 7 folders")).toBeVisible();
  await expect(list(page).getByRole("option")).toHaveCount(15);
  await page.keyboard.press("ArrowRight");
  await expect(selected(page)).toContainText("画册版式 V3");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect(selected(page)).toContainText("章节页_湖湾");
  await page.keyboard.press("ArrowDown");
  await expect(selected(page)).toContainText("跨页_田野");
  await page.keyboard.press("Shift+ArrowRight");
  await expect(selected(page)).toHaveCount(2);
  await expect(bar(page)).toContainText("2 selected");
  await page.keyboard.press("Escape");
  await expect(selected(page)).toHaveCount(0);
  await expect(bar(page)).toHaveCount(0);
  await page.keyboard.press("Control+a");
  await expect(selected(page)).toHaveCount(15);
});

test("the tag is removed from what is selected, and Undo gives it back", async ({ page }) => {
  await open(page);
  await item(page, "章节页_林海").click();
  await item(page, "展览海报").click({ modifiers: ["Control"] });
  await bar(page).getByRole("button", { name: "Remove this tag" }).click();
  await expect(list(page).getByRole("option")).toHaveCount(13);
  await expect(page.getByText("13 items in 7 folders")).toBeVisible();
  await expect(page.getByText("Removed “待审核” from 2 items")).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(list(page).getByRole("option")).toHaveCount(15);
});

test("the bar opens the tags of what is selected", async ({ page }) => {
  await open(page);
  await item(page, "章节页_林海").click();
  await bar(page).getByRole("button", { name: "Tags" }).click();
  await expect(page.getByRole("combobox", { name: "Find or create a tag" })).toBeFocused();
  await page.keyboard.press("3");
  await expect(page.getByRole("option", { name: "印刷" })).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  await expect(bar(page).getByRole("button", { name: "Tags" })).toBeFocused();
});

test("folder and location lead to the place of an item", async ({ page }) => {
  await open(page);
  await list(page).getByRole("button", { name: "版式设计" }).click();
  await expect(page.getByRole("tab", { name: "版式设计" })).toBeVisible();
  await page.goBack().catch(() => null);
  await open(page);
  await item(page, "画册版式 V3").click();
  await bar(page).getByRole("button", { name: "Open file location" }).click();
  await expect(page.getByRole("tab", { name: "秋季画册项目" })).toBeVisible();
  const row = page.locator("[role='row'][aria-selected='true']");
  await expect(row).toContainText("画册版式 V3");
});

test("list, order, groups and size are kept for the tag", async ({ page }) => {
  await open(page);
  await list(page).press("Control+-");
  await expect(page.getByRole("slider", { name: "Thumbnail size" })).toHaveValue("1");
  await page.getByRole("button", { name: "List", exact: true }).click();
  await page.getByRole("button", { name: "Sort and group" }).click();
  await page.getByRole("menuitemradio", { name: "None" }).click();
  await page.getByRole("button", { name: "Size", exact: true }).click();
  await expect(list(page).getByRole("option").first()).toContainText("章节页_湖湾");
  await expect(list(page).getByRole("button", { name: "版式设计" })).toHaveCount(0);
  await page.getByRole("button", { name: "Manage tags" }).click();
  await page.getByRole("button", { name: "Show 15 items" }).click();
  await expect(list(page).getByRole("option").first()).toContainText("章节页_湖湾");
});

test("what is not connected stays, and says why it cannot be opened", async ({ page }) => {
  await open(page, "&state=tag-away");
  await expect(page.getByText("3 items are in a disconnected location")).toBeVisible();
  await item(page, "交付样张_01").dblclick();
  await expect(page.getByRole("alert")).toBeVisible();
});

test("a tag without items leads to the other tags", async ({ page }) => {
  await page.goto("/?page=tag&tag=again&lang=en");
  await allRead(page);
  await expect(page.getByText("No items have this tag")).toBeVisible();
  await page.getByRole("button", { name: "Manage tags" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Manage tags" })).toBeVisible();
});

test("a tag that does not exist any more leaves its page", async ({ page }) => {
  await page.goto("/?page=tag&tag=gone&lang=en");
  await allRead(page);
  await expect(page.getByRole("heading", { level: 1, name: "Manage tags" })).toBeVisible();
});

test("only what can be seen of 10,000 items is drawn", async ({ page }) => {
  await open(page, "&state=tag-many");
  await expect(page.getByText("10,000 items", { exact: false })).toBeVisible();
  expect(await list(page).getByRole("option").count()).toBeLessThan(80);
  await page.keyboard.press("End");
  await expect(selected(page)).toBeInViewport();
  expect(await list(page).getByRole("option").count()).toBeLessThan(80);
  await page.keyboard.press("Home");
  await page.keyboard.press("PageDown");
  await expect(selected(page)).toBeInViewport({ ratio: 1 });
});

test("a tag page says when the tags cannot be read, and tries again", async ({ page }) => {
  await page.goto("/?page=tag&tag=review&lang=en&state=tags-failed");
  await allRead(page);
  await expect(page.getByRole("alert")).toBeVisible();
  await page.getByRole("button", { name: "Retry" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "待审核" })).toBeVisible();
});
