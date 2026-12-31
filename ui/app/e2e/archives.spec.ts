import { expect, type Locator, type Page, test } from "@playwright/test";
import { allRead, started } from "./host";

const open = async (page: Page, more = "") => {
  const folder = encodeURIComponent("D:\\工作\\秋季画册项目");
  await page.goto(`/?page=folder&path=${folder}&lang=en&now=2026-12-30T10:20${more}`);
  await allRead(page);
  await expect(page.getByRole("grid")).toBeVisible();
};
const row = (page: Page, name: string) => page.getByRole("row").filter({ hasText: name });
const selected = (page: Page) => page.locator("[role='row'][aria-selected='true']");
const dialog = (page: Page) => page.getByRole("dialog");
const button = (on: Locator, name: string) => on.getByRole("button", { name, exact: true });
const choose = async (page: Page, file: string, command: string) => {
  await row(page, file).click({ button: "right" });
  await page.getByRole("menuitem", { name: command, exact: true }).click();
};

test("compressing in one step says what the file is called, and can be undone", async ({
  page,
}) => {
  await open(page);
  await choose(page, "封面设计", "Compress to ZIP file");
  await expect(page.getByText("Compressed to “封面设计.zip”")).toBeVisible();
  await expect(selected(page)).toContainText("封面设计.zip");
  await page.getByRole("button", { name: "Undo", exact: true }).click();
  await expect(page.getByText("Nothing to undo")).toHaveCount(0);
});

test("the dialog proposes a name, and takes the format, the level and the password", async ({
  page,
}) => {
  await open(page, "&state=compress");
  const name = dialog(page).getByLabel("File name");
  await expect(name).toBeFocused();
  await expect(name).toHaveValue("秋季画册项目");
  await expect(dialog(page).getByText(/^Original size: \d/)).toBeVisible();
  const go = button(dialog(page), "Compress");

  // Typing replaces what was proposed.
  await page.keyboard.type("a/b");
  await expect(dialog(page).getByRole("alert")).toBeVisible();
  await expect(go).toHaveAttribute("aria-disabled", "true");
  await name.fill("Print");
  await expect(dialog(page).getByRole("alert")).toHaveCount(0);

  await dialog(page).getByText("Set a password").click();
  const password = dialog(page).getByLabel("Password", { exact: true });
  await expect(password).toBeFocused();
  await expect(password).toHaveAttribute("type", "password");
  await expect(go).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.type("autumn");
  await expect(go).not.toHaveAttribute("aria-disabled", "true");

  // This format neither makes anything smaller nor protects it.
  await dialog(page).getByRole("combobox", { name: "Format" }).click();
  await page.getByRole("option", { name: "TAR" }).click();
  await expect(password).toHaveCount(0);
  await expect(dialog(page).getByRole("radio", { name: "No compression" })).toBeChecked();
  await expect(dialog(page).getByRole("radio", { name: "Faster" })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  await name.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByText("Compressed to “Print.tar”")).toBeVisible();
});

test("extracting tells how much it will be, and opens the folder when it is done", async ({
  page,
}) => {
  await open(page);
  await choose(page, "印刷素材", "Extract to…");
  await expect(dialog(page).getByText("24 items, 1.6 GB after extraction.")).toBeVisible();
  await expect(button(dialog(page), "Extract")).toBeFocused();
  await expect(dialog(page).getByText("工作 / 秋季画册项目 / 印刷素材")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { level: 1, name: "印刷素材" })).toBeVisible();
  await expect(page.getByText("Extracted to “印刷素材”")).toBeVisible();
});

test("without that, the new folder is selected", async ({ page }) => {
  await open(page);
  await choose(page, "印刷素材", "Extract to…");
  await dialog(page).getByText("Open the folder when done").click();
  await button(dialog(page), "Extract").click();
  await expect(page.getByText("Extracted to “印刷素材”")).toBeVisible();
  await expect(selected(page)).toHaveCount(1);
  await expect(page.getByRole("heading", { level: 1, name: "秋季画册项目" })).toBeVisible();
});

test("nothing starts when the drive has too little space", async ({ page }) => {
  await open(page, "&state=extract-large");
  await choose(page, "印刷素材", "Extract to…");
  await expect(dialog(page).getByRole("alert")).toContainText("There isn’t enough disk space");
  await expect(button(dialog(page), "Extract")).toHaveAttribute("aria-disabled", "true");
});

test("a wrong password can be corrected in the same dialog", async ({ page }) => {
  await open(page, "&state=locked");
  await choose(page, "印刷素材", "Extract here");
  const field = dialog(page).getByLabel("Password", { exact: true });
  await expect(field).toBeFocused();
  await expect(button(dialog(page), "OK")).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.type("winter");
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByRole("alert")).toHaveText(
    "The password is incorrect. Enter it again.",
  );
  await expect(field).toBeFocused();

  // What was typed is selected, and the message goes with the first change.
  await page.keyboard.type("autumn");
  await expect(field).toHaveValue("autumn");
  await expect(dialog(page).getByRole("alert")).toHaveCount(0);
  await button(dialog(page), "Show password").click();
  await expect(field).toHaveAttribute("type", "text");
  await expect(field).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByText("Extracted to “印刷素材”")).toBeVisible();
});

test("a slow check shows that it goes on, and can be given up", async ({ page }) => {
  await open(page, "&state=locked-slow");
  await choose(page, "印刷素材", "Extract here");
  await expect(dialog(page).getByLabel("Password", { exact: true })).toBeFocused();
  await page.keyboard.type("autumn");
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByRole("button", { name: "OK" })).toHaveAttribute(
    "aria-busy",
    "true",
  );
  await expect(dialog(page).getByLabel("Password", { exact: true })).toHaveAttribute("readonly");
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await page.waitForTimeout(1700);
  await expect(page.getByText("Extracted to")).toHaveCount(0);
});

test("giving no password leaves no failure behind", async ({ page }) => {
  await open(page, "&state=locked");
  await choose(page, "印刷素材", "Extract here");
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a damaged archive is named", async ({ page }) => {
  await open(page, "&state=corrupt");
  await choose(page, "印刷素材", "Extract here");
  await expect(page.getByText("“印刷素材.zip” is corrupted and can’t be extracted.")).toBeVisible();
});

for (const [state, own] of [
  ["one-at-top", false],
  ["", true],
] as const) {
  test(`an archive ${own ? "with several items" : "with one item"} at the top gets ${own ? "a" : "no"} folder of its own`, async ({
    page,
  }) => {
    await open(page, `&state=${state}`);
    await choose(page, "印刷素材", "Extract here");
    await expect(page.getByText(/^Extracted to/)).toBeVisible();
    expect(await started(page)).toMatchObject([{ ownFolder: own }]);
  });
}
