import { expect, type Page, test } from "@playwright/test";

const open = (query: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ lang: "zh-CN", theme: "light", now: "2026-12-30T11:00", ...query })}`;
/** Shortcuts work once the interface is drawn. */
async function start(page: Page, query: Record<string, string> = {}) {
  await page.goto(open(query));
  await page.getByRole("main").waitFor();
}
const folder = { page: "folder", path: "D:\\工作" };
const picture = (page: Page, name: string) =>
  page.screenshot({ animations: "disabled", path: `test-results/screenshots/${name}.png` });

const sidebar = (page: Page) => page.getByRole("navigation", { name: "导航" });
const toggle = (page: Page) => page.getByRole("button", { name: "显示或隐藏侧栏" });
const tabs = (page: Page) => page.getByRole("tab");

test("tabs open, close and change with the keyboard", async ({ page }) => {
  await start(page, folder);
  await expect(tabs(page)).toHaveText(["工作"]);
  await page.keyboard.press("Control+t");
  await expect(tabs(page)).toHaveCount(2);
  await expect(tabs(page).nth(1)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Control+Tab");
  await expect(tabs(page).nth(0)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Control+Shift+Tab");
  await expect(tabs(page).nth(1)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Control+w");
  await expect(tabs(page)).toHaveText(["工作"]);
  await page.keyboard.press("Control+w");
  // The last tab stays and returns to the start.
  await expect(tabs(page)).toHaveCount(1);
  await expect(tabs(page)).not.toHaveText("工作");
});

test("only pages that exist can be reached", async ({ page }) => {
  await start(page);
  // The settings are a window above the page, see settings.spec.ts.
  const entries = sidebar(page).locator("button[class*=entry]").filter({ hasNotText: "设置" });
  await expect(entries.filter({ hasText: "Data (D:)" })).toBeVisible();
  await expect(page.getByRole("main")).not.toBeEmpty();
  for (const entry of await entries.all()) {
    await entry.click();
    await expect(entry).toHaveAttribute("aria-current", "page");
    await expect(page.getByRole("main")).not.toBeEmpty();
    await expect(page.getByText("当前版本不提供此页面")).toHaveCount(0);
  }
});

test("a missing or unreadable list of locations says so", async ({ page }) => {
  await start(page, { state: "no-locations" });
  await expect(sidebar(page).getByText("未找到可用的位置")).toBeVisible();
  await picture(page, "frame-no-locations");

  await start(page, { state: "locations-fail" });
  await expect(sidebar(page).getByText("无法读取位置列表")).toBeVisible();
  await picture(page, "frame-locations-failed");
  await sidebar(page).getByRole("button", { name: "重试" }).click();
  await expect(sidebar(page).getByRole("button", { name: "Data (D:)" })).toBeVisible();
  await expect(sidebar(page).getByText("无法读取位置列表")).toHaveCount(0);
});

test("the sidebar marks the location that a folder belongs to", async ({ page }) => {
  await start(page, { page: "folder", path: "d:\\工作\\秋季画册项目" });
  await expect(sidebar(page).locator("[aria-current]")).toHaveText([/Data \(D:\)/]);
});

/** What has the keyboard: a part of the window. */
const area = (page: Page) =>
  page.evaluate(() => {
    const element = document.activeElement?.closest<HTMLElement>("[data-area]");
    return element?.dataset.area ?? null;
  });

test("F6 goes around the parts of the window", async ({ page }) => {
  await start(page, folder);
  await page.getByRole("grid").focus();
  const visited: (string | null)[] = [];
  for (const key of ["F6", "F6", "F6", "Shift+F6"]) {
    await page.keyboard.press(key);
    visited.push(await area(page));
  }
  expect(visited).toEqual(["sidebar", "tabs", "page", "tabs"]);
});

test("the keyboard is never lost", async ({ page }) => {
  await start(page, folder);
  await page.getByRole("grid").evaluate((grid) => grid.setAttribute("data-page-focus", ""));
  await sidebar(page).getByRole("button", { name: "Data (D:)" }).focus();
  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeHidden();
  await expect(page.getByRole("grid")).toBeFocused();

  await page.keyboard.press("Control+t");
  await tabs(page).nth(0).click();
  await page.getByRole("grid").evaluate((grid) => grid.setAttribute("data-page-focus", ""));
  await tabs(page).nth(1).focus();
  await tabs(page).nth(1).click({ button: "middle" });
  await expect(tabs(page)).toHaveCount(1);
  await expect(page.getByRole("grid")).toBeFocused();
});

test("the sidebar beside the page slides", async ({ page }) => {
  await start(page, folder);
  /** What moves now, of the sidebar and the page as a whole. */
  const moving = () =>
    page.evaluate(() =>
      document.getAnimations().flatMap((animation) => {
        const { target } = animation.effect as KeyframeEffect;
        if (!target?.matches("main, div:has(> nav)")) return [];
        const property = (animation as CSSTransition).transitionProperty;
        return `${target.tagName} ${property ?? "transform"}`;
      }),
    );
  // Nothing moves when the window opens.
  expect(await moving()).toEqual([]);
  // Long enough to be looked at.
  await page.addStyleTag({ content: ":root { --motion-normal: 1s !important; }" });
  // It leaves solid, and appears out of nothing.
  for (const also of [[], ["DIV opacity"]]) {
    await page.keyboard.press("Control+b");
    await expect
      .poll(moving)
      .toEqual(expect.arrayContaining(["DIV transform", "MAIN transform", ...also]));
    for (const each of await moving()) expect(each).toMatch(/ (transform|opacity|display)$/);
    // Turned back halfway, it would take only as long as it had moved.
    await expect.poll(moving).toEqual([]);
  }
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.keyboard.press("Control+b");
  await expect.poll(moving).toEqual([]);
  await expect(sidebar(page)).toBeHidden();
});

test("the side buttons of the mouse go back and forward", async ({ page }) => {
  await start(page, folder);
  await sidebar(page).getByRole("button", { name: "Data (D:)" }).click();
  await expect(tabs(page)).toHaveText(["Data (D:)"]);
  const press = (button: number) =>
    page.evaluate((b) => {
      document.body.dispatchEvent(new MouseEvent("mouseup", { button: b, bubbles: true }));
    }, button);
  await press(3);
  await expect(tabs(page)).toHaveText(["工作"]);
  await press(4);
  await expect(tabs(page)).toHaveText(["Data (D:)"]);
});

test("the first page has nothing to go back to", async ({ page }) => {
  await start(page, folder);
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(tabs(page)).toHaveText(["工作"]);
  await sidebar(page).getByRole("button", { name: "Data (D:)" }).click();
  await expect(tabs(page)).toHaveText(["Data (D:)"]);
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(tabs(page)).toHaveText(["工作"]);
});

test("many tabs leave the window buttons free", async ({ page }) => {
  await page.setViewportSize({ width: 1100, height: 760 });
  await start(page, folder);
  for (let i = 0; i < 12; i++) await page.keyboard.press("Control+t");
  await expect(tabs(page)).toHaveCount(13);
  const box = async (name: string) => {
    const found = await page.getByRole("button", { name, exact: true }).boundingBox();
    if (!found) throw new Error(`${name} is not visible`);
    return found;
  };
  const strip = await page.getByRole("tablist").boundingBox();
  const plus = await box("新建标签页");
  expect((strip?.x ?? 0) + (strip?.width ?? 0)).toBeLessThanOrEqual(plus.x);
  expect(plus.x + plus.width).toBeLessThan((await box("最小化")).x);
  await expect(page.locator("[role=tab][aria-selected=true]")).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("Control+Tab");
  await expect(tabs(page).nth(0)).toBeInViewport({ ratio: 1 });
  for (const icon of await page.locator("[role=tab] :is(svg, [data-glyph])").all()) {
    expect((await icon.boundingBox())?.width).toBeGreaterThanOrEqual(17);
  }
  await picture(page, "frame-many-tabs");
});

test("in a narrow window the sidebar floats and leaves the setting alone", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 1040 });
  await start(page, folder);
  await expect(sidebar(page)).toBeHidden();

  await toggle(page).click();
  await expect(sidebar(page)).toBeVisible();
  await expect(sidebar(page)).toBeInViewport({ ratio: 1 });
  await page.waitForTimeout(250);
  await picture(page, "frame-floating-sidebar");
  await page.keyboard.press("Escape");
  await expect(sidebar(page)).toBeHidden();
  await expect(toggle(page)).toBeFocused();

  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeVisible();
  await page.mouse.click(700, 500);
  await expect(sidebar(page)).toBeHidden();

  await page.keyboard.press("Control+b");
  await sidebar(page).getByRole("button", { name: "Data (D:)" }).click();
  await expect(sidebar(page)).toBeHidden();
  await expect(tabs(page)).toHaveText(["Data (D:)"]);

  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(sidebar(page)).toBeVisible();
  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeHidden();
});

test("keys go to the open dialog and not to the page behind it", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 1040 });
  await start(page, folder);
  const selected = page.locator('[role="row"][aria-selected="true"]');
  await page.locator("#folder-row-2").click();
  await expect(selected).toHaveCount(1);
  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeVisible();
  await page.keyboard.press("Control+a");
  await expect(selected).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(sidebar(page)).toBeHidden();
  await expect(selected).toHaveCount(1);
  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeVisible();
  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeHidden();
});

test("a setting that cannot be saved returns and says why", async ({ page }) => {
  const errors: Error[] = [];
  page.on("pageerror", (error) => errors.push(error));
  await start(page, { ...folder, state: "disk-full" });
  await page.keyboard.press("Control+b");
  const notice = page.getByRole("alert");
  await expect(notice).toContainText("设置未能保存");
  await expect(notice).toContainText("磁盘空间不足");
  await expect(sidebar(page)).toBeVisible();
  await page.waitForTimeout(250);
  await picture(page, "frame-notice");
  await notice.getByRole("button", { name: "关闭通知" }).click();
  await expect(notice).toBeHidden();
  expect(errors).toEqual([]);
});

test("the floating sidebar stays while its list is read again", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 1040 });
  await start(page, { ...folder, state: "locations-fail" });
  await page.keyboard.press("Control+b");
  await sidebar(page).getByRole("button", { name: "重试" }).click();
  await expect(sidebar(page).getByRole("button", { name: "Data (D:)" })).toBeVisible();
  await expect(sidebar(page).getByText("无法读取位置列表")).toHaveCount(0);
  // It stays visible for a moment while it closes.
  await expect(page.locator("dialog")).toHaveJSProperty("open", true);
});

test("the sidebar keeps the keyboard when its list could be read again", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 1040 });
  await start(page, { ...folder, state: "locations-fail" });
  await page.keyboard.press("Control+b");
  const retry = sidebar(page).getByRole("button", { name: "重试" });
  await retry.focus();
  await page.keyboard.press("Enter");
  await expect(retry).toHaveCount(0);
  await expect(sidebar(page).locator(":focus")).toHaveCount(1);
});

test("the list has the keyboard after the window grew under the floating sidebar", async ({
  page,
}) => {
  await page.setViewportSize({ width: 960, height: 1040 });
  await start(page, folder);
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("Control+b");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(page.getByRole("grid")).toBeFocused();
});

test("the button that shows the sidebar hands the keyboard to the one that hides it", async ({
  page,
}) => {
  await start(page, folder);
  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeHidden();
  await toggle(page).focus();
  await page.keyboard.press("Enter");
  await expect(sidebar(page).getByRole("button", { name: "显示或隐藏侧栏" })).toBeFocused();

  // With the mouse, the keys go on working in the list.
  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeHidden();
  await toggle(page).click();
  await expect(sidebar(page)).toBeVisible();
  await expect(page.getByRole("grid")).toBeFocused();
});

/** Holds a key, as the keyboard repeats it. */
async function hold(page: Page, key: string, times: number) {
  for (let i = 0; i < times; i++) await page.keyboard.down(key);
  await page.keyboard.up(key);
}

test("holding Enter shows the sidebar once", async ({ page }) => {
  await start(page, folder);
  await page.keyboard.press("Control+b");
  await expect(sidebar(page)).toBeHidden();
  await toggle(page).focus();
  await hold(page, "Enter", 6);
  await expect(sidebar(page)).toBeVisible();
  // Long enough for the sidebar to be gone again.
  await page.waitForTimeout(600);
  await expect(sidebar(page)).toBeVisible();
});

test("holding Enter in the sidebar opens a place once", async ({ page }) => {
  await start(page, folder);
  const entry = sidebar(page).getByRole("button", { name: "Data (D:)" });
  await entry.evaluate((button) => {
    button.addEventListener("click", () => {
      button.dataset.clicks = String(Number(button.dataset.clicks ?? 0) + 1);
    });
  });
  await entry.focus();
  await hold(page, "Enter", 6);
  await expect(entry).toHaveAttribute("data-clicks", "1");
});

test("F6 leaves out a sidebar that is going", async ({ page }) => {
  await start(page, folder);
  await page.addStyleTag({ content: ":root { --motion-normal: 2s !important; }" });
  await page.keyboard.press("Control+b");
  await expect(page.locator("div[inert]:has(> nav)")).toBeVisible();
  await page.keyboard.press("F6");
  expect(await area(page)).toBe("tabs");
  await page.keyboard.press("F6");
  expect(await area(page)).toBe("page");
});

test("a notice can be closed while something is open above the page", async ({ page }) => {
  await start(page, { ...folder, state: "disk-full" });
  const notice = page.getByRole("alert");
  await page.keyboard.press("Control+b");
  await expect(notice).toBeVisible();
  await page.keyboard.press("Control+k");
  const bar = page.getByRole("dialog", { name: "指令栏" });
  await expect(bar).toBeVisible();
  await notice.getByRole("button", { name: "关闭通知" }).click();
  await expect(notice).toHaveCount(0);
  await expect(bar).toBeVisible();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+b");
  await expect(notice).toBeVisible();

  await page.setViewportSize({ width: 960, height: 1040 });
  await page.keyboard.press("Control+b");
  const floating = page.getByRole("dialog", { name: "侧栏" });
  await expect(floating).toBeVisible();
  await notice.getByRole("button", { name: "关闭通知" }).click();
  await expect(notice).toHaveCount(0);
  await expect(floating).toBeVisible();
});

test("the files have the keyboard again after a notice was answered", async ({ page }) => {
  await start(page, { ...folder, state: "disk-full" });
  await page.keyboard.press("Control+b");
  const close = page.getByRole("alert").getByRole("button", { name: "关闭通知" });
  await expect(close).toBeVisible();
  // Whatever had it before is gone.
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  await close.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.getByRole("grid")).toBeFocused();
});

test("notices stand in the middle of the content and move with it", async ({ page }) => {
  await start(page, { ...folder, page: "folder" });
  await expect(page.getByRole("log")).toBeAttached();
  await page.route("**/*", (route) => route.abort());
  await page.keyboard.press("Control+Comma");
  await expect(page.getByRole("alert")).toBeVisible();
  const middle = (selector: string) =>
    page.locator(selector).evaluate((each) => {
      const { left, width } = each.getBoundingClientRect();
      return left + width / 2;
    });
  const together = async () =>
    Math.abs((await middle("[role=alert]")) - (await middle("main"))) <= 1;
  await expect.poll(together).toBe(true);
  const before = await middle("[role=alert]");
  const moves = page.getByRole("log").evaluate(async (each) => {
    for (let i = 0; i < 100; i += 1) {
      if (each.getAnimations().length > 0) return true;
      await new Promise(requestAnimationFrame);
    }
    return false;
  });
  await page.keyboard.press("Control+b");
  expect(await moves).toBe(true);
  await expect(sidebar(page)).toBeHidden();
  await expect.poll(together).toBe(true);
  expect(before - (await middle("[role=alert]"))).toBeGreaterThan(80);
});

test("a setting that was not saved is one line in English, too", async ({ page }) => {
  await start(page, { ...folder, lang: "en", state: "disk-full" });
  await page.keyboard.press("Control+b");
  const text = page.getByRole("alert").getByText("setting");
  await expect(text).toBeVisible();
  expect(
    await text.evaluate((each) => each.scrollHeight <= 20 && each.scrollWidth <= each.clientWidth),
  ).toBe(true);
  await expect.poll(async () => (await page.getByRole("alert").boundingBox())?.height).toBe(60);
});

test("the area of the notices costs no layout while there are none", async ({ page }) => {
  await start(page, { ...folder, rows: "10000" });
  const client = await page.context().newCDPSession(page);
  await client.send("Performance.enable");
  const layouts = async () =>
    (await client.send("Performance.getMetrics")).metrics.find(({ name }) => name === "LayoutCount")
      ?.value ?? 0;
  await page.waitForTimeout(300);
  const before = await layouts();
  // Each step changes something and asks for the new size.
  await page.evaluate(() => {
    const probe = document.body.appendChild(document.createElement("div"));
    for (let i = 1; i <= 50; i += 1) {
      probe.style.width = `${i}px`;
      probe.getBoundingClientRect();
    }
    probe.remove();
  });
  expect((await layouts()) - before).toBeLessThan(75);
});
