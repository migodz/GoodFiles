import { expect, type Page, test } from "@playwright/test";
import { allRead, hostSays, sentTo, started } from "./host";

const FOLDER = "D:\\工作\\秋季画册项目";
const openFolder = async (page: Page, state = "") => {
  const path = encodeURIComponent(FOLDER);
  await page.goto(`/?lang=en&now=2026-12-30T10:20&page=folder&path=${path}&state=${state}`);
  await allRead(page);
  await expect(page.getByRole("grid")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name });
const properties = (page: Page) => page.getByRole("dialog", { name: /^Properties/ });
const question = (page: Page) => page.getByRole("dialog", { name: "Discard unsaved changes?" });
const tab = (page: Page, name: string) => properties(page).getByRole("tab", { name });
const button = (page: Page, name: string) =>
  page.getByRole("dialog").getByRole("button", { name, exact: true });
const openOf = async (page: Page, name: string) => {
  await row(page, name).click();
  await page.keyboard.press("Alt+Enter");
  await expect(properties(page)).toBeVisible();
};

test("opens from the keyboard, shows each part, and gives the focus back", async ({ page }) => {
  await openFolder(page);
  await openOf(page, "画册版式 V3");
  await expect(tab(page, "General")).toBeFocused();
  await expect(properties(page)).toContainText("Adobe Acrobat");
  const save = await button(page, "Save").boundingBox();
  for (const name of ["Permissions", "Previous versions", "Checksums", "General"]) {
    await page.keyboard.press("ArrowRight");
    await expect(tab(page, name)).toBeFocused();
    await expect(tab(page, name)).toHaveAttribute("aria-selected", "true");
    expect(await button(page, "Save").boundingBox()).toEqual(save);
  }
  await page.keyboard.press("Enter");
  await expect(properties(page)).toHaveCount(0);
  await expect(page.getByRole("grid")).toBeFocused();
});

test("a new name and an attribute are saved together", async ({ page }) => {
  await openFolder(page);
  await openOf(page, "画册版式 V3");
  await page.getByRole("switch", { name: "Hidden" }).click();
  await button(page, "Rename").click();
  await page.keyboard.type("画册终稿");
  await expect(page.getByRole("textbox", { name: "Name" })).toHaveValue("画册终稿.pdf");
  await page.keyboard.press("Enter");
  await expect(properties(page)).toHaveCount(0);
  await expect(row(page, "画册终稿")).toHaveCount(1);
  await expect(row(page, "画册版式 V3")).toHaveCount(0);
  await expect(row(page, "画册终稿")).toHaveAttribute("aria-selected", "true");
  await openOf(page, "画册终稿");
  await expect(page.getByRole("switch", { name: "Hidden" })).toBeChecked();
  await expect(page.getByRole("switch", { name: "Read-only" })).not.toBeChecked();
});

test("a name that cannot be used is not saved, and Esc gives up the name alone", async ({
  page,
}) => {
  await openFolder(page);
  await openOf(page, "画册版式 V3");
  await button(page, "Rename").click();
  const name = page.getByRole("textbox", { name: "Name" });
  for (const wrong of ["a?.pdf", "封面备选.png", ""]) {
    await name.fill(wrong);
    await expect(properties(page).getByRole("alert")).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(name).toBeFocused();
  }
  await page.keyboard.press("Escape");
  await expect(name).toHaveCount(0);
  await expect(properties(page).getByRole("heading")).toHaveText("画册版式 V3.pdf");
  await page.keyboard.press("Escape");
  await expect(properties(page)).toHaveCount(0);
  await expect(row(page, "画册版式 V3")).toHaveCount(1);
});

test("unsaved changes are given up only on purpose", async ({ page }) => {
  await openFolder(page);
  await openOf(page, "画册版式 V3");
  const hidden = page.getByRole("switch", { name: "Hidden" });
  await hidden.click();
  for (const way of ["Escape", "outside", "Cancel"]) {
    if (way === "outside") await page.mouse.click(20, 400);
    else if (way === "Cancel") await button(page, "Cancel").click();
    else await page.keyboard.press(way);
    await expect(question(page)).toBeVisible();
    await expect(question(page).getByRole("button", { name: "Cancel" })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(question(page)).toHaveCount(0);
    await expect(properties(page)).toBeVisible();
    await expect(hidden).toBeChecked();
  }
  await page.keyboard.press("Escape");
  await question(page).getByRole("button", { name: "Discard changes" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await openOf(page, "画册版式 V3");
  await expect(hidden).toBeEnabled();
  await expect(hidden).not.toBeChecked();
});

test("changes stay when administrator rights are not given", async ({ page }) => {
  await openFolder(page, "denied-changes");
  await openOf(page, "画册版式 V3");
  await page.getByRole("switch", { name: "Hidden" }).click();
  const elevate = page.getByRole("dialog", { name: /administrator/i });
  await button(page, "Save").click();
  await expect(elevate).toBeVisible();
  await elevate.getByRole("button", { name: "Cancel" }).click();
  await expect(elevate).toHaveCount(0);
  await expect(page.getByRole("switch", { name: "Hidden" })).toBeChecked();
  await button(page, "Save").click();
  await elevate.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("checksums go on behind another tab and are compared in any form", async ({ page }) => {
  await openFolder(page);
  await openOf(page, "画册版式 V3");
  await tab(page, "Checksums").click();
  await button(page, "Calculate checksums").click();
  await tab(page, "General").click();
  await tab(page, "Checksums").click();
  await expect(button(page, "Copy SHA-512")).toBeVisible();
  const field = page.getByRole("textbox", { name: "Paste a checksum to compare" });
  await field.fill(" 9E107D9D 372BB682 6BD81D35 42A419D6 ");
  await expect(properties(page).getByRole("status")).toHaveText("Checksums match");
  await field.fill("9e107d9d");
  await expect(properties(page).getByRole("status")).toContainText("don’t match");
});

test("a folder counts what is in it and offers to change that too", async ({ page }) => {
  await openFolder(page);
  await openOf(page, "版式设计");
  await expect(properties(page)).toContainText("12 files");
  await expect(tab(page, "Checksums")).toHaveCount(0);
  const contents = page.getByRole("checkbox", { name: "Also apply to subfolders and files" });
  await expect(contents).toHaveCount(0);
  await page.getByRole("switch", { name: "Read-only" }).click();
  await expect(contents).not.toBeChecked();
});

test("several items show what they share", async ({ page }) => {
  await openFolder(page);
  await row(page, "画册版式 V3").click();
  await row(page, "封面备选").click({ modifiers: ["ControlOrMeta"] });
  await page.keyboard.press("Alt+Enter");
  await expect(properties(page)).toContainText("Properties of 2 items");
  await expect(properties(page).getByRole("tab")).toHaveCount(2);
  const readOnly = page.getByRole("checkbox", { name: "Read-only" });
  await expect(readOnly).toBeChecked({ indeterminate: true });
  await readOnly.press("Space");
  await expect(readOnly).toBeChecked();
  await button(page, "Save").click();
  await expect(properties(page)).toHaveCount(0);
});

test("nothing can be changed in a place that is read-only", async ({ page }) => {
  await openFolder(page, "read-only");
  await openOf(page, "项目计划书");
  for (const name of ["Read-only", "Hidden"]) {
    const toggle = page.getByRole("switch", { name });
    await toggle.click({ force: true });
    await expect(toggle).not.toBeChecked();
  }
  await expect(page.getByRole("textbox", { name: "Title" })).not.toBeEditable();
  await expect(button(page, "Rename")).toHaveAttribute("aria-disabled", "true");
});

test("a rating is set and taken away", async ({ page }) => {
  await openFolder(page);
  await openOf(page, "项目计划书");
  const rating = page.getByRole("slider", { name: "Rating" });
  await expect(rating).toHaveAttribute("aria-valuenow", "3");
  await rating.locator("span").nth(4).click();
  await expect(rating).toHaveAttribute("aria-valuenow", "5");
  await rating.locator("span").nth(4).click();
  await expect(rating).toHaveAttribute("aria-valuenow", "0");
  await rating.press("ArrowRight");
  await expect(rating).toHaveAttribute("aria-valuenow", "1");
});

test("an earlier version replaces the file only after a question", async ({ page }) => {
  await openFolder(page);
  await openOf(page, "画册版式 V3");
  await tab(page, "Previous versions").click();
  await button(page, "Restore this version").first().click();
  const restore = page.getByRole("dialog", { name: "Restore this version?" });
  await expect(restore).toContainText("画册版式 V3.pdf");
  await page.keyboard.press("Escape");
  await expect(restore).toHaveCount(0);
  await expect(properties(page)).toBeVisible();
});

test("restoring a version replaces the file, and says why it cannot", async ({ page }) => {
  await openFolder(page, "no-bin");
  await openOf(page, "画册版式 V3");
  await tab(page, "Previous versions").click();
  await button(page, "Restore this version").first().click();
  await page.keyboard.press("Enter");
  await expect(properties(page).getByRole("alert")).toContainText(
    "the current file can’t go to the Recycle Bin",
  );
});

const versionsOf = async (page: Page, name: string) => {
  await openOf(page, name);
  await tab(page, "Previous versions").click();
};
const restoreFirst = async (page: Page) => {
  await button(page, "Restore this version").first().click();
  await page.keyboard.press("Enter");
};

test("a restored version is told, is asked for once, and old checksums go", async ({ page }) => {
  await openFolder(page, "slow-operations");
  await openOf(page, "画册版式 V3");
  await tab(page, "Checksums").click();
  await button(page, "Calculate checksums").click();
  await expect(button(page, "Copy MD5")).toBeVisible();
  await button(page, "Stop").click();
  await tab(page, "Previous versions").click();
  await restoreFirst(page);
  await expect(button(page, "Restore this version").first()).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  await expect(properties(page).getByRole("progressbar")).toBeVisible();
  await expect(properties(page).getByRole("status")).toContainText("Restored the version from");
  const operations = (await started(page)).filter(({ kind }) => kind === "restoreVersion");
  expect(operations).toEqual([
    {
      kind: "restoreVersion",
      version: "\\\\?\\Volume3\\工作\\画册版式 V3.pdf",
      target: `${FOLDER}\\画册版式 V3.pdf`,
    },
  ]);
  await tab(page, "Checksums").click();
  await expect(button(page, "Copy MD5")).toHaveCount(0);
});

test("what came of a version is told after the dialog was closed, not in another", async ({
  page,
}) => {
  await openFolder(page, "slow-operations");
  await versionsOf(page, "画册版式 V3");
  await restoreFirst(page);
  await page.keyboard.press("Escape");
  await openOf(page, "封面备选");
  await expect(page.getByText("Restored 1 item")).toBeVisible();
  await expect(properties(page).getByRole("status")).toHaveCount(0);
  await expect(properties(page).getByRole("alert")).toHaveCount(0);
});

test("saving for a whole folder shows how far it is, and can be stopped", async ({ page }) => {
  await openFolder(page, "slow-operations");
  await openOf(page, "版式设计");
  const readOnly = page.getByRole("switch", { name: "Read-only" });
  await readOnly.click();
  await page.getByRole("checkbox", { name: "Also apply to subfolders and files" }).click();
  await button(page, "Save").click();
  await expect(properties(page).getByRole("progressbar")).toBeVisible();
  // Nothing is changed that would not be saved.
  await page.getByRole("switch", { name: "Hidden" }).click();
  await expect(page.getByRole("switch", { name: "Hidden" })).not.toBeChecked();
  await button(page, "Stop").click();
  await expect(button(page, "Save")).toBeEnabled();
  expect(await sentTo(page, "ops.cancel")).toHaveLength(1);
  await expect(properties(page).getByRole("alert")).toHaveCount(0);
  // What was chosen is still there.
  await expect(readOnly).toBeChecked();
});

test("what lacked the rights is tried again as administrator", async ({ page }) => {
  await openFolder(page, "denied-partly");
  await openOf(page, "版式设计");
  await page.getByRole("switch", { name: "Read-only" }).click();
  await button(page, "Save").click();
  await button(page, "Retry as administrator").click();
  await expect(properties(page)).toHaveCount(0);
  expect(await sentTo(page, "ops.retryElevated")).toHaveLength(1);
});

test("what did not reach everything in a folder is saved again", async ({ page }) => {
  await openFolder(page, "denied-partly");
  await openOf(page, "版式设计");
  await page.getByRole("switch", { name: "Read-only" }).click();
  await page.getByRole("checkbox", { name: "Also apply to subfolders and files" }).click();
  await button(page, "Save").click();
  await expect(properties(page).getByRole("alert")).toBeVisible();
  // The folder itself has it by now.
  await expect(page.getByRole("switch", { name: "Read-only" })).toBeChecked();
  await button(page, "Save").click();
  await expect.poll(() => started(page)).toHaveLength(2);
  await expect(properties(page).getByRole("alert")).toBeVisible();
  await button(page, "Cancel").click();
  await expect(question(page)).toBeVisible();
});

test("details of several files show how far they are, and can be stopped", async ({ page }) => {
  await page.goto(
    `/?lang=en&page=folder&path=${encodeURIComponent(FOLDER)}&rows=200&state=slow-details`,
  );
  await allRead(page);
  await expect(page.getByRole("grid")).toBeVisible();
  await row(page, "docx").first().click();
  await page.keyboard.press("Shift+End");
  await page.keyboard.press("Alt+Enter");
  await page.getByRole("textbox", { name: "Title" }).fill("秋季");
  await button(page, "Save").click();
  await expect(properties(page).getByRole("progressbar")).toBeVisible();
  await button(page, "Stop").click();
  await expect(button(page, "Save")).toBeEnabled();
  const sent = (await sentTo(page, "shell.setFileDetails")).length;
  expect(sent).toBeLessThan(6);
  await page.waitForTimeout(500);
  expect(await sentTo(page, "shell.setFileDetails")).toHaveLength(sent);
  // It is still there to be saved.
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("秋季");
  await button(page, "Save").click();
  await expect
    .poll(async () => (await sentTo(page, "shell.setFileDetails")).length)
    .toBeGreaterThan(sent);
});

test("what failed is told as well after the rest was stopped", async ({ page }) => {
  const query = { lang: "en", page: "folder", path: FOLDER, rows: "200" };
  await page.goto(`/?${new URLSearchParams({ ...query, state: "slow-failing-details" })}`);
  await allRead(page);
  await row(page, "docx").first().click();
  await page.keyboard.press("Shift+End");
  await page.keyboard.press("Alt+Enter");
  await page.getByRole("textbox", { name: "Title" }).fill("秋季");
  await button(page, "Save").click();
  await expect(properties(page).getByRole("progressbar")).toBeVisible();
  await button(page, "Stop").click();
  await expect(properties(page).getByRole("alert")).toBeVisible();
});

test("a version of a file in a library is restored where the file is", async ({ page }) => {
  await page.goto(`/?lang=en&page=folder&path=${encodeURIComponent("::{library}")}`);
  await allRead(page);
  await versionsOf(page, "画册版式 V3");
  await restoreFirst(page);
  await expect.poll(() => started(page)).toHaveLength(1);
  const [operation] = await started(page);
  expect(operation).toMatchObject({ target: "C:\\Users\\Public\\画册版式 V3.pdf" });
});

test("a version can be restored as administrator, and declining is no error", async ({ page }) => {
  await openFolder(page, "denied-version");
  await versionsOf(page, "画册版式 V3");
  await restoreFirst(page);
  const rights = page.getByRole("dialog", { name: /administrator/i });
  await rights.getByRole("button", { name: "Cancel" }).click();
  await expect(rights).toHaveCount(0);
  await expect(properties(page).getByRole("alert")).toHaveCount(0);
  await restoreFirst(page);
  await rights.getByRole("button", { name: "Continue" }).click();
  await expect(properties(page).getByRole("status")).toContainText("Restored the version from");
});

test("checksums of another window are not taken for one's own", async ({ page }) => {
  await openFolder(page, "slow-operations");
  await openOf(page, "画册版式 V3");
  await tab(page, "Checksums").click();
  await button(page, "Calculate checksums").click();
  await hostSays(page, "ops.checksums", {
    task: 7,
    algorithm: "md5",
    items: [{ path: "D:\\other", value: "0".repeat(32) }],
  });
  // Its own takes longer.
  await page.waitForTimeout(200);
  await expect(button(page, "Copy MD5")).toHaveCount(0);
  await page.getByRole("textbox", { name: "Paste a checksum to compare" }).fill("0".repeat(32));
  await expect(button(page, "Copy MD5")).toBeVisible();
  await expect(properties(page).getByRole("status")).toContainText("don’t match");
});

test("a folder with parts that cannot be read shows how much there is at least", async ({
  page,
}) => {
  await openFolder(page, "unreadable");
  await openOf(page, "版式设计");
  const note = "2 subfolders couldn’t be read and aren’t included.";
  await expect(properties(page)).toContainText(`12 files, 0 folders${note}`);
  await expect(properties(page).getByText("At least 96.4 MB (101,082,726 bytes)")).toHaveCount(2);
});
