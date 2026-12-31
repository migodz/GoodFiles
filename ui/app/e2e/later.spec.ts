import { expect, type Page, test } from "@playwright/test";

/** Ends the reading, which began in a quiet moment or when it was needed. */
const end = (page: Page, name: "part" | "page" | "icon" | "run", works: boolean) =>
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
    for (const name of ["part", "page", "icon", "run"])
      addEventListener(`${name}:asked`, () => asked.push(name));
    Object.assign(window, { asked });
  });
  await page.goto("/?sheet=later&lang=zh-CN");
  await expect(button(page, "Show")).toBeVisible();
});

test("everything is read after the start, one after the other", async ({ page }) => {
  const asked = () => page.evaluate(() => (window as unknown as { asked: string[] }).asked);
  // The icon is on the page, so it is asked for at once.
  await expect.poll(asked).toEqual(["icon", "part"]);
  await end(page, "part", true);
  await expect.poll(asked).toEqual(["icon", "part", "page"]);
  await end(page, "page", true);
  await expect.poll(asked).toEqual(["icon", "part", "page", "run"]);
});

test("nothing is read ahead while somebody uses the window", async ({ page }) => {
  const asked = () => page.evaluate(() => (window as unknown as { asked: string[] }).asked);
  await expect.poll(asked).toEqual(["icon", "part"]);
  await page.evaluate(() => {
    const move = () => dispatchEvent(new Event("wheel"));
    Object.assign(window, { moving: setInterval(move, 20) });
    move();
    dispatchEvent(new CustomEvent("part", { detail: true }));
  });
  await page.waitForTimeout(600);
  expect(await asked()).toEqual(["icon", "part"]);
  await page.evaluate(() => clearInterval((window as unknown as { moving: number }).moving));
  await expect.poll(asked).toEqual(["icon", "part", "page"]);
});

test("an icon appears in its place when it is read", async ({ page }) => {
  const icon = page.getByTestId("icon").locator("svg");
  await expect(icon).toHaveAttribute("width", "18");
  await expect(icon.locator("path")).toHaveCount(0);
  await end(page, "icon", true);
  await expect(icon.locator("path")).toHaveCount(1);
  await expect(icon).toHaveAttribute("width", "18");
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

test("typing into a field goes on while a part is read, but its keys do nothing else", async ({
  page,
}) => {
  await button(page, "Show").click();
  const field = page.getByRole("textbox");
  await field.focus();
  await page.keyboard.type("abc");
  await expect(field).toHaveValue("abc");
  // In the files, the keyboard is in a hidden field, and these are commands.
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Space");
  await page.keyboard.type("d");
  await expect(field).toHaveValue("abcd");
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

test("a part that does not come is reported, and does not appear by surprise", async ({ page }) => {
  await button(page, "Show").click();
  await button(page, "Count").focus();
  await expect(page.getByRole("alert")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(count(page)).toHaveText("1");
  await end(page, "part", true);
  await page.waitForTimeout(100);
  await expect(page.getByRole("note")).toHaveCount(0);
  await button(page, "Show").click();
  await expect(page.getByRole("note")).toBeVisible();
});

test("a page that comes late is reported, and still shown", async ({ page }) => {
  await button(page, "Open").click();
  await expect(page.getByRole("alert")).toBeVisible();
  await end(page, "page", true);
  await expect(page.getByRole("article")).toBeVisible();
});

test("a command works on what was selected when it was called", async ({ page }) => {
  await button(page, "Run").click();
  await button(page, "Count").click();
  await expect(count(page)).toHaveText("1");
  await end(page, "run", true);
  await expect(ran(page)).toHaveText("0;");
  await button(page, "Run").click();
  await expect(ran(page)).toHaveText("0;1;");
});

test("keys do not reach the page while a command is read, and do again when it ran", async ({
  page,
}) => {
  await button(page, "Run").focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await button(page, "Count").focus();
  await page.keyboard.press("Enter");
  await expect(count(page)).toHaveText("0");
  await end(page, "run", true);
  await expect(ran(page)).toHaveText("0;");
  await page.keyboard.press("Enter");
  await expect(count(page)).toHaveText("1");
});

test("a command that takes too long to read is reported and does not run any more", async ({
  page,
}) => {
  await button(page, "Run").click();
  await expect(page.getByRole("alert")).toBeVisible();
  await button(page, "Count").focus();
  await page.keyboard.press("Enter");
  await expect(count(page)).toHaveText("1");
  await end(page, "run", true);
  await page.waitForTimeout(100);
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
