import { expect, type Page, test } from "@playwright/test";

test.use({ viewport: { width: 1440, height: 900 } });

const PICTURES = "D:\\工作\\秋季画册项目\\样片";
const MIXED = "D:\\工作\\秋季画册项目";

const open = (path: string, extra: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ page: "folder", path, lang: "zh-CN", theme: "light", view: "gallery", now: "2026-12-30T11:00:00", ...extra })}`;

const gallery = (page: Page) => page.getByRole("listbox");
const item = (page: Page, row: number) => page.locator(`#folder-row-${row}`);
const picture = (page: Page, row: number) => item(page, row).locator("img");
const selected = (page: Page) => page.getByRole("option", { selected: true });
const button = (page: Page, name: string) =>
  page.getByRole("toolbar", { name: "视图" }).getByRole("button", { name, exact: true });

/** Where an item stands in the window. Sizes that are read later must not change it. */
async function box(page: Page, row: number) {
  const found = await item(page, row).boundingBox();
  if (!found) throw new Error(`Row ${row} is not on the page`);
  return found;
}
const scrollTo = (page: Page, top: number) =>
  gallery(page).evaluate((element, position) => {
    element.closest("[data-scroll-area]")?.scrollTo(0, position);
  }, top);
const topOf = (page: Page) =>
  gallery(page).evaluate((element) => element.closest("[data-scroll-area]")?.scrollTop ?? 0);

async function start(page: Page, path = PICTURES, extra: Record<string, string> = {}) {
  await page.goto(open(path, extra));
  await expect(item(page, 0)).toBeVisible();
}

test("Ctrl 2 shows a folder as a gallery, and the selection stays", async ({ page }) => {
  await page.goto(open(PICTURES, { view: "list" }));
  await item(page, 1).click();
  await page.keyboard.press("Control+2");
  await expect(gallery(page)).toBeFocused();
  await expect(selected(page)).toHaveAccessibleName("吊桥.jpg");
  await expect(gallery(page)).toHaveAccessibleName("样片");
  await expect(item(page, 1)).toHaveAttribute("aria-setsize", "86");
  await page.keyboard.press("Control+1");
  await expect(page.getByRole("grid")).toBeFocused();
});

test("the tools are there only in the gallery, and the arrangements only for pictures", async ({
  page,
}) => {
  await start(page);
  const slider = page.getByRole("slider", { name: "缩略图大小" });
  await expect(slider).toBeVisible();
  await expect(button(page, "等高")).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Control+1");
  await expect(slider).toHaveCount(0);
  await expect(button(page, "等高")).toHaveCount(0);
  await page.goto(open(MIXED));
  await expect(slider).toBeVisible();
  await expect(button(page, "等高")).toHaveCount(0);
});

test("all rows of pictures end at the same edge", async ({ page }) => {
  await start(page);
  await expect(picture(page, 3)).toHaveAttribute("data-loaded");
  const { x, width } = (await gallery(page).boundingBox()) ?? { x: 0, width: 0 };
  const boxes = await page.getByRole("option").evaluateAll((all) =>
    all.map((each) => {
      const { top, right, height } = each.getBoundingClientRect();
      return { top, right, height };
    }),
  );
  const ends = new Map<number, number>();
  for (const { top, right } of boxes) ends.set(top, Math.max(ends.get(top) ?? 0, right));
  expect(ends.size).toBeGreaterThan(3);
  for (const end of [...ends.values()]) expect(end).toBeCloseTo(x + width, 0);
});

test("the arrow keys go through the rows and between them", async ({ page }) => {
  await start(page);
  await expect(gallery(page)).toBeFocused();
  await page.keyboard.press("ArrowRight");
  // The first key selects the item that the keyboard is at.
  await expect(item(page, 0)).toHaveAttribute("aria-selected", "true");
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowRight");
  await expect(item(page, 4)).toHaveAttribute("aria-selected", "true");
  expect((await box(page, 4)).y).toBeGreaterThan((await box(page, 0)).y);
  await page.keyboard.press("ArrowUp");
  await expect(item(page, 0)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("End");
  await expect(item(page, 85)).toBeInViewport({ ratio: 1 });
  await expect(gallery(page)).toHaveAttribute("aria-activedescendant", "folder-row-85");
  await page.keyboard.press("PageUp");
  await expect(selected(page)).toHaveCount(1);
  await expect(selected(page)).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("Home");
  await expect(item(page, 0)).toBeInViewport({ ratio: 1 });
  expect(await topOf(page)).toBe(0);
});

test("up and down stay in a column of the masonry", async ({ page }) => {
  await start(page, PICTURES, { arrangement: "masonry" });
  await item(page, 1).click();
  const { x } = await box(page, 1);
  for (let i = 0; i < 6; i++) {
    await page.keyboard.press("ArrowDown");
    await expect(selected(page)).toBeInViewport({ ratio: 1 });
    expect((await selected(page).boundingBox())?.x).toBe(x);
  }
});

test("Ctrl and the wheel change the size around the pointer", async ({ page }) => {
  await start(page, PICTURES, { rows: "600" });
  await scrollTo(page, 3000);
  await page.mouse.move(700, 450);
  const under = () =>
    page.evaluate(() => {
      const found = document.elementFromPoint(700, 450)?.closest<HTMLElement>("[data-row]");
      return Number(found?.dataset.row ?? -1);
    });
  // Not between two pictures.
  while ((await under()) < 0) await scrollTo(page, (await topOf(page)) + 20);
  const row = await under();
  const { width } = await box(page, row);
  await page.keyboard.down("Control");
  await page.mouse.wheel(0, -100);
  await expect.poll(async () => (await box(page, row)).width).toBeGreaterThan(width);
  const after = await box(page, row);
  expect(after.y).toBeLessThanOrEqual(450);
  expect(after.y + after.height).toBeGreaterThanOrEqual(450);
  await page.mouse.wheel(0, 100);
  await expect.poll(async () => (await box(page, row)).width).toBe(width);
  await page.keyboard.up("Control");
});

test("keys change the size within its limits, and Ctrl 0 returns to the usual one", async ({
  page,
}) => {
  await start(page, MIXED);
  const slider = page.getByRole("slider");
  await page.keyboard.press("Control+=");
  await expect(slider).toHaveAttribute("aria-valuetext", "第 4 档，共 5 档");
  for (let i = 0; i < 3; i++) await page.keyboard.press("Control+Shift++");
  await expect(slider).toHaveValue("4");
  for (let i = 0; i < 6; i++) await page.keyboard.press("Control+-");
  await expect(slider).toHaveValue("0");
  await page.keyboard.press("Control+0");
  await expect(slider).toHaveValue("2");
  // Kept for the next start.
  await page.keyboard.press("Control+-");
  await page.reload();
  await expect(slider).toHaveValue("1");
});

test("another arrangement keeps the selected picture in view", async ({ page }) => {
  await start(page, PICTURES, { rows: "600" });
  await scrollTo(page, 5000);
  const seen = page.getByRole("option").filter({ visible: true });
  await expect(picture(page, 100)).toBeAttached();
  await item(page, 100).click();
  await expect(seen.first()).toBeAttached();
  for (const name of ["瀑布流", "网格", "等高"]) {
    await button(page, name).click();
    await expect(button(page, name)).toHaveAttribute("aria-pressed", "true");
    await expect(item(page, 100)).toBeInViewport();
    await expect(selected(page)).toHaveCount(1);
  }
});

test("each folder keeps its arrangement", async ({ page }) => {
  await start(page, MIXED);
  await item(page, 3).dblclick();
  await button(page, "瀑布流").click();
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(item(page, 0)).toHaveAccessibleName("版式设计");
  await page.keyboard.press("Alt+ArrowRight");
  await expect(button(page, "瀑布流")).toHaveAttribute("aria-pressed", "true");
});

test("the way back leads to the same position", async ({ page }) => {
  await start(page, PICTURES, { rows: "800", arrangement: "masonry" });
  await scrollTo(page, 9000);
  await expect.poll(() => topOf(page)).toBeGreaterThan(8000);
  await page.waitForTimeout(400);
  const top = await topOf(page);
  const names = () =>
    page.getByRole("option").evaluateAll((all) =>
      all
        .filter((each) => {
          const { top, bottom } = each.getBoundingClientRect();
          return bottom > 200 && top < 800;
        })
        .map((each) => each.ariaLabel)
        .sort(),
    );
  const before = await names();
  await page.keyboard.press("Alt+ArrowUp");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("秋季画册项目");
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("样片");
  await expect.poll(() => topOf(page)).toBe(top);
  expect(await names()).toEqual(before);
});

for (const arrangement of ["rows", "masonry"]) {
  test(`${arrangement}: nothing in sight moves while sizes arrive`, async ({ page }) => {
    await start(page, PICTURES, { rows: "5000", arrangement, state: "sizes-slow" });
    // Position on the page of everything in sight, in every frame.
    const moved = await gallery(page).evaluate(async (element) => {
      const area = element.closest<HTMLElement>("[data-scroll-area]");
      if (!area) return ["no area"];
      const problems: string[] = [];
      let before = new Map<string, number>();
      const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
      for (let i = 0; i < 90; i++) {
        area.scrollTop += 60;
        await frame();
        const now = new Map<string, number>();
        const view = area.getBoundingClientRect();
        for (const each of element.querySelectorAll<HTMLElement>("[data-row]")) {
          const { top, bottom, left } = each.getBoundingClientRect();
          if (bottom < view.top || top > view.bottom) continue;
          now.set(each.id, Math.round(top + area.scrollTop) * 10_000 + Math.round(left));
        }
        for (const [id, place] of now) {
          const last = before.get(id);
          if (last !== undefined && last !== place) problems.push(`${id} in frame ${i}`);
        }
        if (now.size === 0) problems.push(`nothing in frame ${i}`);
        before = now;
      }
      return problems;
    });
    expect(moved).toEqual([]);
  });
}

test("sizes that arrive after a jump leave the first picture in its place", async ({ page }) => {
  await start(page, PICTURES, { rows: "5000", state: "sizes-slow" });
  await scrollTo(page, 100_000);
  const first = async () =>
    page.getByRole("option").evaluateAll((all) => {
      const top = document.querySelector("main [data-scroll-area]")?.getBoundingClientRect().top;
      const found = all
        .map((each) => ({ id: each.id, top: each.getBoundingClientRect().top }))
        .filter((each) => each.top >= (top ?? 0))
        .sort((a, b) => a.top - b.top || a.id.localeCompare(b.id));
      return found[0];
    });
  await expect.poll(first).toBeDefined();
  const before = await first();
  if (!before) throw new Error("Nothing is on the page");
  const shown = page.locator(`#${before.id}`);
  await expect(shown.locator("img")).toHaveAttribute("data-loaded");
  await page.waitForTimeout(1500);
  expect(Math.abs(((await shown.boundingBox())?.y ?? 0) - before.top)).toBeLessThan(2);
});

test("pictures that cannot be shown say so, and keep their place", async ({ page }) => {
  await start(page, PICTURES, { state: "broken" });
  const broken = item(page, 1);
  await expect(broken.locator("svg")).toBeVisible();
  await expect(broken.locator("img")).toHaveCount(0);
  await expect(broken).toContainText("吊桥.jpg");
  await broken.locator("svg").hover();
  await expect(page.getByText("无法预览此文件，文件可能已损坏或不完整。")).toBeVisible();
  await expect(picture(page, 0)).toHaveAttribute("data-loaded");
});

test("without sizes the pictures of a folder are still there as files", async ({ page }) => {
  await start(page, PICTURES, { state: "sizes-fail" });
  await expect(item(page, 0)).toContainText("湖湾倒影.jpg");
  const { width, height } = await box(page, 1);
  expect(width / height).toBeCloseTo(1.5, 1);
});

test("the bar with the name is on the only selected picture and under the pointer", async ({
  page,
}) => {
  await start(page);
  const bar = (row: number) => item(page, row).getByText(".jpg", { exact: true });
  await expect(bar(0)).toHaveCount(0);
  await item(page, 0).click();
  await item(page, 2).hover();
  await expect(bar(0)).toBeVisible();
  await expect(bar(2)).toBeVisible();
  await item(page, 2).click({ modifiers: ["Control"] });
  await page.mouse.move(10, 500);
  await expect(bar(0)).toHaveCount(0);
  await expect(bar(2)).toHaveCount(0);
  await expect(selected(page)).toHaveCount(2);
});

test("a small window has the sizes in a menu", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await start(page);
  await expect(page.getByRole("slider")).toHaveCount(0);
  const { width } = await box(page, 0);
  await button(page, "更多操作").click();
  await page.getByRole("menuitem", { name: "放大缩略图" }).click();
  await expect.poll(async () => (await box(page, 0)).width).toBeGreaterThan(width);
});

test("the keyboard ring shows where Ctrl and the arrows are", async ({ page }) => {
  await start(page, MIXED);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Control+ArrowRight");
  await expect(item(page, 0)).toHaveAttribute("aria-selected", "true");
  const ring = await item(page, 1).evaluate(
    (element) => getComputedStyle(element, "::after").borderTopWidth,
  );
  expect(ring).toBe("2px");
  await page.keyboard.press("Control+Space");
  await expect(selected(page)).toHaveCount(2);
});

test("while the scroll bar is dragged, there are always pictures in sight", async ({ page }) => {
  await start(page, PICTURES, { rows: "5000", arrangement: "masonry" });
  await gallery(page).evaluate((element) => {
    const area = element.closest("[data-scroll-area]");
    const empty: number[] = [];
    const look = () => {
      const view = area?.getBoundingClientRect();
      const seen = [...element.querySelectorAll("[data-row]")].filter((each) => {
        const { top, bottom } = each.getBoundingClientRect();
        return view && top < view.bottom && bottom > view.top;
      });
      // Five columns, and at least two items in each.
      if (seen.length < 10) empty.push(area?.scrollTop ?? 0);
      requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
    Object.assign(window, { empty });
  });
  const bar = await page.locator('[data-scroll-area] + [aria-hidden="true"]').boundingBox();
  if (!bar) throw new Error("No scroll bar");
  const x = bar.x + bar.width / 2;
  await page.mouse.move(x, bar.y + 5);
  await page.mouse.down();
  await page.mouse.move(x, bar.y + bar.height * 0.8, { steps: 40 });
  await page.mouse.up();
  expect(await topOf(page)).toBeGreaterThan(50_000);
  expect(await page.evaluate(() => (window as unknown as { empty: number[] }).empty)).toEqual([]);
});
