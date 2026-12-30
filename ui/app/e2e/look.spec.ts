import { expect, type Page, test } from "@playwright/test";

const open = (extra: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ page: "folder", path: "D:\\工作", lang: "zh-CN", theme: "light", ...extra })}`;

const windows = [
  { width: 1440, height: 900 },
  { width: 1200, height: 760 },
  { width: 960, height: 1040 },
  { width: 720, height: 480 },
];

for (const { width, height } of windows) {
  test(`the outlines of rows stand where the rows appear, ${width} × ${height}`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height });
    await page.goto(open({ state: "slow" }));
    await expect(page.getByText("正在读取")).toBeVisible();
    const outline = await page.evaluate(() => {
      const blocks = [...document.querySelectorAll("[class*=placeholder] [class*=block]")];
      const [icon, name, modified, size, next] = blocks.map((each) => each.getBoundingClientRect());
      if (!icon || !name || !modified || !size || !next) throw new Error("No outlines");
      return {
        middle: icon.y + icon.height / 2,
        rowHeight: next.y - icon.y,
        icon: icon.x,
        name: name.x,
        modified: modified.x,
        size: size.right,
      };
    });
    await page.locator("#folder-row-1").waitFor();
    const real = await page.evaluate(() => {
      const box = (selector: string) => {
        const found = document.querySelector(selector)?.getBoundingClientRect();
        if (!found) throw new Error(`No ${selector}`);
        return found;
      };
      const row = box("#folder-row-0");
      return {
        middle: row.y + row.height / 2,
        rowHeight: box("#folder-row-1").y - row.y,
        icon: box("#folder-row-0 [data-glyph]").x,
        name: box("#folder-row-0 [data-tip]").x,
        modified: box("#folder-row-0 > :nth-child(2)").x,
        size: box("#folder-row-0 > :nth-child(3)").right,
      };
    });
    expect(outline).toEqual(real);
  });
}

test("the outlines of rows do not answer to the pointer", async ({ page }) => {
  await page.goto(open({ state: "opening" }));
  const block = page.locator("[class*=placeholder] [class*=block]").first();
  const box = await block.boundingBox();
  if (!box) throw new Error("No outlines");
  await page.mouse.move(box.x + 80, box.y + box.height / 2);
  const background = await block.evaluate((element) => {
    const row = element.closest("[class*=row]");
    return row && getComputedStyle(row).backgroundColor;
  });
  expect(background).toBe("rgba(0, 0, 0, 0)");
});

/** Title of a message in place of rows. */
const message = (page: Page) =>
  page.locator("[data-scroll-area]").getByRole("heading", { level: 2 });
/** How far the content of the page is higher than its visible part. */
const overflow = (page: Page) =>
  page.locator("[data-scroll-area]").evaluate((view) => view.scrollHeight - view.clientHeight);

for (const lang of ["zh-CN", "en"]) {
  for (const state of ["empty", "error", "offline"]) {
    test(`a small window shows all of a folder without rows, ${state} ${lang}`, async ({
      page,
    }) => {
      await page.setViewportSize({ width: 720, height: 480 });
      await page.goto(open({ state, lang }));
      await message(page).waitFor();
      expect(await overflow(page)).toBe(0);
      for (const button of await page.locator("[data-scroll-area] button").all()) {
        await expect(button).toBeInViewport({ ratio: 1 });
      }
    });
  }
}

test("a message stands a little above the middle of a large window", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(open({ state: "empty" }));
  const [above, below] = await message(page).evaluate((element) => {
    const state = element.parentElement;
    const [first, last] = [state?.firstElementChild, state?.lastElementChild];
    if (!state || !first || !last) throw new Error("No message");
    const box = state.getBoundingClientRect();
    return [
      first.getBoundingClientRect().top - box.top,
      box.bottom - last.getBoundingClientRect().bottom,
    ] as const;
  });
  expect(below - above).toBeCloseTo(52, 0);
});

test("the sidebar covers the page while it leaves", async ({ page }) => {
  await page.goto(open());
  await page.locator("#folder-row-0").waitFor();
  await page.addStyleTag({ content: ":root { --motion-normal: 1s !important; }" });
  await page.keyboard.press("Control+b");
  const opacity = await page.evaluate(async () => {
    const values: string[] = [];
    const sidebar = document.querySelector("div:has(> nav[data-area=sidebar])");
    if (!sidebar) throw new Error("No sidebar");
    while (sidebar.checkVisibility() && values.length < 1000) {
      values.push(getComputedStyle(sidebar).opacity);
      await new Promise(requestAnimationFrame);
    }
    return values;
  });
  expect(opacity.length).toBeGreaterThan(5);
  expect(new Set(opacity)).toEqual(new Set(["1"]));
});

/** Opacity of the sidebar in every frame until it is gone. */
const opacityUntilGone = (page: Page, selector: string) =>
  page.evaluate(async (wanted) => {
    const values = new Set<string>();
    const sidebar = document.querySelector(wanted);
    if (!sidebar) throw new Error("No sidebar");
    for (let i = 0; sidebar.checkVisibility() && i < 1000; i++) {
      values.add(getComputedStyle(sidebar).opacity);
      await new Promise(requestAnimationFrame);
    }
    return [...values];
  }, selector);

test("the sidebar covers the page also when it leaves before it was open", async ({ page }) => {
  await page.goto(open());
  await page.locator("#folder-row-0").waitFor();
  await page.keyboard.press("Control+b");
  await expect(page.locator("div:has(> nav[data-area=sidebar])")).toBeHidden();
  await page.addStyleTag({ content: ":root { --motion-normal: 1s !important; }" });
  await page.keyboard.press("Control+b");
  await page.waitForTimeout(200);
  await page.keyboard.press("Control+b");
  expect(await opacityUntilGone(page, "div:has(> nav[data-area=sidebar])")).toEqual(["1"]);
});

test("the floating sidebar covers the page while it comes and goes", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 1040 });
  await page.goto(open());
  await page.locator("#folder-row-0").waitFor();
  await page.addStyleTag({ content: ":root { --motion-normal: 1s !important; }" });
  await page.keyboard.press("Control+b");
  await expect(page.locator("dialog")).toHaveCSS("opacity", "1", { timeout: 100 });
  await page.waitForTimeout(300);
  await page.keyboard.press("Escape");
  expect(await opacityUntilGone(page, "dialog")).toEqual(["1"]);
});

test("high contrast shows where buttons and tabs end", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await page.goto(open({ state: "error" }));
  const retry = page.getByRole("button", { name: "重试" });
  await expect(retry).toHaveCSS("border-top-style", "solid");
  await page.mouse.move(0, 0);
  const tab = page.getByRole("tab", { selected: true });
  await expect(tab.locator("..")).toHaveCSS("outline-style", "solid");
  await expect(tab).toHaveCSS("outline-style", "none");
});

test("high contrast outlines the place that a folder belongs to", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await page.goto(open());
  const here = page.locator("[data-area=sidebar] [aria-current=location]");
  await expect(here).toHaveCSS("outline-style", "solid");
});

test("the text of a tab has the same space on both sides", async ({ page }) => {
  await page.goto(open({ path: "D:\\工作\\一个名称很长以至于标签页放不下的文件夹" }));
  await page.locator("#folder-row-0").waitFor();
  await page.keyboard.press("Control+t");
  const [left, right] = await page.locator("[role=tab][aria-selected=false]").evaluate((tab) => {
    const box = tab.parentElement?.getBoundingClientRect();
    const [icon, title] = [tab.firstElementChild, tab.lastElementChild];
    if (!box || !icon || !title) throw new Error("No tab");
    return [
      icon.getBoundingClientRect().left - box.left,
      box.right - title.getBoundingClientRect().right,
    ] as const;
  });
  expect(right).toBe(left);
});

test("high contrast tells the keyboard from the current place", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await page.goto(open());
  const here = page.locator("[data-area=sidebar] [aria-current=location]");
  await expect(here).toHaveCSS("outline-width", "1px");
  await page.getByRole("grid").waitFor();
  await page.keyboard.press("F6");
  await expect(here).toBeFocused();
  await expect(here).toHaveCSS("outline-width", "2px");
});

test("high contrast shows where the floating sidebar ends", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await page.setViewportSize({ width: 960, height: 1040 });
  await page.goto(open());
  await page.locator("#folder-row-0").waitFor();
  await page.keyboard.press("Control+b");
  await expect(page.getByRole("dialog")).toHaveCSS("outline-style", "solid");
});

test("the sidebar is hidden only after it has left completely", async ({ page }) => {
  await page.goto(open());
  await page.locator("#folder-row-0").waitFor();
  await page.addStyleTag({ content: ":root { --motion-normal: 500ms !important; }" });
  await page.keyboard.press("Control+b");
  const right = await page.evaluate(async () => {
    const sidebar = document.querySelector("div:has(> nav[data-area=sidebar])");
    if (!sidebar) throw new Error("No sidebar");
    let last = Number.POSITIVE_INFINITY;
    for (let i = 0; sidebar.checkVisibility() && i < 1000; i++) {
      last = sidebar.getBoundingClientRect().right;
      await new Promise(requestAnimationFrame);
    }
    return last;
  });
  expect(right).toBeLessThan(1);
});

test("high contrast keeps the drawing of an empty folder", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await page.goto(open({ state: "empty" }));
  await message(page).waitFor();
  const front = page.locator("[data-scroll-area] svg + [class*=front]");
  await expect(front).toHaveCSS("background-image", /gradient/);
});

for (const theme of ["light", "dark"]) {
  test(`the banner of a stopped reading stands out from the page, ${theme}`, async ({ page }) => {
    await page.goto(open({ state: "stopped", theme }));
    const color = (of: string) =>
      page.locator(of).evaluate((element) => getComputedStyle(element).backgroundColor);
    await page.getByRole("alert").waitFor();
    const levels = (text: string) => (text.match(/\d+/g) ?? []).slice(0, 3).map(Number);
    const [banner, behind] = [await color("[role=alert]"), await color("[data-scroll-area]")];
    const apart = levels(banner).map((level, i) => Math.abs(level - (levels(behind)[i] ?? 0)));
    expect(Math.min(...apart)).toBeGreaterThanOrEqual(12);
  });
}
