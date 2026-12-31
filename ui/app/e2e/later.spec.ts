import { expect, type Page, test } from "@playwright/test";

/** Ends the reading of the part, which began in a quiet moment or when it was shown. */
const end = (page: Page, works: boolean) =>
  page.evaluate((detail) => dispatchEvent(new CustomEvent("part", { detail })), works);

test.beforeEach(async ({ page }) => {
  await page.goto("/?sheet=later&lang=zh-CN");
  await expect(page.getByRole("button", { name: "Show" })).toBeVisible();
});

test("keys do not reach the page while a part is read, and do again when it is there", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Show" }).click();
  await page.getByRole("button", { name: "Press" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("0");
  await expect(page.getByRole("note")).toHaveCount(0);
  await end(page, true);
  await expect(page.getByRole("note")).toHaveText("Part");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("1");
});

test("a part appears as soon as it is there", async ({ page }) => {
  await page.getByRole("button", { name: "Show" }).click();
  await page.waitForTimeout(50);
  const ms = await page.evaluate(async () => {
    const start = performance.now();
    dispatchEvent(new CustomEvent("part", { detail: true }));
    while (!document.querySelector("[role=note]")) await new Promise(requestAnimationFrame);
    return performance.now() - start;
  });
  // `Suspense` takes 300 ms.
  expect(ms).toBeLessThan(150);
});

test("what was closed while it was read does not hold the keys and stays closed", async ({
  page,
}) => {
  const show = page.getByRole("button", { name: "Show" });
  await show.click();
  await show.click();
  await page.getByRole("button", { name: "Press" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("1");
  await end(page, true);
  await expect(page.getByRole("note")).toHaveCount(0);
  await show.click();
  await expect(page.getByRole("note")).toBeVisible();
});

test("a part that cannot be read is reported, and read again the next time", async ({ page }) => {
  const show = page.getByRole("button", { name: "Show" });
  await show.click();
  await end(page, false);
  await expect(page.getByRole("alert")).toBeVisible();
  await page.getByRole("button", { name: "Press" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("1");
  await show.click();
  await show.click();
  await end(page, true);
  await expect(page.getByRole("note")).toBeVisible();
});

test("nothing else can be selected or started while a command is read", async ({ page }) => {
  await page.getByRole("textbox", { name: "Add" }).focus();
  await page.keyboard.press("a");
  await page.keyboard.press("b");
  await page.getByRole("button", { name: "Press" }).click();
  await end(page, true);
  await expect(page).toHaveTitle(/a$/);
  await expect(page.getByRole("status")).toHaveText("0");
  await page.getByRole("button", { name: "Press" }).click();
  await expect(page.getByRole("status")).toHaveText("1");
});

test("a command that cannot be read is reported, and read again the next time", async ({
  page,
}) => {
  await page.getByRole("textbox", { name: "Add" }).focus();
  await page.keyboard.press("a");
  await end(page, false);
  await expect(page.getByRole("alert")).toBeVisible();
  await page.keyboard.press("b");
  await end(page, true);
  await expect(page).toHaveTitle(/b$/);
});
