import { expect, type Page, test } from "@playwright/test";
import { allRead } from "./host";

const open = async (page: Page, more = "") => {
  await page.goto(`/?page=tags&lang=en&now=2026-12-30T10:20${more}`);
  await allRead(page);
  await expect(page.getByRole("heading", { level: 1, name: "Manage tags" })).toBeVisible();
  if (!more.includes("empty")) await expect(grid(page)).toBeFocused();
};
const grid = (page: Page) => page.getByRole("grid");
const names = (page: Page) => grid(page).locator("[role='row'] strong");
const selected = (page: Page) => page.locator("[role='row'][aria-selected='true']");
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name });
const field = (page: Page) => page.getByRole("region").getByRole("textbox", { name: "Name" });
const dialog = (page: Page) => page.getByRole("dialog");
const ORDER = ["待审核", "已定稿", "印刷", "重要", "参考", "已归档", "待补拍"];

test("the first tag is selected, and the keyboard goes through list, buttons and panel", async ({
  page,
}) => {
  await open(page);
  await expect(names(page)).toHaveText(ORDER);
  await expect(selected(page)).toContainText("待审核");
  await page.keyboard.press("ArrowDown");
  await expect(selected(page)).toContainText("已定稿");
  await expect(field(page)).toHaveValue("已定稿");
  await page.keyboard.press("ArrowRight");
  await expect(grid(page)).toHaveAttribute("aria-activedescendant", "tag-final-sidebar");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("switch", { name: "Show in sidebar" })).not.toBeChecked();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menu")).toBeVisible();
  await expect(page.getByRole("menuitem").first()).toHaveAttribute("data-active", "true");
  await page.keyboard.press("Escape");
  await expect(grid(page)).toBeFocused();
  await page.keyboard.press("End");
  await expect(selected(page)).toContainText("待补拍");
  await expect(page.getByRole("button", { name: "Merge into…" })).toBeDisabled();
});

test("Enter and a double click open the items of a tag", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab", { name: "待审核" })).toBeVisible();
  await page.goBack();
  await open(page);
  await names(page).nth(1).dblclick();
  await expect(page.getByRole("tab", { name: "已定稿" })).toBeVisible();
});

test("a name is checked while it is typed, and saved with Enter or on leaving", async ({
  page,
}) => {
  await open(page);
  await page.keyboard.press("F2");
  await expect(field(page)).toBeFocused();
  await page.keyboard.type("印刷");
  await expect(page.getByText(/“印刷” already exists/)).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(names(page).first()).toHaveText("待审核");
  await page.keyboard.press("Escape");
  await expect(field(page)).toHaveValue("待审核");
  await field(page).fill("");
  await page.getByRole("switch", { name: "Show in sidebar" }).focus();
  await expect(field(page)).toHaveValue("待审核");
  await field(page).fill(" 客户确认 ");
  await page.keyboard.press("Enter");
  await expect(names(page).first()).toHaveText("客户确认");
  await field(page).fill("待确认");
  await page.getByRole("switch", { name: "Show in sidebar" }).focus();
  await expect(names(page).first()).toHaveText("待确认");
});

test("F2 changes the name also from the button whose menu was closed", async ({ page }) => {
  await open(page);
  const rows = page.getByRole("grid").getByRole("row");
  await rows.nth(1).getByRole("button", { name: "More actions" }).click();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await page.keyboard.press("F2");
  await expect(page.getByRole("textbox", { name: "Name" })).toBeFocused();
});

test("other letter cases count as the same name", async ({ page }) => {
  await open(page);
  await field(page).fill("Print");
  await page.keyboard.press("Enter");
  await expect(names(page).first()).toHaveText("Print");
  await names(page).nth(1).click();
  await field(page).fill("PRINT");
  await expect(field(page)).toHaveAttribute("aria-invalid", "true");
  // Leaving by choosing another tag does not save it there.
  await names(page).nth(2).click();
  await expect(names(page)).toHaveText(["Print", ...ORDER.slice(1)]);
});

test("the color changes with the arrow keys", async ({ page }) => {
  await open(page);
  await page.getByRole("radio", { name: "Yellow" }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("radio", { name: "Green" })).toBeFocused();
  await expect(selected(page).locator("[data-color]")).toHaveAttribute("data-color", "green");
});

test("a tag is moved with the keyboard and with the mouse", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Alt+Shift+ArrowDown");
  await expect(names(page)).toHaveText(["已定稿", "待审核", ...ORDER.slice(2)]);
  await expect(grid(page).getByRole("status")).toContainText("2");
  await page.keyboard.press("Alt+Shift+ArrowUp");
  await expect(names(page)).toHaveText(ORDER);

  const handle = await row(page, "待审核").locator("[data-handle]").boundingBox();
  const target = await row(page, "重要").boundingBox();
  if (!handle || !target) throw new Error("not visible");
  const drag = async () => {
    await page.mouse.move(handle.x + 8, handle.y + 30);
    await page.mouse.down();
    await page.mouse.move(handle.x + 8, target.y + target.height - 10, { steps: 5 });
    await expect(page.locator("[data-line]")).toHaveCount(1);
  };
  await drag();
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(names(page)).toHaveText(ORDER);
  await drag();
  await page.mouse.up();
  await expect(names(page)).toHaveText(["已定稿", "印刷", "重要", "待审核", ...ORDER.slice(4)]);
  await expect(page.locator("[data-line]")).toHaveCount(0);
});

test("a tag is deleted without a question and comes back with Undo", async ({ page }) => {
  await open(page);
  await names(page).nth(6).click();
  await page.getByRole("region").getByRole("button", { name: "Delete tag" }).click();
  await expect(names(page)).toHaveText(ORDER.slice(0, 6));
  await expect(selected(page)).toContainText("已归档");
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(names(page)).toHaveText(ORDER);
});

test("a tag is merged into the one found by typing", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Merge into…" }).click();
  await expect(dialog(page).getByRole("radio")).toHaveCount(6);
  await expect(dialog(page).getByRole("radio").first()).toBeFocused();
  await page.keyboard.press("c");
  await page.keyboard.press("k");
  await expect(dialog(page).getByRole("radio", { name: /参考/ })).toBeChecked();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  await expect(names(page)).toHaveText(ORDER.slice(1));
  await expect(selected(page)).toContainText("参考");
  await expect(page.getByRole("button", { name: "Show 56 items" })).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(names(page)).toHaveText(ORDER);
  await expect(selected(page)).toContainText("参考");
  await expect(page.getByRole("button", { name: "Show 41 items" })).toBeVisible();
});

test("a new tag needs a name of its own and is added at the end", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "New tag" }).click();
  const create = dialog(page).getByRole("button", { name: "Create" });
  await expect(dialog(page).getByRole("textbox")).toBeFocused();
  await expect(create).toBeDisabled();
  await page.keyboard.type("重要");
  await expect(create).toBeDisabled();
  await dialog(page).getByRole("textbox").fill("客户确认");
  await dialog(page).getByRole("radio", { name: "Blue" }).click();
  await dialog(page).getByRole("textbox").press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  await expect(names(page)).toHaveText([...ORDER, "客户确认"]);
  await expect(selected(page)).toContainText("客户确认");
  await expect(selected(page)).toContainText("Not used");
  await expect(field(page)).toHaveValue("客户确认");
});

test("a failed change is taken back and reported", async ({ page }) => {
  await open(page, "&state=disk-full");
  await page.getByRole("region").getByRole("button", { name: "Delete tag" }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  await expect(names(page)).toHaveText(ORDER);
});

test("one tag has nothing to be moved to or merged with, and none shows how to begin", async ({
  page,
}) => {
  await open(page, "&state=tags-single");
  await expect(names(page)).toHaveCount(1);
  await expect(page.locator("[data-handle] svg")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Merge into…" })).toBeDisabled();
  await open(page, "&state=tags-empty");
  await expect(grid(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "New tag" })).toHaveCount(1);
});

test("the panel closes and comes back with a press on a row", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Close", exact: true }).last().click();
  await expect(field(page)).toHaveCount(0);
  await names(page).nth(2).click();
  await expect(field(page)).toHaveValue("印刷");
});

test("after saving a name, the keyboard stays in the field", async ({ page }) => {
  await open(page);
  await page.keyboard.press("F2");
  await expect(field(page)).toBeFocused();
  await page.keyboard.type("客户确认");
  await page.keyboard.press("Enter");
  await expect(names(page).first()).toHaveText("客户确认");
  await expect(field(page)).toBeFocused();
});

test("a name that is being typed is not lost when the page closes", async ({ page }) => {
  await open(page);
  await page.keyboard.press("F2");
  await expect(field(page)).toBeFocused();
  await page.keyboard.type("客户确认");
  await page.keyboard.press("Control+t");
  await expect(page.getByRole("tab")).toHaveCount(2);
  await page.keyboard.press("Control+w");
  await expect(names(page).first()).toHaveText("客户确认");
});

test("a merge asked for with letters and Enter takes the tag that was typed", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Merge into…" }).click();
  await expect(dialog(page).getByRole("radio").first()).toBeFocused();
  await page.keyboard.type("dbp");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Merged “待审核” into “待补拍”")).toBeVisible();
});

test("the notice about a deletion waits for the keyboard", async ({ page }) => {
  await page.clock.install({ time: new Date("2026-12-30T10:20") });
  await open(page);
  await page.getByRole("region").getByRole("button", { name: "Delete tag" }).press("Enter");
  await expect(names(page)).toHaveText(ORDER.slice(1));
  // The list has the keyboard again before that.
  await expect(page.locator(":focus")).toHaveCount(1);
  const undo = page.getByRole("button", { name: "Undo" });
  await undo.focus();
  await expect(page.locator(":focus-visible")).toHaveText("Undo");
  await page.clock.runFor(20_000);
  await expect(undo).toBeFocused();
});

test("a double click on the button deletes one tag", async ({ page }) => {
  await open(page);
  await page.getByRole("region").getByRole("button", { name: "Delete tag" }).dblclick();
  await expect(names(page)).toHaveText(ORDER.slice(1));
  await page.waitForTimeout(200);
  await expect(names(page)).toHaveText(ORDER.slice(1));
});
