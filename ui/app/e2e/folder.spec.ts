import { expect, type Page, test } from "@playwright/test";

const open = (extra: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ page: "folder", path: "D:\\工作", lang: "zh-CN", ...extra })}`;

/** Element that scrolls. */
const scrollerOf = (page: Page) => page.getByRole("grid").locator("..");
const row = (page: Page, name: string) => page.getByRole("row", { name });
const selected = (page: Page) => page.locator('[role="row"][aria-selected="true"]');

test("the keyboard moves through a folder of 100,000 items", async ({ page }) => {
  await page.goto(open({ rows: "100000" }));
  await expect(page.getByText("100,000 个项目")).toBeVisible();
  const grid = page.getByRole("grid");
  await grid.focus();
  await page.keyboard.press("End");
  await expect(grid).toHaveAttribute("aria-activedescendant", "folder-row-99999");
  await expect(page.locator("#folder-row-99999")).toBeInViewport();
  await page.keyboard.press("Home");
  await expect(page.locator("#folder-row-0")).toBeInViewport();
});

test("the scroll bar shows how much there is before anything is scrolled", async ({ page }) => {
  const measure = () =>
    scrollerOf(page).evaluate((view) => {
      const bar = view.nextElementSibling;
      const thumb = bar?.firstElementChild;
      if (!bar || !thumb) throw new Error("No scroll bar");
      const expected = (bar.clientHeight * view.clientHeight) / view.scrollHeight;
      return { track: bar.clientHeight, thumb: thumb.clientHeight, expected };
    });
  await page.setViewportSize({ width: 1200, height: 1600 });
  await page.goto(open());
  await expect(page.getByRole("row")).not.toHaveCount(0);
  expect((await measure()).track).toBe(0);
  // Now there is something to scroll.
  await page.setViewportSize({ width: 1200, height: 420 });
  await expect.poll(async () => (await measure()).track).toBeGreaterThan(200);
  const { thumb, expected } = await measure();
  expect(expected).toBeGreaterThan(40);
  expect(Math.abs(thumb - expected)).toBeLessThan(1.5);
});

test("scrolling reuses rows instead of creating elements", async ({ page }) => {
  await page.goto(open({ rows: "100000" }));
  // The rows outside the window follow after the first picture.
  await expect.poll(() => page.locator('[id^="folder-row"]').count()).toBeGreaterThan(30);
  const result = await page.evaluate(async () => {
    const scroller = document.querySelector('[role="grid"]')?.parentElement;
    if (!scroller) throw new Error("No list");
    let added = 0;
    const observer = new MutationObserver((records) => {
      for (const record of records) added += record.addedNodes.length;
    });
    const row = document.querySelector('[role="row"][id]');
    const rows = row?.parentElement?.parentElement;
    if (!rows) throw new Error("No rows");
    const before = rows.childElementCount;
    observer.observe(rows, { childList: true });
    for (let i = 0; i < 60; i++) {
      scroller.scrollTop += 400;
      await new Promise(requestAnimationFrame);
    }
    observer.disconnect();
    return { added, before, after: rows.childElementCount };
  });
  // The list grows once, when content appears above the visible part.
  expect(result.added).toBeLessThanOrEqual(25);
  expect(result.after).toBeLessThan(90);
});

test("the keyboard opens folders and returns to the same item", async ({ page }) => {
  await page.goto(open());
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("归档");
  await page.keyboard.press("Alt+ArrowUp");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("工作");
  await expect(selected(page)).toContainText("归档");
  await page.keyboard.press("Backspace");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("归档");
  await page.keyboard.press("Backspace");
  await expect(selected(page)).toContainText("归档");
  await page.keyboard.press("Alt+ArrowUp");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Data (D:)");
});

test("several files can be selected with the mouse and the keyboard", async ({ page }) => {
  await page.goto(open());
  await row(page, "采访录音").click();
  await row(page, "封面设计").click({ modifiers: ["Shift"] });
  await expect(selected(page)).toHaveCount(3);
  await row(page, "图片清单").click({ modifiers: ["Control"] });
  await row(page, "封面备选").click({ modifiers: ["Control"] });
  await expect(selected(page)).toHaveCount(3);
  await page.keyboard.press("Escape");
  await expect(selected(page)).toHaveCount(0);

  await page.keyboard.press("Home");
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Shift+ArrowDown");
  await expect(selected(page)).toHaveCount(3);
  await page.keyboard.press("Control+ArrowDown");
  await page.keyboard.press("Control+ArrowDown");
  await page.keyboard.press("Control+Space");
  await expect(selected(page)).toHaveCount(4);
  await page.keyboard.press("Control+a");
  await expect(page.getByText("已选择 16 个")).toBeVisible();
});

test("selecting everything in a large folder is instant", async ({ page }) => {
  await page.goto(open({ rows: "100000" }));
  await page.locator("#folder-row-0").waitFor();
  const ms = await page.evaluate(() => {
    const start = performance.now();
    dispatchEvent(new KeyboardEvent("keydown", { key: "a", code: "KeyA", ctrlKey: true }));
    return performance.now() - start;
  });
  await expect(page.getByText("已选择 100,000 个")).toBeVisible();
  expect(ms).toBeLessThan(50);
});

test("column headings sort, and the selection stays with its file", async ({ page }) => {
  await page.goto(open());
  await row(page, "封面设计").click();
  const size = page.getByRole("columnheader", { name: "大小" });
  await size.getByRole("button").click();
  await expect(size).toHaveAttribute("aria-sort", "descending");
  await expect(page.locator("#folder-row-4")).toContainText("印刷素材");
  await expect(selected(page)).toContainText("封面设计");
  await size.getByRole("button").press("Enter");
  await expect(size).toHaveAttribute("aria-sort", "ascending");
  await expect(page.locator("#folder-row-4")).toContainText("拍摄脚本");
});

test("the selection stays with its file when a refresh changes the folder", async ({ page }) => {
  await page.goto(open({ state: "changing" }));
  await row(page, "封面设计").click();
  await page.keyboard.press("F5");
  await expect(row(page, "新增文件")).toBeVisible();
  await expect(row(page, "《山与水》")).toHaveCount(0);
  await expect(selected(page)).toHaveCount(1);
  await expect(selected(page)).toContainText("封面设计");
});

test("the button of an error has the keyboard, whichever key was used before", async ({ page }) => {
  await page.goto(open({ state: "gone" }));
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("F5");
  await expect(page.getByRole("button", { name: "打开上级文件夹" })).toBeFocused();
});

test("refreshing a folder that is gone says so and keeps the path", async ({ page }) => {
  await page.goto(open({ state: "gone" }));
  await page.locator("#folder-row-0").waitFor();
  await page.keyboard.press("F5");
  await expect(page.getByRole("alert")).toContainText("找不到此文件夹");
  await expect(page.getByRole("grid")).toHaveCount(0);
  await expect(page.getByRole("navigation", { name: "路径" })).toContainText("工作");
});

test("a folder that could not be opened can be tried again", async ({ page }) => {
  await page.goto(open({ state: "offline" }));
  await expect(page.getByRole("alert")).toContainText("无法连接到此位置");
  await page.getByRole("button", { name: "重试" }).click();
  await expect(page.locator("#folder-row-0")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a slow folder shows its own title and never the rows of another", async ({ page }) => {
  await page.goto(open({ state: "slow" }));
  await expect(page.getByText("正在读取")).toBeVisible();
  await page.locator("#folder-row-1").dblclick();
  // Until the wait is noticeable, the previous folder stays complete.
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("工作");
  await expect(page.getByText("正在读取")).toBeVisible();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("归档");
  await expect(page.getByRole("grid")).toHaveCount(0);
  await expect(page.getByRole("grid", { name: "归档" })).toBeVisible();
});

test("another folder starts at the top, and going back restores the position", async ({ page }) => {
  await page.goto(open({ rows: "1000" }));
  await page.locator("#folder-row-0").waitFor();
  const top = () => scrollerOf(page).evaluate((view) => view.scrollTop);
  await scrollerOf(page).evaluate((view) => view.scrollTo({ top: 6000 }));
  await page.getByRole("button", { name: "Data (D:) 412 GB" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Data (D:)");
  expect(await top()).toBe(0);
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("工作");
  expect(await top()).toBe(6000);
  await page.keyboard.press("Home");
  await expect.poll(top).toBe(0);
});

const topOf = (page: Page) => scrollerOf(page).evaluate((view) => view.scrollTop);

/** Rows that are visible below the column headings. */
const visibleRows = (page: Page) =>
  page.evaluate(() => {
    const heading = document.querySelector('[role="columnheader"]')?.parentElement;
    const view = document.querySelector("[data-scroll-area]")?.getBoundingClientRect();
    const top = heading?.getBoundingClientRect().bottom ?? 0;
    return [...document.querySelectorAll('[id^="folder-row"]')]
      .map((row) => ({ index: Number(row.id.slice(11)), box: row.getBoundingClientRect() }))
      .filter(({ box }) => box.bottom > top && box.top < (view?.bottom ?? 0))
      .map(({ index }) => index)
      .sort((a, b) => a - b);
  });

test("another window height keeps the first visible row in place", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 850 });
  await page.goto(open({ rows: "1000" }));
  await page.locator("#folder-row-0").waitFor();
  await page.keyboard.press("ArrowDown");
  await scrollerOf(page).evaluate((view) => view.scrollTo({ top: 6000 }));
  await expect.poll(async () => (await visibleRows(page))[0]).toBeGreaterThan(100);
  const [first = 0] = await visibleRows(page);
  for (const height of [760, 850]) {
    await page.setViewportSize({ width: 1200, height });
    await expect
      .poll(async () => Math.abs(((await visibleRows(page))[0] ?? 0) - first))
      .toBeLessThan(2);
  }
  await page.setViewportSize({ width: 1000, height: 850 });
  expect(await topOf(page)).toBeGreaterThan(5000);
});

test("a double-click opens the row under the pointer after a small scroll", async ({ page }) => {
  await page.goto(open({ rows: "1000" }));
  await page.locator("#folder-row-0").waitFor();
  await scrollerOf(page).evaluate((view) => view.scrollTo({ top: 40 }));
  const box = await page.locator("#folder-row-0").boundingBox();
  if (!box) throw new Error("No row");
  const at = [box.x + 100, box.y + box.height / 2] as const;
  await page.mouse.click(...at);
  expect(await topOf(page)).toBe(40);
  await page.mouse.dblclick(...at);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("版式设计");
});

test("going back restores all selected items and the current one", async ({ page }) => {
  await page.goto(open());
  await row(page, "封面设计").click();
  await row(page, "图片清单").click({ modifiers: ["Control"] });
  const current = await page.getByRole("grid").getAttribute("aria-activedescendant");
  await page.getByRole("button", { name: "Data (D:) 412 GB" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Data (D:)");
  await expect(selected(page)).toHaveCount(0);
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(selected(page)).toHaveCount(2);
  await expect(page.getByText("已选择 2 个")).toBeVisible();
  await expect(page.getByRole("grid")).toHaveAttribute("aria-activedescendant", current ?? "");
});

test("arrow keys go on after a press on the title, a heading or a button", async ({ page }) => {
  await page.goto(open());
  await row(page, "封面设计").click();
  const press = {
    title: () => page.getByRole("heading", { level: 1 }).click(),
    heading: () => page.getByRole("columnheader", { name: "修改日期" }).getByRole("button").click(),
    button: () => page.getByRole("button", { name: "刷新" }).click(),
  };
  for (const click of Object.values(press)) {
    await click();
    await expect(page.locator("[data-page-focus]")).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(selected(page)).toHaveCount(1);
  }
});

test("Enter opens only an item that can be seen to be chosen", async ({ page }) => {
  await page.goto(open());
  const heading = page.getByRole("heading", { level: 1 });
  await expect(page.getByRole("grid")).toBeFocused();
  const outline = () =>
    page.locator("#folder-row-0").evaluate((item) => getComputedStyle(item).outlineStyle);
  expect(await outline()).toBe("none");
  await page.keyboard.press("Enter");
  await expect(heading).toHaveText("工作");
  // The keyboard is in use now, so the current item is marked and the next press opens it.
  await expect.poll(outline).toBe("solid");
  await page.keyboard.press("Enter");
  await expect(heading).toHaveText("版式设计");
  await expect.poll(outline).toBe("solid");
});

test("the keyboard goes on from the selected file after sorting", async ({ page }) => {
  await page.goto(open());
  await row(page, "封面设计").click();
  await page.getByRole("columnheader", { name: "大小" }).getByRole("button").click();
  await expect(page.locator("#folder-row-4")).toContainText("印刷素材");
  const at = Number((await selected(page).getAttribute("id"))?.slice(11));
  await expect(page.getByRole("grid")).toHaveAttribute("aria-activedescendant", `folder-row-${at}`);
  await page.keyboard.press("ArrowDown");
  await expect(page.locator(`#folder-row-${at + 1}`)).toHaveAttribute("aria-selected", "true");
});

test("after a refresh, the keyboard goes on and files that are gone leave the selection", async ({
  page,
}) => {
  await page.goto(open({ state: "changing" }));
  await row(page, "《山与水》").click();
  await row(page, "封面设计").click({ modifiers: ["Control"] });
  await expect(page.getByText("已选择 2 个")).toBeVisible();
  await page.keyboard.press("F5");
  await expect(page.getByText("已选择 1 个")).toBeVisible();
  const at = await selected(page).getAttribute("id");
  await expect(page.getByRole("grid")).toHaveAttribute("aria-activedescendant", at ?? "");
});

test("column headings stay at the top, above the rows", async ({ page }) => {
  await page.goto(open({ rows: "1000" }));
  await page.locator("#folder-row-0").waitFor();
  await scrollerOf(page).evaluate((view) => view.scrollTo({ top: 3000 }));
  const distance = await page.evaluate(() => {
    const heading = document.querySelector('[role="columnheader"]')?.parentElement;
    const view = document.querySelector("[data-scroll-area]");
    if (!heading || !view) throw new Error("No list");
    return heading.getBoundingClientRect().top - view.getBoundingClientRect().top;
  });
  expect(distance).toBe(0);
  // Moving up brings a row below the headings, not behind them.
  await page.keyboard.press("Home");
  await page.keyboard.press("PageDown");
  await page.keyboard.press("PageDown");
  for (let i = 0; i < 30; i++) await page.keyboard.press("ArrowUp");
  const current = await page.getByRole("grid").getAttribute("aria-activedescendant");
  const [heading, item] = await Promise.all([
    page.getByRole("columnheader").first().locator("..").boundingBox(),
    page.locator(`#${current}`).boundingBox(),
  ]);
  expect(item?.y).toBeGreaterThanOrEqual((heading?.y ?? 0) + (heading?.height ?? 0));
});

test("the arrow of a heading shows the direction that a click leads to", async ({ page }) => {
  await page.goto(open());
  for (const [name, direction] of [
    ["修改日期", "descending"],
    ["名称", "ascending"],
    ["大小", "descending"],
  ] as const) {
    const heading = page.getByRole("columnheader", { name });
    const up = () => heading.locator("svg").getAttribute("data-up");
    const before = await up();
    await heading.getByRole("button").click();
    await expect(heading).toHaveAttribute("aria-sort", direction);
    expect(await up()).toBe(before);
  }
});

test("rows do not move when reading ends", async ({ page }) => {
  const topOfRows = async (state: string) => {
    await page.goto(open({ state }));
    return (await page.locator("#folder-row-0").boundingBox())?.y;
  };
  const reading = await topOfRows("loading");
  await expect(page.getByText("正在读取，已读取 16 个项目")).toBeVisible();
  expect(await topOfRows("")).toBe(reading);
});

test("a folder that is gone offers its parent first", async ({ page }) => {
  await page.goto(open({ state: "gone" }));
  await page.locator("#folder-row-0").waitFor();
  await page.getByRole("button", { name: "刷新" }).click();
  const actions = page.getByRole("alert").getByRole("button");
  await expect(actions).toHaveText(["打开上级文件夹", "重试"]);
  await actions.first().click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Data (D:)");
});

test("dragging the scroll bar always shows rows", async ({ page }) => {
  await page.goto(open({ rows: "100000", theme: "light" }));
  await page.locator("#folder-row-0").waitFor();
  const box = await scrollerOf(page).boundingBox();
  if (!box) throw new Error("No list");
  const session = await page.context().newCDPSession(page);
  const frames: string[] = [];
  session.on("Page.screencastFrame", ({ data, sessionId }) => {
    frames.push(data);
    void session.send("Page.screencastFrameAck", { sessionId });
  });
  await session.send("Page.startScreencast", { format: "jpeg", quality: 60 });
  const x = box.x + box.width - 8;
  await page.mouse.move(x, box.y + 16);
  await page.mouse.down();
  for (let i = 1; i <= 25; i++) {
    await page.mouse.move(x, box.y + 16 + i * 12);
    await page.waitForTimeout(30);
  }
  await page.mouse.up();
  await session.send("Page.stopScreencast");
  expect(await scrollerOf(page).evaluate((view) => view.scrollTop)).toBeGreaterThan(1_000_000);

  // Names are dark on white, so a frame without rows has no dark pixels in their column.
  const blank = await page.evaluate(
    async ({ frames, box }) => {
      let count = 0;
      for (const frame of frames) {
        const picture = await fetch(`data:image/jpeg;base64,${frame}`);
        const image = await createImageBitmap(await picture.blob());
        const scale = image.width / innerWidth;
        const context = new OffscreenCanvas(image.width, image.height).getContext("2d");
        if (!context) throw new Error("No canvas");
        context.drawImage(image, 0, 0);
        const { data } = context.getImageData(
          (box.x + 60) * scale,
          (box.y + 200) * scale,
          200 * scale,
          300 * scale,
        );
        let dark = 0;
        for (let i = 0; i < data.length; i += 4) if ((data[i] ?? 255) < 120) dark++;
        if (dark < 50) count++;
      }
      return count;
    },
    { frames, box },
  );
  expect(frames.length).toBeGreaterThan(10);
  expect(blank).toBe(0);
});

test("a folder that is not on screen is let go", async ({ page }) => {
  await page.goto(open({ state: "no-locations" }));
  await page.locator("#folder-row-0").waitFor();
  const handled = () =>
    page.evaluate(() => {
      // Not F5, which other pages have too.
      const init = { key: "a", code: "KeyA", ctrlKey: true, cancelable: true };
      const event = new KeyboardEvent("keydown", init);
      return !dispatchEvent(event);
    });
  expect(await handled()).toBe(true);
  // Without locations, a new tab has no folder to show.
  await page.keyboard.press("Control+t");
  await expect(page.getByRole("grid")).toHaveCount(0);
  expect(await handled()).toBe(false);
});

test("switching tabs draws the rows of the other folder", async ({ page }) => {
  await page.goto(open());
  await page.locator("#folder-row-0").waitFor();
  await page.keyboard.press("Control+t");
  await expect(page.getByRole("tab")).toHaveCount(2);
  await page.getByRole("button", { name: "Data (D:) 412 GB" }).click();
  await expect(page.getByRole("heading", { level: 1 })).not.toHaveText("工作");
  await expect(page.locator("#folder-row-0")).toBeVisible();
  await page.keyboard.press("Control+Tab");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("工作");
  await expect(page.locator("#folder-row-0")).toBeVisible();
});

/** Path of the folder on screen, which tells folders with the same name apart. */
const pathOf = (page: Page) =>
  page.locator("[data-area=page] nav [aria-current=page]").getAttribute("title");

test("holding Enter opens one folder only", async ({ page }) => {
  await page.goto(open());
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.down("Enter");
  await expect(page.getByRole("heading", { level: 1 })).not.toHaveText("工作");
  const path = await pathOf(page);
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  for (let i = 0; i < 5; i++) await page.keyboard.down("Enter");
  await page.waitForTimeout(200);
  expect(await pathOf(page)).toBe(path);
  await page.keyboard.up("Enter");
});

test("holding Enter does not press the button of the page that it leads to", async ({ page }) => {
  await page.goto(open({ state: "gone" }));
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("F5");
  const up = page.getByRole("button", { name: "打开上级文件夹" });
  await expect(up).toBeFocused();
  const session = await page.context().newCDPSession(page);
  const key = { key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 };
  for (let i = 0; i < 3; i++) {
    await session.send("Input.dispatchKeyEvent", { type: "keyDown", autoRepeat: true, ...key });
  }
  await session.send("Input.dispatchKeyEvent", { type: "keyUp", ...key });
  await page.waitForTimeout(200);
  await expect(up).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("grid")).toBeFocused();
});

test("the list has the keyboard again after an error above it is gone", async ({ page }) => {
  await page.goto(open({ state: "interrupted" }));
  const retry = page.getByRole("button", { name: "重试" });
  await expect(retry).toBeVisible();
  await expect(page.locator("#folder-row-0")).toBeVisible();
  await retry.focus();
  await page.keyboard.press("Enter");
  await expect(retry).toHaveCount(0);
  await expect(page.getByRole("grid")).toBeFocused();
});

test("a press beside an error does not mark its button", async ({ page }) => {
  await page.goto(open({ state: "error" }));
  const retry = page.getByRole("button", { name: "重试" });
  await expect(retry).toBeVisible();
  await page.getByRole("heading", { level: 1 }).click();
  await expect(retry).not.toBeFocused();
});

test("a jump draws only the rows in view, and the others when it is over", async ({ page }) => {
  await page.goto(open({ rows: "100000" }));
  await expect(page.locator("#folder-row-30")).toBeAttached();
  const jump = await scrollerOf(page).evaluate(async (view) => {
    const rows = () =>
      [...view.querySelectorAll('[id^="folder-row"]')].map((row) => {
        const { top, bottom } = row.getBoundingClientRect();
        return { id: row.id, top, bottom };
      });
    const before = new Set(rows().map(({ id }) => id));
    const key = { key: "End", bubbles: true };
    view.querySelector("[role=grid]")?.dispatchEvent(new KeyboardEvent("keydown", key));
    // React draws first, then the page scrolls, and the rows follow in the next frame.
    await new Promise(requestAnimationFrame);
    // Scroll events come before this in the same frame.
    await new Promise(requestAnimationFrame);
    const box = view.getBoundingClientRect();
    const now = rows();
    const seen = now.filter(({ top, bottom }) => bottom > box.top && top < box.bottom);
    return {
      drawn: now.filter(({ id }) => !before.has(id)).length,
      seen: seen.length,
      filled:
        Math.min(...seen.map(({ top }) => top)) <= box.top &&
        Math.max(...seen.map(({ bottom }) => bottom)) >= box.bottom,
      unique: new Set(now.map(({ id }) => id)).size === now.length,
      last: Math.max(...seen.map(({ id }) => Number(id.split("-").at(-1)))),
    };
  });
  expect(jump).toMatchObject({ filled: true, unique: true });
  expect(jump.drawn).toBeLessThanOrEqual(jump.seen + 2);
  await expect(page.locator(`#folder-row-${jump.last - jump.seen - 15}`)).toBeAttached();
  await expect(page.locator("#folder-row-30")).toHaveCount(0);
});

test("the wheel keeps the rows around the visible part, however fast it is", async ({ page }) => {
  await page.goto(open({ rows: "100000" }));
  await expect(page.locator("#folder-row-30")).toBeAttached();
  const around = await scrollerOf(page).evaluate(async (view) => {
    // As the browser does it: the page only learns the new position.
    view.scrollTop = 500_000;
    await new Promise(requestAnimationFrame);
    const box = view.getBoundingClientRect();
    const rows = [...view.querySelectorAll('[id^="folder-row"]')].map((row) =>
      row.getBoundingClientRect(),
    );
    return {
      above: box.top - Math.min(...rows.map(({ top }) => top)),
      below: Math.max(...rows.map(({ bottom }) => bottom)) - box.bottom,
    };
  });
  expect(around.above).toBeGreaterThanOrEqual(700);
  expect(around.below).toBeGreaterThanOrEqual(700);
});

test("dragging the scroll bar never leaves a gap, whether fast or slow", async ({ page }) => {
  await page.goto(open({ rows: "3000" }));
  await expect(page.locator("#folder-row-30")).toBeAttached();
  const bar = page.locator('[data-scroll-area] + [aria-hidden="true"]');
  const track = await bar.boundingBox();
  if (!track) throw new Error("No scroll bar");
  const x = track.x + track.width / 2;
  await page.mouse.move(x, track.y + 5);
  await page.mouse.down();
  for (const y of [40, 300, 303, 304, 305, 500, 501, 200, 199, 198, 600, 601]) {
    await page.mouse.move(x, track.y + y);
    const gaps = await scrollerOf(page).evaluate(async (view) => {
      await new Promise(requestAnimationFrame);
      const box = view.getBoundingClientRect();
      const tops = [...view.querySelectorAll('[id^="folder-row"]')]
        .map((row) => row.getBoundingClientRect())
        .filter(({ top, bottom }) => bottom > box.top && top < box.bottom)
        .toSorted((a, b) => a.top - b.top);
      const between = tops.filter((row, i) => i > 0 && row.top - (tops[i - 1]?.bottom ?? 0) > 1);
      // Below the last item, the page has a margin.
      const end = view.scrollTop + view.clientHeight >= view.scrollHeight - 1;
      return between.length + Number(!end && (tops.at(-1)?.bottom ?? 0) < box.bottom - 1);
    });
    expect(gaps).toBe(0);
  }
  await page.mouse.up();
});

const banner = (page: Page) => page.getByRole("alert");

test("a folder whose reading was interrupted says so and keeps its rows", async ({ page }) => {
  await page.goto(open({ state: "interrupted", rows: "400" }));
  const last = page.locator("#folder-row-5");
  await expect(last).toBeVisible();
  const before = await last.boundingBox();
  await expect(page.getByText("正在读取")).toBeVisible();

  await expect(banner(page)).toContainText("无法连接到此位置");
  await expect(banner(page)).toContainText("仅显示已读取的项目");
  await expect(page.getByText("正在读取")).toHaveCount(0);
  await expect(page.getByText("已读取 400 个项目")).toBeVisible();
  // Nobody loses the row they point at, or the keyboard.
  expect(await last.boundingBox()).toEqual(before);
  await expect(page.getByRole("grid")).toBeFocused();
  await expect(banner(page)).toBeInViewport({ ratio: 1 });

  await page.keyboard.press("End");
  await expect(page.locator("#folder-row-399")).toBeInViewport({ ratio: 1 });
  await expect(banner(page)).toBeInViewport({ ratio: 1 });
  await page.getByRole("button", { name: "重试" }).click();
  await expect(banner(page)).toHaveCount(0);
  await expect(page.getByText("400 个项目，已选择 1 个")).toBeVisible();
});

test("reading can be stopped, and what was read stays", async ({ page }) => {
  await page.goto(open({ state: "loading" }));
  const stop = page.getByRole("button", { name: "停止" });
  await stop.focus();
  await page.keyboard.press("Enter");
  await expect(banner(page)).toContainText("已停止读取");
  await expect(page.getByText("已读取 16 个项目")).toBeVisible();
  await expect(page.locator("#folder-row-0")).toBeVisible();
  await expect(page.getByRole("grid")).toBeFocused();
});

/** Leaves a long folder that was scrolled down, and comes back while only half of it is there. */
async function comeBack(page: Page) {
  await page.goto(open({ state: "parts", rows: "400" }));
  await expect(page.getByText("400 个项目", { exact: true })).toBeVisible();
  await page.locator("#folder-row-0").hover();
  await page.mouse.wheel(0, 12_000);
  await expect.poll(() => topOf(page)).toBe(12_000);
  await page.getByRole("navigation").first().getByText("Data (D:)").click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Data (D:)");
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("工作");
  await expect(page.getByText("正在读取")).toBeVisible();
}
const complete = (page: Page) =>
  expect(page.getByText("400 个项目", { exact: true })).toBeVisible();

test("a press while the rest arrives does not keep the old position away", async ({ page }) => {
  await comeBack(page);
  const box = await page.getByRole("tablist").boundingBox();
  await page.mouse.click((box?.x ?? 0) + 40, (box?.y ?? 0) + 10);
  await complete(page);
  await expect.poll(() => topOf(page)).toBe(12_000);
});

test("scrolling while the rest arrives chooses the position", async ({ page }) => {
  await comeBack(page);
  await page.locator("[data-scroll-area]").hover();
  const start = await topOf(page);
  await page.mouse.wheel(0, -2000);
  await expect.poll(() => topOf(page)).toBe(start - 2000);
  await complete(page);
  expect(await topOf(page)).toBe(start - 2000);
});

test("the scroll bar while the rest arrives chooses the position", async ({ page }) => {
  await comeBack(page);
  const bar = await page.locator('[data-scroll-area] + [aria-hidden="true"]').boundingBox();
  if (!bar) throw new Error("No scroll bar");
  await page.mouse.move(bar.x + bar.width / 2, bar.y + 1);
  await page.mouse.down();
  await page.mouse.up();
  await complete(page);
  expect(await topOf(page)).toBeLessThan(100);
});

test("only the rows in view are drawn while the scroll bar is dragged", async ({ page }) => {
  await page.goto(open({ rows: "100000" }));
  await expect(page.locator("#folder-row-30")).toBeAttached();
  const view = page.locator("[data-scroll-area]");
  const bar = await page.locator('[data-scroll-area] + [aria-hidden="true"]').boundingBox();
  if (!bar) throw new Error("No scroll bar");
  const x = bar.x + bar.width / 2;
  await page.mouse.move(x, bar.y + 5);
  await page.mouse.down();
  await expect(view).toHaveAttribute("data-dragged", "");
  await view.evaluate((element) => {
    const rows = () => [...element.querySelectorAll('[id^="folder-row"]')];
    const before = new Set(rows().map(({ id }) => id));
    // In the frame of the first step, before the rows around the visible part follow.
    element.addEventListener(
      "scroll",
      () => {
        const box = element.getBoundingClientRect();
        const now = rows();
        const seen = now.filter((row) => {
          const { top, bottom } = row.getBoundingClientRect();
          return bottom > box.top && top < box.bottom;
        });
        const drawn = now.filter(({ id }) => !before.has(id)).length;
        element.setAttribute("data-test", JSON.stringify({ drawn, seen: seen.length }));
      },
      { once: true },
    );
  });
  await page.mouse.move(x, bar.y + 300);
  await expect(view).toHaveAttribute("data-test", /drawn/);
  const { drawn, seen } = JSON.parse((await view.getAttribute("data-test")) ?? "{}");
  expect(seen).toBeGreaterThan(10);
  expect(drawn).toBeLessThanOrEqual(seen + 2);
  await page.mouse.up();
  await expect(view).not.toHaveAttribute("data-dragged");
});

test("Esc stops reading, after it let go of the selection", async ({ page }) => {
  await page.goto(open({ state: "loading" }));
  await page.locator("#folder-row-2").click();
  await page.keyboard.press("Escape");
  await expect(selected(page)).toHaveCount(0);
  await expect(page.getByText("正在读取")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(banner(page)).toContainText("已停止读取");
});

test("a folder that does not answer can be stopped", async ({ page }) => {
  await page.goto(open({ state: "opening" }));
  await page.getByRole("button", { name: "停止" }).click();
  await expect(banner(page)).toContainText("已停止读取");
  await expect(page.getByRole("button", { name: "重新读取" })).toBeVisible();
});

test("scrolling with the space bar while the rest arrives chooses the position", async ({
  page,
}) => {
  await comeBack(page);
  const start = await topOf(page);
  await page.keyboard.press("Shift+Space");
  await expect.poll(() => topOf(page)).toBeLessThan(start - 500);
  const chosen = await topOf(page);
  await complete(page);
  expect(Math.abs((await topOf(page)) - chosen)).toBeLessThan(400);
});

test("the current row stays completely in view above the banner", async ({ page }) => {
  await page.goto(open({ state: "interrupted", rows: "400" }));
  await expect(page.getByRole("grid")).toBeFocused();
  /** How much of the current row is covered, with the rows that fade out above the banner. */
  const covered = () =>
    page.evaluate(() => {
      const current = document.querySelector("[role=grid]")?.getAttribute("aria-activedescendant");
      const row = document.getElementById(current ?? "")?.getBoundingClientRect();
      const fade = document.querySelector("[class*=interrupted]");
      // A row that was jumped to is drawn with the next frame.
      if (!row || !fade) return Number.POSITIVE_INFINITY;
      const height = Number.parseFloat(getComputedStyle(fade, "::before").height);
      return row.bottom - (fade.getBoundingClientRect().top - height);
    });
  await page.keyboard.press("End");
  await expect(page.locator("#folder-row-399")).toBeInViewport({ ratio: 1 });
  await expect(banner(page)).toBeVisible();
  await expect.poll(covered).toBeLessThanOrEqual(0);
  await page.keyboard.press("Home");
  for (let i = 0; i < 30; i++) await page.keyboard.press("ArrowDown");
  await expect.poll(covered).toBeLessThanOrEqual(0);
  await page.keyboard.press("End");
  await expect.poll(covered).toBeLessThanOrEqual(0);
});

test("the banner leaves the rows alone for those who use the mouse", async ({ page }) => {
  await page.goto(open({ state: "interrupted", rows: "400" }));
  await page.locator("#folder-row-3").click();
  await page.mouse.wheel(0, 1000);
  await expect.poll(() => topOf(page)).toBe(1000);
  await expect(banner(page)).toBeVisible();
  await page.waitForTimeout(100);
  expect(await topOf(page)).toBe(1000);
});

test("a held Esc only lets go of the selection", async ({ page }) => {
  await page.goto(open({ state: "loading" }));
  await page.locator("#folder-row-2").click();
  for (let i = 0; i < 5; i++) await page.keyboard.down("Escape");
  await page.keyboard.up("Escape");
  await expect(selected(page)).toHaveCount(0);
  await page.waitForTimeout(100);
  await expect(page.getByText("正在读取")).toBeVisible();
});

test("the banner gives the reason when only the code is known", async ({ page }) => {
  await page.goto(open({ state: "failing" }));
  await expect(banner(page)).toContainText("读取已中断");
  await expect(banner(page)).toContainText("网络连接失败");
  await page.locator("#folder-row-2").click();
  await expect(page.getByText("已读取 16 个项目，已选择 1 个")).toBeVisible();
});

test("going through the column headings with Tab does not scroll", async ({ page }) => {
  await page.goto(open({ rows: "400" }));
  await page.locator("#folder-row-0").hover();
  await page.mouse.wheel(0, 4000);
  await expect.poll(() => topOf(page)).toBe(4000);
  for (const name of ["名称", "修改日期", "大小"]) {
    await page.keyboard.press("Tab");
    await expect(page.getByRole("button", { name })).toBeFocused();
  }
  await page.waitForTimeout(100);
  expect(await topOf(page)).toBe(4000);
});

test("English puts a comma between the day and the time", async ({ page }) => {
  await page.goto(open({ lang: "en", now: "2026-12-30T11:00" }));
  await expect(page.getByRole("grid")).toBeVisible();
  const texts = (await page.getByRole("grid").innerText()).match(/(Today|Yesterday).*/g) ?? [];
  expect(texts.length).toBeGreaterThan(0);
  for (const text of texts) expect(text).toMatch(/^(Today|Yesterday), /);
});
