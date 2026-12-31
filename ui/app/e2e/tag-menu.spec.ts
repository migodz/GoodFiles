import { expect, type Page, test } from "@playwright/test";

import { allRead, sentTo } from "./host";

const open = async (page: Page) => {
  await page.goto("/?lang=en&now=2026-12-30T10:20&state=plain");
  await allRead(page);
  await expect(row(page, "画册版式 V3")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name }).first();
const option = (page: Page, name: string) => page.getByRole("option", { name });
const field = (page: Page) => page.getByRole("combobox", { name: "Find or create a tag" });
const entry = (page: Page) => page.getByRole("menuitem", { name: "Tags", exact: true });

test("the menu of a file gives it tags with the number keys and stays open", async ({ page }) => {
  await open(page);
  await row(page, "画册版式 V3").click({ button: "right" });
  await page.keyboard.press("t");
  await expect(entry(page)).toHaveAttribute("data-active", "true");
  await page.keyboard.press("ArrowRight");
  await expect(field(page)).toBeFocused();
  await expect(option(page, "待审核")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("2");
  await expect(option(page, "已定稿")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByText("Added “已定稿” to 1 item")).toBeVisible();
  await page.keyboard.press("1");
  await expect(option(page, "待审核")).toHaveAttribute("aria-checked", "false");
  await expect(field(page)).toHaveValue("");

  // Back to the menu, and then to the list.
  await page.keyboard.press("ArrowLeft");
  await expect(field(page)).toHaveCount(0);
  await expect(entry(page)).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(option(page, "已定稿")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  await expect(entry(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(page.getByRole("grid")).toBeFocused();
});

test("the mouse gets to the tags, and what was done can be undone", async ({ page }) => {
  await open(page);
  await row(page, "画册版式 V3").click({ button: "right" });
  await entry(page).hover();
  await option(page, "印刷").hover();
  await expect(field(page)).toBeFocused();
  await option(page, "印刷").click();
  await expect(option(page, "印刷")).toHaveAttribute("aria-checked", "true");
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByRole("menu")).toHaveCount(0);
  await row(page, "画册版式 V3").click({ button: "right" });
  await entry(page).hover();
  await expect(option(page, "待审核")).toHaveAttribute("aria-checked", "true");
  await expect(option(page, "印刷")).toHaveAttribute("aria-checked", "false");
});

test("a tag that only some items have is given to all of them", async ({ page }) => {
  await open(page);
  await row(page, "画册版式 V3").click();
  await row(page, "拍摄脚本").click({ modifiers: ["Control"] });
  await row(page, "拍摄脚本").click({ button: "right" });
  await entry(page).click();
  await expect(option(page, "待审核")).toHaveAttribute("aria-checked", "mixed");
  await option(page, "待审核").click();
  await expect(option(page, "待审核")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByText("Added “待审核” to 2 items")).toBeVisible();
});

test("a tag is found by the first letters of its reading, however fast Enter follows", async ({
  page,
}) => {
  await open(page);
  await row(page, "画册版式 V3").click({ button: "right" });
  await entry(page).click();
  await field(page).focus();
  await page.keyboard.type("ygd");
  await page.keyboard.press("Enter");
  await expect(option(page, "已归档")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByRole("option")).toHaveCount(3);
});

test("a new tag is created by its name and given at once", async ({ page }) => {
  await open(page);
  await row(page, "画册版式 V3").click({ button: "right" });
  await entry(page).click();
  await field(page).fill("待审核");
  await expect(option(page, "Create tag")).toHaveCount(0);
  await field(page).fill("客户 2");
  await expect(option(page, "Create tag “客户 2”")).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");
  await expect(field(page)).toHaveValue("");
  await expect(option(page, "客户 2")).toHaveAttribute("aria-checked", "true");
  await option(page, "Manage tags").click();
  await expect(page.getByRole("heading", { level: 1, name: "Manage tags" })).toBeVisible();
  await expect(page.getByRole("grid").getByText("客户 2")).toBeVisible();
});

test("in a library, the tag goes to where the file really is", async ({ page }) => {
  const path = encodeURIComponent("::{031E4825-7B94-4DC3-B131-E946B44C8DD5}\\Documents.library-ms");
  await page.goto(`/?page=folder&path=${path}&lang=en&now=2026-12-30T10:20`);
  await allRead(page);
  await page.getByRole("row").filter({ hasText: "拍摄脚本" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Tags" }).click();
  await page.getByRole("option", { name: "印刷" }).click();
  await expect
    .poll(() => sentTo(page, "library.assignTags"))
    .toEqual([expect.objectContaining({ paths: ["C:\\Users\\Public\\拍摄脚本.md"] })]);
});

test("Enter twice in quick succession creates one tag", async ({ page }) => {
  await page.goto(
    `/?page=folder&path=${encodeURIComponent("D:\\工作")}&lang=en&now=2026-12-30T10:20`,
  );
  await allRead(page);
  await page.getByRole("row").filter({ hasText: "拍摄脚本" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Tags" }).click();
  await page.getByRole("combobox").fill("客户确认");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("option", { name: "客户确认" })).toHaveCount(1);
  await expect.poll(() => sentTo(page, "library.setTags")).toHaveLength(1);
});
