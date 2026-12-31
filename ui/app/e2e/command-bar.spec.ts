import { expect, type Page, test } from "@playwright/test";

const start = async (page: Page, extra: Record<string, string> = {}) => {
  const query = { page: "folder", path: "D:\\工作", lang: "zh-CN", now: "2026-12-30T11:00" };
  await page.goto(`/?${new URLSearchParams({ ...query, ...extra })}`);
  // With text for the bar, it is open from the start.
  if (extra.bar === undefined) return expect(page.getByRole("grid")).toBeFocused();
  await expect(field(page)).toBeFocused();
  // Until all of it is there, only letters are taken; nobody is as fast as a test.
  await expect(dialog(page).getByRole("contentinfo")).toBeVisible();
};
const dialog = (page: Page) => page.getByRole("dialog", { name: "指令栏" });
const field = (page: Page) => page.getByRole("combobox");
const current = (page: Page) => page.getByRole("option", { selected: true });
const title = (page: Page) => page.getByRole("heading", { level: 1 });
const group = (page: Page, name: string) => page.getByRole("group", { name });

test("no key is lost while the bar opens", async ({ page }) => {
  await start(page);
  // All in one go, as fast as the page takes them.
  const client = await page.context().newCDPSession(page);
  const key = (text: string, modifiers = 0) => {
    const code = `Key${text.toUpperCase()}`;
    const common = { key: text, code, modifiers, windowsVirtualKeyCode: code.charCodeAt(3) };
    return [
      client.send("Input.dispatchKeyEvent", {
        type: "keyDown",
        ...common,
        ...(modifiers === 0 && { text }),
      }),
      client.send("Input.dispatchKeyEvent", { type: "keyUp", ...common }),
    ];
  };
  await Promise.all([...key("k", 2), ...[..."xmjh"].flatMap((letter) => key(letter))]);
  await expect(field(page)).toHaveValue("xmjh");
  await expect(current(page)).toContainText("项目计划书.docx");
});

test("the keyboard chooses and opens a result, and the page has it again", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Control+k");
  await expect(field(page)).toBeFocused();
  await page.keyboard.type("zyzl");
  await expect(current(page)).toContainText("展映资料");
  await expect(field(page)).toHaveAttribute(
    "aria-activedescendant",
    (await current(page).getAttribute("id")) ?? "",
  );
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeHidden();
  await expect(title(page)).toHaveText("展映资料");
  await expect(page.getByRole("grid")).toBeFocused();
});

test("the arrow keys go around the ends and keep the field focused", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await expect(page.getByRole("option")).toHaveCount(8);
  await page.keyboard.press("ArrowUp");
  await expect(current(page)).toContainText("厦门集美海湾.jpg");
  await expect(current(page)).toBeInViewport();
  await page.keyboard.press("ArrowDown");
  await expect(current(page)).toContainText("项目计划书.docx");
  await expect(page.getByText("最佳匹配")).toBeInViewport();
  await expect(field(page)).toBeFocused();
});

test("the matched parts are marked", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  const marks = page.getByRole("option").filter({ hasText: "厦门集美海湾.jpg" }).locator("mark");
  await expect(marks).toHaveText(["厦门集", "海"]);
});

test("Ctrl Enter opens the folder that a file is in", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await expect(current(page)).toContainText("项目计划书.docx");
  await page.keyboard.press("Control+Enter");
  await expect(title(page)).toHaveText("秋季画册项目");
});

test("Esc clears the text first and then closes the bar", async ({ page }) => {
  await start(page);
  await page.keyboard.press("F3");
  await page.keyboard.type("xm");
  await expect(group(page, "最佳匹配")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(field(page)).toHaveValue("");
  await expect(group(page, "最近打开")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("Control+f");
  await expect(field(page)).toHaveValue("");
});

test("commands are found by pinyin and run", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Control+k");
  await page.keyboard.type("xjbqy");
  await expect(current(page)).toContainText("新建标签页");
  await expect(current(page).locator("kbd")).toHaveText("CtrlT");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab")).toHaveCount(2);
});

test("a command in the list also runs with its shortcut", async ({ page }) => {
  await start(page, { bar: "bqy" });
  await expect(group(page, "命令").getByText("新建标签页")).toBeVisible();
  await page.keyboard.press("Control+t");
  await expect(dialog(page)).toBeHidden();
  await expect(page.getByRole("tab")).toHaveCount(2);
});

test("a setting is found and opens the settings there", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Control+k");
  await page.keyboard.type("jsdt");
  await expect(current(page)).toContainText("减少动态效果");
  await expect(current(page)).toContainText("外观");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeHidden();
  const settings = page.getByRole("dialog", { name: "设置" });
  await expect(settings.getByRole("combobox", { name: "减少动态效果" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(settings).toBeHidden();
  await expect(page.getByRole("grid")).toBeFocused();
});

test("a shortcut that is not in the list does not reach the page behind", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await expect(page.getByRole("option")).toHaveCount(8);
  await page.keyboard.press("Control+t");
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Backspace");
  await expect(field(page)).toHaveValue("");
  await expect(page.getByRole("tab")).toHaveCount(1);
  await expect(title(page)).toHaveText("工作");
});

test("an input method can compose without searching or running anything", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Control+k");
  const client = await page.context().newCDPSession(page);
  const compose = (text: string) =>
    client.send("Input.imeSetComposition", {
      text,
      selectionStart: text.length,
      selectionEnd: text.length,
    });
  await compose("xiang'mu");
  await expect(field(page)).toHaveValue("xiang'mu");
  // Keys of the input method: they pick a candidate and end the composition.
  for (const key of ["Enter", "ArrowDown", "Escape"]) {
    await client.send("Input.dispatchKeyEvent", {
      type: "rawKeyDown",
      key,
      code: key,
      windowsVirtualKeyCode: 229,
    });
  }
  await expect(field(page)).toHaveValue("xiang'mu");
  await expect(current(page)).toContainText("画册版式");
  await expect(group(page, "最近打开")).toBeVisible();
  await client.send("Input.insertText", { text: "项目" });
  await expect(field(page)).toHaveValue("项目");
  await expect(current(page)).toContainText("项目计划书.docx");
});

test("a press beside the bar closes it, a drag out of it does not", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await expect(page.getByRole("option")).toHaveCount(8);
  await page.mouse.move(700, 86);
  await page.mouse.down();
  await page.mouse.move(700, 700);
  await page.mouse.up();
  await expect(dialog(page)).toBeVisible();
  // Nothing in it takes the keyboard away from the field.
  await page.mouse.click(1000, 600);
  await expect(field(page)).toBeFocused();
  await page.mouse.click(700, 700);
  await expect(dialog(page)).toBeHidden();
});

test("a click opens the result", async ({ page }) => {
  await start(page, { bar: "zyzl" });
  await page.getByRole("option", { name: "展映资料" }).click();
  await expect(title(page)).toHaveText("展映资料");
});

test("a file that is gone says so", async ({ page }) => {
  await start(page, { bar: "sxlcs" });
  await expect(current(page)).toContainText("刷新率测试.mp4");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toBeVisible();
});

test("the search history can be used again and cleared", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Control+k");
  const history = group(page, "搜索记录");
  await expect(history.getByRole("option")).toHaveCount(3);
  await page.keyboard.press("Enter");
  await expect(field(page)).toHaveValue("画册版式");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "清除搜索记录" }).click();
  await expect(history).toBeHidden();
  await expect(field(page)).toBeFocused();
  await expect(current(page)).toContainText("项目计划书.docx");
});

test("nothing found says where was searched", async ({ page }) => {
  await start(page, { bar: "htzx" });
  await expect(page.getByRole("heading", { name: "没有与“htzx”匹配的项目" })).toBeVisible();
  await expect(dialog(page).getByText("清除", { exact: true })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Control+a");
  await page.keyboard.type("xmjh");
  await expect(page.getByRole("option")).toHaveCount(8);
});

test("a search that failed can be tried again, also with the keyboard", async ({ page }) => {
  await start(page, { bar: "xmjh", state: "search-fails" });
  await expect(page.getByRole("heading", { name: "搜索未完成" })).toBeVisible();
  const retry = page.getByRole("button", { name: "重试" });
  // The conditions come first.
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(retry).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("option")).toHaveCount(8);
  await expect(retry).toHaveCount(0);
  await expect(field(page)).toBeFocused();
});

test("results stay when a part of the search failed", async ({ page }) => {
  await start(page, { bar: "b", state: "search-fails" });
  await expect(page.getByText("搜索未完成，结果可能不完整。").first()).toBeVisible();
  await expect(group(page, "命令").getByRole("option").first()).toBeVisible();
  await page.getByRole("button", { name: "重试" }).click();
  await expect(page.getByText("搜索未完成，结果可能不完整。")).toHaveCount(0);
});

test("asked for again, the bar marks its text to be replaced", async ({ page }) => {
  await start(page, { bar: "xmj" });
  // At first, typing goes on where the text ends.
  await page.keyboard.type("h");
  await expect(field(page)).toHaveValue("xmjh");
  await page.keyboard.press("Control+k");
  await page.keyboard.type("b");
  await expect(field(page)).toHaveValue("b");
});

test("a narrow window leaves out the preview and the hints that have no room", async ({ page }) => {
  await page.setViewportSize({ width: 560, height: 700 });
  await start(page, { bar: "xmjh" });
  await expect(page.getByRole("option")).toHaveCount(8);
  await expect(dialog(page).getByRole("heading", { name: "项目计划书.docx" })).toHaveCount(0);
  const hints = dialog(page).locator("footer");
  await expect(hints.getByText("打开", { exact: true })).toBeInViewport({ ratio: 1 });
  await expect(hints.getByText("选择")).not.toBeInViewport({ ratio: 0.5 });
});

test("what runs has the page behind it, wherever the bar was opened", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Shift+F6");
  await expect(page.getByRole("tab")).toBeFocused();
  await page.keyboard.press("Control+k");
  await page.keyboard.type("刷新");
  await expect(current(page)).toContainText("刷新");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("grid")).toBeFocused();
});

test("a command that moves the keyboard works", async ({ page }) => {
  await start(page);
  await page.keyboard.press("Control+k");
  await page.keyboard.type("下一个区域");
  await expect(current(page)).toContainText("切换到下一个区域");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeHidden();
  await expect(page.locator("[data-area='sidebar'] :focus")).toHaveCount(1);
});

test("Tab goes around the field and the buttons, and typing is never lost", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await expect(page.getByRole("option")).toHaveCount(8);
  await page.keyboard.press("Tab");
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.type("q");
  await expect(field(page)).toHaveValue("xmjhq");
  await page.keyboard.press("Escape");
  const clear = page.getByRole("button", { name: "清除搜索记录" });
  await expect(clear).toBeVisible();
  const conditions = page.getByRole("button", { name: "范围：全部位置" });
  const stops = [field(page), conditions, clear, field(page)];
  for (const stop of stops.slice(1)) {
    await page.keyboard.press("Tab");
    await expect(stop).toBeFocused();
  }
  for (const stop of stops.toReversed().slice(1)) {
    await page.keyboard.press("Shift+Tab");
    await expect(stop).toBeFocused();
  }
});

test("the floating sidebar gives way to the bar", async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 720 });
  await start(page);
  await page.keyboard.press("Control+b");
  const sidebar = page.getByRole("dialog", { name: "侧栏" });
  await expect(sidebar).toBeVisible();
  await page.keyboard.press("Control+k");
  await expect(field(page)).toBeFocused();
  await expect(sidebar).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("grid")).toBeFocused();
});

test("a key that is held does one thing", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  await page.keyboard.down("Escape");
  await expect(field(page)).toHaveValue("");
  await page.keyboard.down("Escape");
  // While it closes, it could still be seen.
  await expect(page.locator("dialog:modal")).toHaveCount(1);
});

/** What the preview shows in each picture while `keys` are pressed. */
const DRAWN = { opacity: /^\w+ (\S+)/, tag: /(\w+)$/ };
const partOf = (state: string, part: keyof typeof DRAWN) => DRAWN[part].exec(state)?.[1];

async function previewWhile(page: Page, key: string, ms: number) {
  const seen = page.evaluate(
    (ms) =>
      new Promise<string[]>((resolve) => {
        const seen: string[] = [];
        const end = performance.now() + ms;
        const look = () => {
          const well = document.querySelector<HTMLElement>("[data-preview]");
          const drawn = well?.firstElementChild;
          const opacity = drawn ? Number(getComputedStyle(drawn).opacity).toFixed(1) : "none";
          const now = `${well?.dataset.preview} ${opacity} ${drawn?.tagName ?? "none"}`;
          if (seen.at(-1) !== now) seen.push(now);
          if (performance.now() < end) requestAnimationFrame(look);
          else resolve(seen);
        };
        look();
      }),
    ms,
  );
  await page.keyboard.press(key);
  return seen;
}

test("the preview before stays until the next one is ready", async ({ page }) => {
  await start(page, { bar: "xmjh" });
  const preview = page.locator("[data-preview]");
  // From a page to an icon, and from an icon to an icon.
  for (const _ of ["xlsx", "pdf"]) {
    await expect(preview).toHaveAttribute("data-preview", "ready");
    const seen = await previewWhile(page, "ArrowDown", 250);
    expect(seen.filter((state) => state.endsWith("none"))).toEqual([]);
    expect(seen.at(-1)).toMatch(/^ready 1.0/);
  }
});

test("a preview that takes long makes room for a placeholder", async ({ page }) => {
  await start(page, { bar: "xmjh", state: "preview-slow" });
  const preview = page.locator("[data-preview]");
  await expect(preview).toHaveAttribute("data-preview", "ready");
  const states = (await previewWhile(page, "ArrowDown", 1000)).map((state) => state.split(" ")[0]);
  const order = states.filter((state, index) => state !== states[index - 1]);
  expect(order.slice(order.indexOf("old"))).toEqual(["old", "waiting", "ready"]);
  await expect(preview).toHaveAttribute("data-preview", "ready");
  // Back again, the time counts anew.
  const seen = await previewWhile(page, "ArrowUp", 200);
  expect(seen.filter((state) => state.startsWith("waiting"))).toEqual([]);
});

test("a preview that comes too late is not shown", async ({ page }) => {
  await start(page, { bar: "xmjh", state: "preview-slow" });
  await expect(page.locator("[data-preview]")).toHaveAttribute("data-preview", "ready");
  await page.keyboard.press("ArrowDown");
  // Long enough to have asked for it.
  await page.waitForTimeout(200);
  const seen = await previewWhile(page, "ArrowUp", 1000);
  // The page is still there. The other one would be an icon.
  expect(new Set(seen.map((state) => partOf(state, "tag")))).toEqual(new Set(["IMG"]));
  expect(seen.at(-1)).toMatch(/^ready 1.0 IMG/);
});

test("a folder makes way without fading when the next one is ready", async ({ page }) => {
  await start(page, { bar: "zy" });
  await page.getByRole("option", { name: "展映资料" }).first().waitFor();
  while (!(await current(page).textContent())?.includes("展映资料")) {
    await page.keyboard.press("ArrowDown");
  }
  await page.waitForTimeout(200);
  const seen = await previewWhile(page, "ArrowUp", 250);
  expect(new Set(seen.map((state) => partOf(state, "opacity")))).toEqual(new Set(["1.0"]));
  expect(seen.map((state) => state.split(" ")[0])).toContain("old");
});

test("a folder is drawn at once", async ({ page }) => {
  await start(page, { bar: "zyzl", state: "preview-slow" });
  await expect(current(page)).toContainText("展映资料");
  await expect(page.locator("[data-preview=ready]")).toBeVisible();
});

test("a slow search says that it goes on", async ({ page }) => {
  await start(page, { state: "search-slow" });
  const footer = dialog(page).locator("footer");
  await page.keyboard.press("Control+k");
  await page.keyboard.type("xmjh");
  await expect(footer.getByText("正在搜索")).toBeVisible();
  await expect(footer.getByText("8 项结果", { exact: true })).toBeVisible();
  // The number belongs to the text before.
  await page.keyboard.type("q");
  await expect(footer.getByText("正在搜索", { exact: true })).toBeVisible();
  await expect(footer.getByText("正在搜索，已找到")).toHaveCount(0);
});

test("the footer says when not all results are listed", async ({ page }) => {
  await start(page, { bar: "山谷" });
  await expect(dialog(page).getByText("显示前 40 项，共 60 项结果")).toBeVisible();
});

test("at first use the bar shows some commands", async ({ page }) => {
  await start(page, { state: "nothing-yet" });
  await page.keyboard.press("Control+k");
  await expect(group(page, "命令").getByRole("option")).toHaveCount(2);
  await expect(current(page)).toContainText("新建标签页");
});

test("while the index is not complete, nothing found is not certain", async ({ page }) => {
  await start(page, { bar: "htzx", state: "index-building" });
  await expect(page.getByText("索引正在更新，结果可能不完整。").first()).toBeVisible();
  await expect(page.getByText("搜索范围为全部位置。")).toHaveCount(0);
});

test("a long name keeps its end in the title", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 800 });
  await start(page, { bar: "WQMX" });
  const title = dialog(page).getByRole("heading", { level: 2 }).last();
  await expect(title).toHaveText(/^WQMXPaper.*….*v12\.pdf$/);
  const hidden = () => title.evaluate((shown) => shown.scrollHeight - shown.clientHeight);
  expect(await hidden()).toBe(0);
  const short = await title.textContent();
  await page.setViewportSize({ width: 1300, height: 800 });
  await expect(title).not.toHaveText(short ?? "");
  expect(await hidden()).toBe(0);
});

test("what is typed before all of the bar is there is not lost", async ({ page }) => {
  await page.route(/\/body-[^/]+\.js/, async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 400));
    await route.continue();
  });
  await page.goto(`/?${new URLSearchParams({ page: "folder", path: "D:\\工作", lang: "zh-CN" })}`);
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("Control+k");
  await page.keyboard.type("xmjh");
  await expect(field(page)).toHaveValue("xmjh");
  await expect(dialog(page).getByRole("contentinfo")).toHaveCount(0);
  await expect(current(page)).toContainText("项目计划书.docx");
  await page.keyboard.press("ArrowDown");
  await expect(current(page)).toHaveAttribute("id", "command-bar-option-1");
});

test("when the rest of the bar cannot be read, it closes and can be opened again", async ({
  page,
}) => {
  await page.route(/\/body-[^/]+\.js/, (route) => route.abort());
  await page.goto(`/?${new URLSearchParams({ page: "folder", path: "D:\\工作", lang: "zh-CN" })}`);
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("Control+k");
  await expect(page.locator("dialog:modal")).toHaveCount(0);
  await expect(page.getByRole("alert")).toBeVisible();
  await expect(page.getByRole("grid")).toBeFocused();
  await page.unroute(/\/body-[^/]+\.js/);
  await page.keyboard.press("Control+k");
  await expect(dialog(page).getByRole("contentinfo")).toBeVisible();
  await expect(field(page)).toBeFocused();
});

test("a bar that is closed before all of it is there can be opened again", async ({ page }) => {
  let fail = () => {};
  const failing = new Promise<void>((resolve) => {
    fail = resolve;
  });
  let failed = false;
  await page.route(/\/body-[^/]+\.js/, async (route) => {
    if (failed) return route.continue();
    await failing;
    await route.abort();
  });
  await page.goto(`/?${new URLSearchParams({ page: "folder", path: "D:\\工作", lang: "zh-CN" })}`);
  await expect(page.getByRole("grid")).toBeFocused();
  await page.keyboard.press("Control+k");
  await expect(field(page)).toBeFocused();
  await page.mouse.click(5, 300);
  await expect(page.locator("dialog:modal")).toHaveCount(0);
  // The keys belong to the page again at once.
  await page.keyboard.press("Control+k");
  await expect(field(page)).toBeFocused();
  await page.mouse.click(5, 300);
  fail();
  failed = true;
  await expect(async () => {
    await page.keyboard.press("Control+k");
    await expect(dialog(page).getByRole("contentinfo")).toBeVisible({ timeout: 500 });
  }).toPass();
  await expect(field(page)).toBeFocused();
});

test("keys that come with the first drawing of the bar are not lost", async ({ page }) => {
  await page.addInitScript(() => {
    const type = ({ target: field }: Event) => {
      if (!(field instanceof HTMLInputElement) || field.role !== "combobox") return;
      removeEventListener("focusin", type);
      // As soon as the drawing is done that opens the bar.
      queueMicrotask(() => {
        for (const letter of "xm") document.execCommand("insertText", false, letter);
      });
    };
    addEventListener("focusin", type);
  });
  // Whether React listens by then is a matter of luck, so that one try would prove little.
  for (let tries = 0; tries < 6; tries++) {
    await page.goto(`/?${new URLSearchParams({ page: "folder", path: "D:\\工作", bar: "" })}`);
    await expect(page.getByRole("combobox")).toHaveValue("xm");
  }
});
