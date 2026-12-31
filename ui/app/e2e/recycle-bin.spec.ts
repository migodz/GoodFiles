import { expect, type Page, test } from "@playwright/test";
import { sampleStatus } from "../src/features/operations/sample";
import { allRead, hostSays, sentTo, started } from "./host";

const undoing = sampleStatus({
  task: 900,
  step: "undo",
  operation: { ...sampleStatus().operation, kind: "recycle" },
});
const open = async (page: Page, state = "none", more = "") => {
  await page.goto(`/?page=recycleBin&state=${state}&lang=en&now=2026-12-30T10:20${more}`);
  await allRead(page);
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

test("what is back is named with its folder, and can be seen there", async ({ page }) => {
  await open(page);
  await row(page, "IMG_4029.jpg").click();
  await page.keyboard.press("Shift+ArrowDown");
  await row(page, "字体备份.zip").click();
  await panel(page).getByRole("button", { name: "Restore", exact: true }).click();
  const notice = page.getByRole("log").getByText(/^Restored “字体备份.zip” to “.+”$/);
  await expect(notice).toBeVisible();
  await page.getByRole("button", { name: "Show", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Recycle Bin" })).toHaveCount(0);
});

test("the last item gone, the keyboard stays on the page", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+d");
  await page.getByRole("dialog").getByRole("button", { name: "Delete permanently" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("The Recycle Bin is empty")).toBeVisible();
  await expect(page.getByRole("button", { name: "Sort", exact: true })).toBeFocused();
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

test("a drive never shows the items of another one while its own are read", async ({ page }) => {
  await open(page, "slow-drive");
  await page.getByRole("radio", { name: /\(C:\)/ }).click();
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "8");
  await page.getByRole("radio", { name: /\(D:\)/ }).click();
  await expect(page.getByRole("status").filter({ hasText: "Loading" })).toBeVisible();
  await expect(row(page, "字体备份.zip")).toHaveCount(0);
  await expect(page.getByText("The Recycle Bin is empty")).toHaveCount(0);
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "15");
});

test("a drive that cannot be read says so, and has nothing to select", async ({ page }) => {
  await open(page, "failed-drive");
  await page.getByRole("radio", { name: /\(C:\)/ }).click();
  await page.getByRole("radio", { name: /\(D:\)/ }).click();
  await expect(page.getByRole("alert")).toContainText("read");
  await expect(page.getByRole("grid")).toHaveCount(0);
  await page.getByRole("radio", { name: /\(C:\)/ }).click();
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "8");
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("only the chosen drive is emptied, after a question that names no other", async ({ page }) => {
  await open(page);
  await page.getByRole("radio", { name: /\(C:\)/ }).click();
  await page.getByRole("button", { name: "Empty for this drive…" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("8 items");
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  expect(await started(page)).toEqual([]);
  await dialog.getByRole("button", { name: "Empty Recycle Bin" }).click();
  await expect(page.getByText("15 items", { exact: false }).first()).toBeVisible();
  expect(await started(page)).toEqual([
    { kind: "emptyRecycleBin", scope: { kind: "drive", drive: "C:\\" } },
  ]);
});

test("a bin that is switched off is named before it is emptied with all others", async ({
  page,
}) => {
  await open(page, "off");
  await page.getByRole("button", { name: "Empty Recycle Bin…" }).click();
  await expect(page.getByRole("dialog").getByRole("listitem")).toContainText("(D:)");
});

test("only the selected items are deleted for good, after a question", async ({ page }) => {
  await open(page);
  await row(page, "字体备份.zip").click();
  await page.keyboard.press("Delete");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("字体备份.zip");
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  expect(await started(page)).toEqual([]);
  await page.keyboard.press("Delete");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "22");
  expect(await started(page)).toEqual([
    { kind: "purge", items: [expect.stringMatching(/^C:\\\$Recycle\.Bin\\.*字体备份\.zip$/)] },
  ]);
});

test("an item that was not restored comes back, is named, and can go elsewhere", async ({
  page,
}) => {
  await open(page, "restore-fails");
  await row(page, "字体备份.zip").click();
  await panel(page).getByRole("button", { name: "Restore", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText(
    "Can’t restore “字体备份.zip” because its original folder can’t be recreated.",
  );
  await expect(row(page, "字体备份.zip")).toHaveCount(1);
  await page.getByRole("button", { name: "Choose location…" }).click();
  await expect(row(page, "字体备份.zip")).toHaveCount(0);
  expect((await started(page))[1]).toMatchObject({ kind: "restore", target: expect.any(String) });
  // The first attempt does not stay among the transfers.
  await expect.poll(async () => (await sentTo(page, "ops.skipFailed")).length).toBe(1);
});

test("Enter shows the properties, in which nothing can be changed", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Enter");
  const properties = page.getByRole("dialog", { name: /^Properties/ });
  await expect(properties).toContainText("画册版式 V1.pdf");
  await expect(properties.getByRole("tab")).toHaveText(["General", "Permissions"]);
  const hidden = properties.getByRole("switch", { name: "Hidden" });
  await hidden.click({ force: true });
  await expect(hidden).not.toBeChecked();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Alt+Enter");
  await expect(properties).toContainText("Properties of 2 items");
});

test("while everything is being restored, the bin cannot be emptied", async ({ page }) => {
  await open(page, "long");
  await page.getByRole("button", { name: "Restore all" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Restoring all items" })).toBeVisible();
  for (const name of ["Restore all", "Empty Recycle Bin…"]) {
    await expect(page.getByRole("button", { name })).toHaveAttribute("aria-disabled", "true");
  }
  expect(await started(page)).toHaveLength(1);
});

test("when everything was restored, the bin is empty", async ({ page }) => {
  await open(page, "slow-operations");
  await page.getByRole("button", { name: "Restore all" }).click();
  await expect(page.getByText("The Recycle Bin is empty")).toBeVisible();
  expect(await started(page)).toHaveLength(1);
});

test("nothing is emptied while an item is on its way out of the bin", async ({ page }) => {
  await open(page, "slow-operations");
  const empty = page.getByRole("button", { name: "Empty Recycle Bin…" });
  await row(page, "IMG_4029.jpg").click();
  await page.getByRole("button", { name: "Restore", exact: true }).click();
  await expect(row(page, "IMG_4029.jpg")).toHaveCount(0);
  await expect(empty).toHaveAttribute("aria-disabled", "true");
  await expect(empty).not.toHaveAttribute("aria-disabled", { timeout: 3000 });
  // Undone in another window: a deleted item comes back.
  await hostSays(page, "ops.statusChanged", { ...undoing, state: "running" });
  await expect(empty).toHaveAttribute("aria-disabled", "true");
  await hostSays(page, "ops.statusChanged", { ...undoing, state: "done" });
  await expect(empty).not.toHaveAttribute("aria-disabled");
});

test("nor when that begins while the question is open", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Empty Recycle Bin…" }).click();
  await hostSays(page, "ops.statusChanged", { ...undoing, state: "running" });
  await page.getByRole("dialog").getByRole("button", { name: "Empty Recycle Bin" }).click();
  await expect(page.getByText(/^Items are being restored/)).toBeVisible();
  expect(await started(page)).toEqual([]);
});

test("totals that could not be read can be asked for again", async ({ page }) => {
  await open(page, "bins-failed");
  await expect(page.getByRole("alert")).toContainText("Can’t read the Recycle Bin");
  await page.getByRole("button", { name: "Retry" }).click();
  await expect(page.getByText("23 items, 4.6 GB", { exact: true })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("many selected items are told at once, and their sum a moment later", async ({ page }) => {
  await open(page, "none", "&rows=5000");
  await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "5000");
  await page.keyboard.press("Control+a");
  await expect(panel(page).getByRole("heading")).toHaveText("5,000 items selected");
  await expect(panel(page)).toContainText("Total size");
  await expect(panel(page)).toContainText(/[TG]B/);
});

test("the first and the last date are both told in full", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page);
  await row(page, "旧版样张").click();
  await row(page, "IMG_4029.jpg").click({ modifiers: ["Control"] });
  const range = panel(page).getByText(/^Dec\s29,\s2026/);
  await expect(range).toHaveText(/Dec\s30,\s2026$/);
  const cut = await range.evaluate((each) => each.scrollWidth > each.clientWidth);
  expect(cut).toBe(false);
  const [text, around] = [await range.boundingBox(), await panel(page).boundingBox()];
  expect((text?.x ?? 0) + (text?.width ?? 0)).toBeLessThan(
    (around?.x ?? 0) + (around?.width ?? 0) - 16,
  );
});

test("a button that has no room in the panel is in its menu", async ({ page }) => {
  const forGood = panel(page).getByRole("button", { name: "Delete permanently" });
  await page.setViewportSize({ width: 1440, height: 900 });
  await open(page);
  await row(page, "旧版样张").click();
  await expect(forGood).toBeVisible();
  await page.setViewportSize({ width: 1280, height: 900 });
  await expect(panel(page).getByRole("button", { name: "Restore to…" })).toBeVisible();
  await expect(forGood).toBeHidden();
  await panel(page).getByRole("button", { name: "More actions" }).click();
  await expect(page.getByRole("menuitem", { name: "Delete permanently" })).toBeVisible();
});

test("more types than there is room for are cut with an ellipsis, and told in full", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page);
  await page.getByRole("grid").focus();
  await page.keyboard.press("Control+a");
  const types = panel(page).getByText(/^PDF|^Folder/);
  await expect(types).toHaveCSS("text-overflow", "ellipsis");
  const isCut = () => types.evaluate((each) => each.scrollWidth > each.clientWidth);
  expect(await isCut()).toBe(true);
  await types.hover();
  const told = page.locator("[popover][aria-hidden='true']");
  await expect(told).toHaveText((await types.textContent()) ?? "");
});

test("a date that is too long for its line goes on in the next one", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page);
  await row(page, "展览场地平面图_旧.pdf").click();
  const date = panel(page).getByText(/^Dec\s14,\s2026,/);
  await expect(date).toHaveText(/\s(AM|PM)$/);
  expect(await date.evaluate((each) => each.scrollWidth > each.clientWidth)).toBe(false);
});
