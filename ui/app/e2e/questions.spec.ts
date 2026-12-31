import { expect, type Page, test } from "@playwright/test";
import { allRead, sentTo } from "./host";

const FOLDER = "D:\\工作\\秋季画册项目";
const NETWORK = "\\\\nas\\studio\\画册备份";
const open = async (page: Page, query: string) => {
  await page.goto(`/?lang=en&now=2026-12-30T10:20&${query}`);
  await allRead(page);
};
const openFolder = async (page: Page, state = "", path = FOLDER) => {
  await open(page, `page=folder&path=${encodeURIComponent(path)}&state=${state}`);
  await expect(page.getByRole("grid")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name });
const dialog = (page: Page) => page.getByRole("dialog");
const button = (page: Page, name: string) =>
  dialog(page).getByRole("button", { name, exact: true });
const option = (page: Page, name: string) =>
  page.getByRole("radio", { name: new RegExp(`^${name}`) });

test("nothing is deleted for good by Enter, Esc or a press beside the question", async ({
  page,
}) => {
  await openFolder(page);
  for (const answer of ["Enter", "Escape", "outside"]) {
    await row(page, "拍摄脚本").click();
    await page.keyboard.press("Shift+Delete");
    await expect(dialog(page)).toContainText("Permanently delete “拍摄脚本.md”?");
    await expect(button(page, "Cancel")).toBeFocused();
    if (answer === "outside") {
      await page.mouse.click(20, 400);
      await expect(dialog(page)).toBeVisible();
      await button(page, "Cancel").click();
    } else await page.keyboard.press(answer);
    await expect(dialog(page)).toHaveCount(0);
    await expect(page.getByRole("grid")).toBeFocused();
    await expect(row(page, "拍摄脚本")).toHaveCount(1);
  }
});

test("a confirmed deletion removes exactly what was selected", async ({ page }) => {
  await openFolder(page);
  await row(page, "拍摄脚本").click();
  await row(page, "封面备选").click({ modifiers: ["ControlOrMeta"] });
  await page.keyboard.press("Shift+Delete");
  await expect(dialog(page)).toContainText("Permanently delete 2 items?");
  await page.keyboard.press("ArrowRight");
  await expect(button(page, "Delete permanently")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(row(page, "拍摄脚本")).toHaveCount(0);
  await expect(row(page, "封面备选")).toHaveCount(0);
  await expect(row(page, "封面设计")).toHaveCount(1);
});

test("where there is no recycle bin, Delete asks as well and says why", async ({ page }) => {
  await openFolder(page, "", NETWORK);
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Delete");
  await expect(dialog(page)).toContainText("“画册备份” is a network location.");
  await page.keyboard.press("Escape");
  await expect(row(page, "拍摄脚本")).toHaveCount(1);
});

test("what the recycle bin refuses is not deleted without a question", async ({ page }) => {
  await openFolder(page, "too-large");
  await row(page, "画册版式 V3").click();
  await page.keyboard.press("Delete");
  await expect(dialog(page)).toContainText("too large for the Recycle Bin");
  await expect(row(page, "画册版式 V3")).toHaveCount(1);
  await button(page, "Delete permanently").click();
  await expect(row(page, "画册版式 V3")).toHaveCount(0);
});

test("the recycle bin is emptied for the chosen drive only", async ({ page }) => {
  await open(page, "page=recycleBin&state=chosen");
  await expect(page.getByText("23 items").first()).toBeVisible();
  await page.getByRole("radio", { name: /Windows/ }).click();
  await page.getByRole("button", { name: "Empty for this drive…" }).click();
  await expect(dialog(page)).toContainText("8 items");
  await button(page, "Empty Recycle Bin").click();
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByText("15 items").first()).toBeVisible();
});

test("selected items of the recycle bin are deleted after a question", async ({ page }) => {
  await open(page, "page=recycleBin&state=selection");
  await expect(page.locator("[role='row'][aria-selected='true']")).toHaveCount(3);
  await page.getByRole("grid").focus();
  await page.keyboard.press("Delete");
  await expect(dialog(page)).toContainText("Permanently delete 3 items?");
  await button(page, "Delete permanently").click();
  await expect(row(page, "合同草稿")).toHaveCount(0);
});

test("same names are asked about before a copy begins, with the safe choice first", async ({
  page,
}) => {
  await openFolder(page, "conflicts");
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Control+c");
  await page.keyboard.press("Control+v");
  await expect(dialog(page)).toContainText("(1 of 3)");
  await expect(option(page, "Keep both files")).toBeFocused();
  await expect(option(page, "Keep both files")).toBeChecked();
  await dialog(page).getByRole("checkbox").click();
  await page.keyboard.press("1");
  await expect(option(page, "Replace the existing file")).toBeChecked();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("(2 of 3)");
  await expect(option(page, "Keep both files")).toBeChecked();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("(3 of 3)");
  await expect(dialog(page).getByRole("checkbox")).toHaveCount(0);
  await page.keyboard.press("3");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByRole("grid")).toBeFocused();
});

test("every choice is in sight in a low window", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page, "page=transfers&state=conflict");
  await expect(option(page, "Keep both files")).toBeFocused();
  // The measures of the design for this size.
  await expect.poll(() => dialog(page).boundingBox()).toMatchObject({ x: 300, y: 33, height: 654 });
  await expect(dialog(page).getByText("Replace if the existing file is older")).toBeInViewport({
    ratio: 1,
  });
});

test("one answer can stand for all other files", async ({ page }) => {
  await open(page, "page=transfers&state=conflict");
  await expect(dialog(page)).toContainText("(1 of 3)");
  await page.keyboard.press("ArrowDown");
  await expect(option(page, "Skip")).toBeChecked();
  await button(page, "Continue").click();
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Review" })).toHaveCount(0);
});

const GONE = "The existing file will be permanently deleted and can’t be restored";
const pasteScript = async (page: Page, state: string) => {
  await openFolder(page, state);
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Control+c");
  await page.keyboard.press("Control+v");
  await expect(dialog(page)).toContainText("(1 of 3)");
};

test("a file that would be gone for good is only replaced after that was said", async ({
  page,
}) => {
  await pasteScript(page, "conflicts-for-good");
  await expect(dialog(page).getByText(GONE)).toBeVisible();
  await expect(option(page, "Keep both files")).toBeChecked();
  const rest = dialog(page).getByRole("checkbox");
  await expect(rest).toBeChecked();
  await page.keyboard.press("1");
  // All others are another decision.
  await expect(rest).not.toBeChecked();
  await expect(dialog(page).getByText("Do this for all other files, even in")).toBeVisible();
  await dialog(page).evaluate((shown) =>
    Promise.all(shown.getAnimations().map((each) => each.finished)),
  );
  const before = await dialog(page).boundingBox();
  await rest.click();
  await expect(dialog(page).getByText("are permanently deleted")).toBeVisible();
  expect(await dialog(page).boundingBox()).toEqual(before);
  await button(page, "Continue").click();
  await expect(dialog(page)).toHaveCount(0);
  expect(await sentTo(page, "ops.resolve")).toMatchObject([
    { rest: "replace", replaceForGood: true },
  ]);
});

test("Enter deletes a file for good only on the button itself", async ({ page }) => {
  await pasteScript(page, "conflicts-for-good");
  await page.keyboard.press("4");
  await page.keyboard.press("Enter");
  await dialog(page).getByRole("checkbox").focus();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("(1 of 3)");
  expect(await sentTo(page, "ops.resolve")).toEqual([]);
  await button(page, "Continue").focus();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("(2 of 3)");
  // As it was left, which was not for all others.
  await expect(option(page, "Keep both files")).toBeFocused();
  await expect(dialog(page).getByRole("checkbox")).not.toBeChecked();
});

test("agreeing for all others is forgotten with another choice", async ({ page }) => {
  await pasteScript(page, "conflicts-for-good");
  const rest = dialog(page).getByRole("checkbox");
  await page.keyboard.press("1");
  await rest.click();
  await page.keyboard.press("3");
  await expect(rest).toBeChecked();
  await expect(dialog(page).getByText("for the other 2 files")).toBeVisible();
  await page.keyboard.press("1");
  await expect(rest).not.toBeChecked();
});

test("each key stands for the same choice, whatever is offered", async ({ page }) => {
  await pasteScript(page, "conflicts-mixed-for-good");
  await expect(option(page, "Replace the existing folder")).toHaveCount(0);
  await page.keyboard.press("1");
  await page.keyboard.press("4");
  await expect(option(page, "Keep both items")).toBeChecked();
  await page.keyboard.press("3");
  await expect(option(page, "Skip")).toBeFocused();
  await page.keyboard.press("2");
  await expect(option(page, "Keep both items")).toBeFocused();
});

test("a folder in the way can be replaced while the recycle bin takes it", async ({ page }) => {
  await pasteScript(page, "conflicts-mixed");
  await page.keyboard.press("1");
  await expect(option(page, "Replace the existing folder")).toBeChecked();
  await expect(dialog(page).getByText("will go to the Recycle Bin")).toBeVisible();
});

test("the choices are in sight and the buttons stay in the lowest window", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 480 });
  await open(page, "page=transfers&state=conflict");
  await expect(option(page, "Keep both files")).toBeFocused();
  await expect(dialog(page).getByText("Name the new file")).toBeInViewport({ ratio: 1 });
  await expect(button(page, "Continue")).toBeInViewport({ ratio: 1 });
  await expect(dialog(page).getByRole("heading").first()).toBeInViewport({ ratio: 1 });
  await expect(dialog(page).locator("canvas:visible, img:visible")).toHaveCount(0);
});

test("an answer for all others does not delete one for good unasked", async ({ page }) => {
  await pasteScript(page, "conflicts-for-good-late");
  await expect(dialog(page).getByText(GONE)).toHaveCount(0);
  await page.keyboard.press("1");
  await page.keyboard.press("Enter");
  // The host asks about the one that the recycle bin does not take.
  await expect(dialog(page).getByText(GONE)).toBeVisible();
  await expect(option(page, "Keep both files")).toBeChecked();
  expect(await sentTo(page, "ops.resolve")).toMatchObject([
    { rest: "replace", replaceForGood: false },
  ]);
});

test("what is asked after the reader has gone on is told in a notice", async ({ page }) => {
  await pasteScript(page, "conflicts-for-good-slow");
  await page.keyboard.press("1");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  await row(page, "图片清单").click();
  await page.getByRole("button", { name: "Review" }).click();
  await expect(dialog(page).getByText(GONE)).toBeVisible();
});

test("a choice does not outlive a change that makes it final", async ({ page }) => {
  await pasteScript(page, "conflicts-change");
  await page.keyboard.press("1");
  await expect(option(page, "Replace the existing file")).toBeChecked();
  await expect(dialog(page).getByText(GONE)).toBeVisible();
  await expect(option(page, "Keep both files")).toBeFocused();
  await expect(option(page, "Keep both files")).toBeChecked();
  await expect(dialog(page).getByRole("checkbox")).not.toBeChecked();
  await expect(dialog(page)).toContainText("(1 of 3)");
});

test("closing the review of a running transfer decides nothing", async ({ page }) => {
  await open(page, "page=transfers");
  const review = page.getByRole("button", { name: "Review" });
  await review.click();
  await expect(dialog(page)).toContainText("(1 of 3)");
  await dialog(page).getByRole("checkbox").click();
  await button(page, "Continue").click();
  await expect(dialog(page)).toContainText("(2 of 3)");
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(review).toBeFocused();
  await review.click();
  await expect(dialog(page)).toContainText("(2 of 3)");
});

test("closing before anything is written gives up the whole operation", async ({ page }) => {
  await openFolder(page, "conflicts");
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("Control+c");
  await page.keyboard.press("Control+v");
  await expect(dialog(page)).toContainText("(1 of 3)");
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(row(page, "项目 1")).toHaveCount(0);
});

test("administrator rights are only used after a question", async ({ page }) => {
  await openFolder(page, "denied");
  await expect(dialog(page)).toContainText("Administrator permission needed");
  await expect(button(page, "Continue")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByText("You don’t have access")).toHaveCount(0);
});

test("the keyboard stays in the dialog", async ({ page }) => {
  await open(page, "page=transfers&state=conflict");
  await expect(option(page, "Keep both files")).toBeFocused();
  for (const next of [
    dialog(page).getByRole("checkbox"),
    button(page, "Cancel"),
    button(page, "Continue"),
    option(page, "Keep both files"),
  ]) {
    await page.keyboard.press("Tab");
    await expect(next).toBeFocused();
  }
});

test("what went to the recycle bin can be taken back when the rest was refused", async ({
  page,
}) => {
  await openFolder(page, "too-large-partly");
  await row(page, "画册版式 V3").click();
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Delete");
  await expect(dialog(page)).toContainText("Permanently delete “画册版式 V3.pdf”?");
  await button(page, "Delete permanently").click();
  await expect(page.getByText("Moved 2 items to the Recycle Bin")).toBeVisible();
  await expect(page.getByRole("button", { name: "Undo" })).toBeVisible();
});
