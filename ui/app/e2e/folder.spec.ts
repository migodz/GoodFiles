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

test("scrolling reuses rows instead of creating elements", async ({ page }) => {
  await page.goto(open({ rows: "100000" }));
  await page.locator("#folder-row-0").waitFor();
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
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("D:");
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
  await page.getByRole("button", { name: "Data (D:)" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("D:");
  expect(await top()).toBe(0);
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("工作");
  expect(await top()).toBe(6000);
  await page.keyboard.press("Home");
  await expect.poll(top).toBe(0);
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
      const event = new KeyboardEvent("keydown", { key: "F5", code: "F5", cancelable: true });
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
  await page.getByRole("button", { name: "Data (D:)" }).click();
  await expect(page.getByRole("heading", { level: 1 })).not.toHaveText("工作");
  await expect(page.locator("#folder-row-0")).toBeVisible();
  await page.keyboard.press("Control+Tab");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("工作");
  await expect(page.locator("#folder-row-0")).toBeVisible();
});
