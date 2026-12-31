// The panel on the right of a page: where it stands, how it opens and closes, and that nothing
// in it or beside it is cut off.
import { expect, type Locator, type Page, test } from "@playwright/test";
import { allRead } from "./host";

const open = async (page: Page, kind: string, width: number, height: number, state = "") => {
  await page.setViewportSize({ width, height });
  await page.goto(`/?${new URLSearchParams({ page: kind, lang: "en", theme: "light", state })}`);
  await allRead(page);
  await expect(page.getByRole("grid")).toBeVisible();
};
const panel = (page: Page) => page.locator("aside");
const boxOf = async (locator: Locator) => {
  const box = await locator.boundingBox();
  if (!box) throw new Error("Not visible");
  return { ...box, right: box.x + box.width, bottom: box.y + box.height };
};
/** Plays while `act` runs, and is over soon after. */
const motionOf = (page: Page, selector: string) =>
  page
    .locator(selector)
    .evaluate((element) =>
      element
        .getAnimations({ subtree: true })
        .map((each) => [
          (each as CSSAnimation).animationName.replace(/^_?|_.*$/g, ""),
          each.effect?.getTiming().duration,
        ]),
    );

test("in a narrow window, the panel opens above the content on request", async ({ page }) => {
  await open(page, "recycleBin", 1000, 800);
  await expect(panel(page)).toHaveCount(0);
  const grid = page.getByRole("grid");
  await expect(grid).toBeFocused();
  const before = await boxOf(grid);
  await page.keyboard.press("Alt+p");
  await expect(panel(page)).toBeVisible();
  await page.waitForTimeout(250);
  const box = await boxOf(panel(page));
  expect([box.width, 1000 - box.right, 800 - box.bottom]).toEqual([384, 12, 12]);
  expect(await boxOf(grid)).toEqual(before);
  await expect(grid).toBeFocused();
  // It follows what is selected, and Esc closes it before it clears the selection.
  await page.keyboard.press("Shift+ArrowDown");
  await expect(panel(page)).toContainText("2 items selected");
  await page.keyboard.press("Escape");
  await expect(panel(page)).toHaveCount(0);
  await expect(page.locator("[role='row'][aria-selected='true']")).toHaveCount(2);
  await expect(page.getByRole("toolbar", { name: "2 selected" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator("[role='row'][aria-selected='true']")).toHaveCount(0);
});

test("its button gives the keyboard back, and the mouse opens it again", async ({ page }) => {
  await open(page, "recycleBin", 1000, 800);
  await page.getByRole("button", { name: "Show or hide preview" }).click();
  await panel(page).getByRole("button", { name: "Close preview" }).focus();
  await page.keyboard.press("Enter");
  await expect(panel(page)).toHaveCount(0);
  await expect(page.getByRole("grid")).toBeFocused();
});

test("closed by hand, it stays closed until it is asked for", async ({ page }) => {
  await open(page, "recycleBin", 1440, 900);
  await page.keyboard.press("Alt+p");
  await expect(panel(page)).toHaveCount(0);
  await page.setViewportSize({ width: 1000, height: 800 });
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(panel(page)).toHaveCount(0);
  await page.keyboard.press("Alt+p");
  await expect(panel(page)).toBeVisible();
  // Too little room closes it only for as long as that lasts.
  await page.setViewportSize({ width: 1000, height: 800 });
  await expect(panel(page)).toHaveCount(0);
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(panel(page)).toBeVisible();
});

test("a press on a tag opens its panel, and the arrow keys do not", async ({ page }) => {
  await open(page, "tags", 1000, 800);
  await page.keyboard.press("ArrowDown");
  await expect(panel(page)).toHaveCount(0);
  await page.getByRole("row").nth(3).click();
  await expect(panel(page).getByLabel("Name")).toBeVisible();
  // Nothing of the list lies above it.
  await page.waitForTimeout(250);
  const covered = await panel(page).evaluate((element) => {
    const { x, y, width, height } = element.getBoundingClientRect();
    const steps = Array.from({ length: 24 }, (_, i) => (i + 0.5) / 24);
    return steps.flatMap((down) =>
      steps.filter((right) => {
        const top = document.elementFromPoint(x + 8 + right * (width - 16), y + down * height);
        return !element.contains(top);
      }),
    );
  });
  expect(covered).toEqual([]);
});

test("the rules of a batch rename float only when there is no room", async ({ page }) => {
  await open(page, "folder", 960, 800);
  await page.getByRole("row").nth(5).click();
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("F2");
  const list = page.getByRole("listbox");
  await expect(panel(page)).toHaveAttribute("data-place", "docked");
  expect((await boxOf(list)).right).toBeLessThan((await boxOf(panel(page))).x);
  await page.keyboard.press("Alt+p");
  await expect(panel(page)).toBeVisible();
  await page.setViewportSize({ width: 800, height: 600 });
  await expect(panel(page)).toHaveAttribute("data-place", "floating");
  await page.keyboard.press("Alt+p");
  await expect(panel(page)).toHaveCount(0);
  await page.keyboard.press("Alt+p");
  await expect(panel(page)).toBeVisible();
});

for (const [width, height] of [
  [800, 560],
  [960, 1040],
  [1100, 720],
  [1200, 760],
  [1280, 900],
  [1280, 720],
  [1440, 900],
  [1920, 1080],
] as const) {
  test(`names of drives and colors of tags are complete, ${width} × ${height}`, async ({
    page,
  }) => {
    await open(page, "recycleBin", width, height);
    const cut = await page.getByRole("radio").evaluateAll((cards) =>
      cards
        .flatMap((card) => [...card.querySelectorAll("span")])
        .filter((each) => each.scrollWidth > each.clientWidth && each.clientWidth > 0)
        .map(({ textContent }) => textContent),
    );
    expect(cut).toEqual([]);

    await open(page, "tags", width, height);
    await page.getByRole("row").nth(1).click();
    const line = await boxOf(panel(page).locator("hr"));
    const gray = await boxOf(panel(page).getByRole("radio").last());
    expect(gray.right).toBeLessThanOrEqual(line.right);
  });
}

test("the content ends where the layout says", async ({ page }) => {
  for (const [width, height, right] of [
    [1280, 720, 912],
    [1440, 900, 1016],
    [1920, 1080, 1428],
  ] as const) {
    await open(page, "recycleBin", width, height);
    expect((await boxOf(page.getByRole("radiogroup"))).right).toBe(right);
  }
});

test("the panel and the bar move as they come, and fade as they go", async ({ page }) => {
  await open(page, "recycleBin", 1440, 900);
  expect(await motionOf(page, "aside")).toEqual([]);
  // Slow enough to be looked at.
  const client = await page.context().newCDPSession(page);
  await client.send("Animation.enable");
  await client.send("Animation.setPlaybackRate", { playbackRate: 0.1 });
  await page.keyboard.press("Shift+ArrowDown");
  const footer = "[class*=footer][data-motion]";
  expect(await motionOf(page, footer)).toEqual([
    [expect.stringContaining("appear"), 180],
    [expect.stringContaining("rise"), 180],
  ]);
  await page.keyboard.press("Escape");
  expect(await motionOf(page, footer)).toEqual([[expect.stringContaining("disappear"), 120]]);
  await expect(page.locator(footer)).toHaveCount(0);
  await page.keyboard.press("Alt+p");
  expect(await motionOf(page, "aside")).toEqual([[expect.stringContaining("panel-out"), 120]]);
  await expect(panel(page)).toHaveCount(0);
  await page.keyboard.press("Alt+p");
  expect(await motionOf(page, "aside")).toEqual([[expect.stringContaining("panel-in"), 180]]);
});
