import { expect, type Page, test } from "@playwright/test";

/** Ends the reading, which began in a quiet moment or when it was needed. */
const end = (page: Page, name: "part" | "run", works: boolean) =>
  page.evaluate(([name, detail]) => dispatchEvent(new CustomEvent(name, { detail })), [
    name,
    works,
  ] as const);

const button = (page: Page, name: string) => page.getByRole("button", { name });
const count = (page: Page) => page.getByRole("status", { name: "Count" });
const ran = (page: Page) => page.getByRole("status", { name: "Ran" });

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    const asked: string[] = [];
    for (const name of ["part", "run"]) addEventListener(`${name}:asked`, () => asked.push(name));
    Object.assign(window, { asked });
  });
  await page.goto("/?sheet=later&lang=zh-CN");
  await expect(button(page, "Show")).toBeVisible();
});

test("everything is read after the start, one after the other", async ({ page }) => {
  const asked = () => page.evaluate(() => (window as unknown as { asked: string[] }).asked);
  await expect.poll(asked).toEqual(["part"]);
  await end(page, "part", true);
  await expect.poll(asked).toEqual(["part", "run"]);
});

test("keys do not reach the page while a part is read, and do again when it is there", async ({
  page,
}) => {
  await button(page, "Show").click();
  await button(page, "Count").focus();
  await page.keyboard.press("Enter");
  await expect(count(page)).toHaveText("0");
  await expect(page.getByRole("note")).toHaveCount(0);
  await end(page, "part", true);
  await expect(page.getByRole("note")).toHaveText("Part");
  await page.keyboard.press("Enter");
  await expect(count(page)).toHaveText("1");
});

test("keys are held until the part can be seen, not only until it is read", async ({ page }) => {
  await button(page, "Show").click();
  const passed = await page.evaluate(async () => {
    let passed = 0;
    dispatchEvent(new CustomEvent("part", { detail: true }));
    // Between the end of the reading and the drawing.
    for (let turn = 0; turn < 50 && !document.querySelector("[role=note]"); turn++) {
      await Promise.resolve();
      const key = new KeyboardEvent("keydown", { key: "Enter", cancelable: true, bubbles: true });
      if (document.body.dispatchEvent(key)) passed++;
    }
    return passed;
  });
  expect(passed).toBe(0);
});

test("typing into a field goes on while a part is read", async ({ page }) => {
  await button(page, "Show").click();
  await page.getByRole("textbox").focus();
  await page.keyboard.type("abc");
  await expect(page.getByRole("textbox")).toHaveValue("abc");
});

test("a part appears as soon as it is there", async ({ page }) => {
  await button(page, "Show").click();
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
  await button(page, "Show").click();
  await button(page, "Show").click();
  await button(page, "Count").focus();
  await page.keyboard.press("Enter");
  await expect(count(page)).toHaveText("1");
  await end(page, "part", true);
  await expect(page.getByRole("note")).toHaveCount(0);
  await button(page, "Show").click();
  await expect(page.getByRole("note")).toBeVisible();
});

test("a part that cannot be read is reported and closed, and read again the next time", async ({
  page,
}) => {
  await button(page, "Show").click();
  await end(page, "part", false);
  await expect(page.getByRole("alert")).toBeVisible();
  await button(page, "Count").focus();
  await page.keyboard.press("Enter");
  await expect(count(page)).toHaveText("1");
  await button(page, "Show").click();
  await end(page, "part", true);
  await expect(page.getByRole("note")).toBeVisible();
});

test("the window is not locked when a part does not come", async ({ page }) => {
  await button(page, "Show").click();
  await button(page, "Count").focus();
  await page.waitForTimeout(1100);
  await page.keyboard.press("Enter");
  await expect(count(page)).toHaveText("1");
});

test("a command runs once on what it was meant for, however long it is read", async ({ page }) => {
  await button(page, "Run").click();
  await page.keyboard.press("Enter");
  // Not `click`, which waits until the button gets the click.
  const box = await button(page, "Count").boundingBox();
  await page.mouse.click((box?.x ?? 0) + 5, (box?.y ?? 0) + 5);
  await end(page, "run", true);
  await expect(ran(page)).toHaveText("0;");
  await button(page, "Count").click();
  await button(page, "Run").click();
  await expect(ran(page)).toHaveText("0;1;");
});

test("a command that takes too long to read does not run any more", async ({ page }) => {
  await button(page, "Run").click();
  await page.waitForTimeout(1100);
  await button(page, "Count").click();
  await expect(count(page)).toHaveText("1");
  await end(page, "run", true);
  await expect(page.getByRole("alert")).toBeVisible();
  await expect(ran(page)).toHaveText("");
  await button(page, "Run").click();
  await expect(ran(page)).toHaveText("1;");
});

test("a command that cannot be read is reported, and read again the next time", async ({
  page,
}) => {
  await button(page, "Run").click();
  await end(page, "run", false);
  await expect(page.getByRole("alert")).toBeVisible();
  await button(page, "Run").click();
  await end(page, "run", true);
  await expect(ran(page)).toHaveText("0;");
});
