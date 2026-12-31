// The host answers late, and the reader has gone on to something else: nothing opens under their
// hands, takes their keys, or changes what they have selected.
import { expect, type Page, test } from "@playwright/test";
import { allRead, sentTo, started } from "./host";

const FOLDER = "D:\\工作\\秋季画册项目";
const openFolder = async (page: Page, slow: string, state = "", fails = "") => {
  const place = { page: "folder", path: FOLDER, lang: "en" };
  const query = new URLSearchParams({ ...place, state, slow, fails });
  await page.goto(`/?${query}`);
  await allRead(page);
  await expect(page.getByRole("grid")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name });
const selected = (page: Page) => page.locator("[role='row'][aria-selected='true']");
const dialog = (page: Page) => page.getByRole("dialog");
const field = (page: Page) => page.getByRole("grid").getByRole("textbox");
const choose = async (page: Page, name: string, item: string) => {
  await row(page, name).click({ button: "right" });
  await page.getByRole("menuitem", { name: item, exact: true }).click();
};
/** Types a new name while the host is busy, and still has it when the host is done. */
const nameMeanwhile = async (page: Page) => {
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("final");
};

test("a file that is too large is not deleted by keys meant for a name", async ({ page }) => {
  await openFolder(page, "ops.start:800", "too-large");
  await row(page, "画册版式 V3").click();
  await page.keyboard.press("Delete");
  await nameMeanwhile(page);
  const notice = page.getByRole("alert");
  await expect(notice).toContainText("can’t be moved to the Recycle Bin");
  await expect(dialog(page)).toHaveCount(0);
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.type(" cut");
  await expect(field(page)).toHaveValue("final cut.md");
  expect(await started(page)).toHaveLength(1);
  // Nothing is lost: the question comes when it is asked for.
  await notice.getByRole("button", { name: "Delete permanently" }).click();
  await expect(dialog(page)).toContainText("画册版式 V3.pdf");
  await expect(dialog(page).getByRole("button", { name: "Cancel" })).toBeFocused();
});

test("a password is not asked for while a name is typed", async ({ page }) => {
  await openFolder(page, "ops.start:800", "locked");
  await choose(page, "印刷素材", "Extract here");
  await nameMeanwhile(page);
  const notice = page.getByRole("alert");
  await expect(notice).toContainText("“印刷素材.zip” is password-protected");
  await expect(dialog(page)).toHaveCount(0);
  await expect(field(page)).toHaveValue("final.md");
  await page.keyboard.press("Escape");
  await notice.getByRole("button", { name: "Enter password" }).click();
  await expect(dialog(page).getByLabel("Password", { exact: true })).toBeFocused();
  await page.keyboard.type("autumn");
  await page.keyboard.press("Enter");
  await expect(page.getByText(/^Extracted to/)).toBeVisible();
});

test("what was selected while an archive is read stays selected", async ({ page }) => {
  await openFolder(page, "media.preview:800");
  await choose(page, "印刷素材", "Extract here");
  await row(page, "拍摄脚本").click();
  await expect(page.getByText(/^Extracted to/)).toBeVisible();
  await page.waitForTimeout(600);
  await expect(selected(page)).toHaveCount(1);
  await expect(selected(page)).toContainText("拍摄脚本");
});

test("the folder does not change under a name that is typed", async ({ page }) => {
  await openFolder(page, "ops.start:800");
  await choose(page, "印刷素材", "Extract to…");
  await dialog(page).getByRole("button", { name: "Extract", exact: true }).click();
  await nameMeanwhile(page);
  await expect(page.getByText(/^Extracted to/)).toBeVisible();
  await expect(field(page)).toHaveValue("final.md");
  await expect(page.getByRole("heading", { level: 1, name: "秋季画册项目" })).toBeVisible();
});

const renameSeveral = async (page: Page, slow: string) => {
  await openFolder(page, slow);
  await row(page, "画册版式 V3").click();
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("F2");
  await page.getByLabel("Find", { exact: true }).fill("画册");
  await page.keyboard.press("Tab");
  await page.keyboard.type("Album ");
  await expect(page.getByRole("button", { name: /^(Apply|Rename) / })).not.toHaveAttribute(
    "aria-disabled",
  );
  await page.keyboard.press("Control+Enter");
};

test("giving up before the names are applied changes nothing", async ({ page }) => {
  await renameSeveral(page, "ops.checkRename:800");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("grid")).toBeVisible();
  await page.waitForTimeout(1200);
  expect(await started(page)).toEqual([]);
});

test("giving up as the names begin to be applied stops them", async ({ page }) => {
  await renameSeveral(page, "ops.start:800");
  await expect.poll(() => started(page)).toHaveLength(1);
  await page.keyboard.press("Escape");
  await expect.poll(() => sentTo(page, "ops.cancel")).toHaveLength(1);
  await expect(page.getByRole("grid")).toBeVisible();
});

test("a question about names does not come back while a name is typed", async ({ page }) => {
  await openFolder(page, "ops.resolve:800", "conflicts", "ops.resolve");
  await row(page, "画册版式 V3").click();
  await page.keyboard.press("Control+c");
  await page.keyboard.press("Control+v");
  await dialog(page).getByRole("checkbox").check();
  await dialog(page)
    .getByRole("button", { name: /^(Continue|OK)$/ })
    .click();
  await expect(dialog(page)).toHaveCount(0);
  await nameMeanwhile(page);
  await expect(page.getByRole("alert").getByRole("button", { name: "Review" })).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
  await expect(field(page)).toHaveValue("final.md");
});

test("the keyboard stays where the reader has put it while names are applied", async ({ page }) => {
  await renameSeveral(page, "ops.start:800");
  await expect.poll(() => started(page)).toHaveLength(1);
  const elsewhere = page.locator("[data-area='sidebar'] button").first();
  await elsewhere.focus();
  await expect(page.getByRole("grid")).toBeVisible();
  await page.waitForTimeout(200);
  await expect(elsewhere).toBeFocused();
});

test("a second new name waits for the first one", async ({ page }) => {
  await openFolder(page, "ops.start:500");
  await row(page, "拍摄脚本").click();
  await page.keyboard.press("F2");
  await page.keyboard.type("one");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("F2");
  await page.keyboard.type("two");
  await page.keyboard.press("Enter");
  await page.waitForTimeout(200);
  expect(await started(page)).toHaveLength(1);
  await expect.poll(() => started(page)).toHaveLength(2);
  await expect(row(page, "two.md")).toBeVisible();
});
