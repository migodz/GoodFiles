import { expect, type Locator, type Page, test } from "@playwright/test";

const sheet = (extra: Record<string, string> = {}) =>
  `/?${new URLSearchParams({ sheet: "dialogs", lang: "zh-CN", theme: "light", ...extra })}`;

test.beforeEach(async ({ page }) => {
  await page.goto(sheet());
  await expect(page.getByRole("main")).toBeVisible();
});

/** Long enough for everything to have gone that is on its way out. */
const faded = (page: Page) => page.waitForTimeout(300);
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const dialog = (page: Page, name: string) => page.getByRole("dialog", { name });
const last = (page: Page) => page.getByRole("status", { name: "上次操作" });
const notices = (page: Page) => page.getByRole("log", { name: "通知" });
const notice = (page: Page, text: string) =>
  notices(page).locator("> div").filter({ hasText: text });

test("Enter agrees to what can be undone, and Esc gives the keyboard back", async ({ page }) => {
  await button(page, "同步差异").click();
  const question = dialog(page, "同步 3 个项目？");
  await expect(question).toHaveAccessibleDescription("较新的项目将复制到另一侧，不会删除文件。");
  await expect(button(page, "同步")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(question).toHaveCount(0);
  await expect(last(page)).toHaveText("同步");
  await expect(button(page, "同步差异")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(question).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(question).toHaveCount(0);
  await expect(last(page)).toHaveText("取消");
  await expect(button(page, "同步差异")).toBeFocused();
});

test("Enter cancels what cannot be undone", async ({ page }) => {
  await button(page, "永久删除").first().click();
  const question = dialog(page, "永久删除“印刷预算.xlsx”？");
  await expect(question.getByRole("button", { name: "取消" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(question).toHaveCount(0);
  await expect(last(page)).toHaveText("取消");
  await button(page, "永久删除").first().click();
  await question.getByRole("button", { name: "永久删除" }).click();
  await expect(last(page)).toHaveText("永久删除");
});

test("a held key does not answer a question that it has opened", async ({ page }) => {
  await button(page, "同步差异").focus();
  await page.keyboard.down("Enter");
  await expect(dialog(page, "同步 3 个项目？")).toBeVisible();
  for (let i = 0; i < 3; i++) await page.keyboard.down("Enter");
  await expect(last(page)).toHaveText("");
  await expect(dialog(page, "同步 3 个项目？")).toBeVisible();
  await page.keyboard.up("Enter");
});

test("a question stays when the space beside it is pressed, other dialogs close", async ({
  page,
}) => {
  await button(page, "同步差异").click();
  await page.mouse.click(5, 5);
  await faded(page);
  await expect(dialog(page, "同步 3 个项目？")).toBeVisible();
  await expect(last(page)).toHaveText("");
  await page.keyboard.press("Escape");
  await button(page, "说明").click();
  const help = dialog(page, "说明");
  const box = await help.boundingBox();
  if (!box) throw new Error("No dialog");
  // A selection that ends beside it is not a press beside it.
  await page.mouse.move(box.x + 40, box.y + 40);
  await page.mouse.down();
  await page.mouse.move(5, 5);
  await page.mouse.up();
  await faded(page);
  await expect(help).toBeVisible();
  await page.mouse.click(5, 5);
  await expect(help).toHaveCount(0);
  await expect(button(page, "说明")).toBeFocused();
});

test("a form has its first field ready, is sent with Enter and keeps Tab inside", async ({
  page,
}) => {
  await button(page, "新建标签").click();
  const form = dialog(page, "新建标签");
  const field = form.getByRole("textbox", { name: "名称" });
  await expect(field).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(form.getByRole("button", { name: "新建" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(field).toBeFocused();
  await page.keyboard.press("Tab");
  await page.keyboard.press("ArrowDown");
  await expect(form.getByRole("radio", { name: "个人" })).toBeChecked();
  await page.keyboard.press("Enter");
  await expect(form).toHaveCount(0);
  await expect(last(page)).toHaveText("已提交");
  await expect(button(page, "新建标签")).toBeFocused();
});

test("Enter in a field does not do what cannot be undone", async ({ page }) => {
  await button(page, "删除标签").click();
  const form = dialog(page, "删除标签");
  await expect(form.getByRole("textbox", { name: "名称" })).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await expect(form.getByRole("radio", { name: "工作" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(last(page)).toHaveText("");
  await expect(form).toBeVisible();
  // On the button itself it does.
  for (const _ of ["cancel", "delete"]) await page.keyboard.press("Tab");
  await expect(form.getByRole("button", { name: "永久删除" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(form).toHaveCount(0);
  await expect(last(page)).toHaveText("删除标签");
});

test("one dialog over another closes alone", async ({ page }) => {
  await button(page, "新建标签").click();
  const form = dialog(page, "新建标签");
  await form.getByRole("button", { name: "删除此标签…" }).click();
  const question = dialog(page, "永久删除“印刷预算.xlsx”？");
  await expect(question).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(question).toHaveCount(0);
  await expect(form).toBeVisible();
  await expect(form.getByRole("button", { name: "删除此标签…" })).toBeFocused();
});

test("long content scrolls with the keyboard, and the buttons stay", async ({ page }) => {
  await button(page, "长内容").click();
  const long = dialog(page, "长内容");
  const area = long.locator("[data-scroll-area]");
  await expect(long.getByRole("button", { name: "取消" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(area).toBeFocused();
  await page.keyboard.press("End");
  await expect.poll(() => area.evaluate((each) => each.scrollTop)).toBeGreaterThan(300);
  await expect(long.getByRole("button", { name: "取消" })).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("Tab");
  await expect(long.getByRole("button", { name: "取消" })).toBeFocused();
});

/** Stops the clock of the page, so that only `runFor` moves it. */
async function stopClock(page: Page) {
  await page.clock.install({ time: 0 });
  await page.clock.pauseAt(1000);
}
/** One that is on its way out can still be seen. */
const stays = async (item: Locator) => {
  await expect(item).toBeVisible();
  await expect(item).not.toHaveAttribute("data-leaving");
};

for (const [name, text, seconds] of [
  ["成功", "已将“封面.psd”", 6],
  ["一般", "路径已复制", 3],
] as const) {
  test(`a notice goes by itself after ${seconds} seconds`, async ({ page }) => {
    await stopClock(page);
    await button(page, name).click();
    await page.mouse.move(5, 5);
    await stays(notice(page, text));
    await page.clock.runFor(seconds * 1000 - 100);
    await stays(notice(page, text));
    await page.clock.runFor(200);
    await expect(notice(page, text)).toHaveCount(0);
  });
}

test("a notice waits while the mouse is on it, then goes on where it was", async ({ page }) => {
  await stopClock(page);
  await button(page, "成功").click();
  const moved = notice(page, "已将“封面.psd”");
  await page.clock.runFor(4000);
  await moved.hover();
  await page.clock.runFor(10_000);
  await stays(moved);
  await page.mouse.move(5, 5);
  await page.clock.runFor(1900);
  await stays(moved);
  await page.clock.runFor(200);
  await expect(moved).toHaveCount(0);
});

test("a notice waits while the keyboard is on it, also when the mouse comes by", async ({
  page,
}) => {
  await stopClock(page);
  await button(page, "成功").press("Enter");
  const moved = notice(page, "已将“封面.psd”");
  await button(page, "全部关闭").focus();
  await page.keyboard.press("Tab");
  await expect(moved.getByRole("button", { name: "撤销" })).toBeFocused();
  await page.clock.runFor(10_000);
  await stays(moved);
  await moved.hover();
  await page.mouse.move(5, 5);
  await page.clock.runFor(10_000);
  await stays(moved);
  await page.keyboard.press("Shift+Tab");
  await page.clock.runFor(6100);
  await expect(moved).toHaveCount(0);
});

for (const key of ["Enter", "Escape"]) {
  test(`notices go again by themselves after one was left with ${key}`, async ({ page }) => {
    await stopClock(page);
    await button(page, "成功").press("Enter");
    await notice(page, "已将“封面.psd”").getByRole("button", { name: "撤销" }).focus();
    await page.keyboard.press(key);
    await expect(notice(page, "已将“封面.psd”")).toHaveCount(0);
    await button(page, "一般").press("Enter");
    await page.clock.runFor(3100);
    await expect(notice(page, "路径已复制")).toHaveCount(0);
  });
}

test("the same action again starts the time again", async ({ page }) => {
  await stopClock(page);
  await button(page, "成功").click();
  await page.clock.runFor(4000);
  await button(page, "成功").click();
  await page.mouse.move(5, 5);
  await page.clock.runFor(4000);
  await stays(notice(page, "已将多个项目移到"));
  await page.clock.runFor(2100);
  await expect(notice(page, "已将多个项目移到")).toHaveCount(0);
});

test("a dialog neither starts the time again nor takes the keyboard away", async ({ page }) => {
  await stopClock(page);
  await button(page, "一般").click();
  await page.clock.runFor(2000);
  await button(page, "说明").click();
  await expect(dialog(page, "说明")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page, "说明")).toHaveCount(0);
  await stays(notice(page, "路径已复制"));
  await page.clock.runFor(1100);
  await expect(notice(page, "路径已复制")).toHaveCount(0);

  await button(page, "错误").click();
  const retry = notices(page).getByRole("button", { name: "重试" });
  await retry.focus();
  // As a command does that is started with a key.
  await button(page, "说明").evaluate((element: HTMLElement) => element.click());
  await expect(dialog(page, "说明")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page, "说明")).toHaveCount(0);
  await expect(retry).toBeFocused();
});

for (const key of ["Enter", "Escape"]) {
  test(`${key} in a notice gives the keyboard back to where it was`, async ({ page }) => {
    await button(page, "成功").press("Enter");
    await button(page, "全部关闭").focus();
    await page.keyboard.press("Tab");
    await expect(notices(page).getByRole("button", { name: "撤销" })).toBeFocused();
    await page.keyboard.press(key);
    await expect(button(page, "全部关闭")).toBeFocused();
    await expect(notice(page, "封面.psd")).toHaveCount(0);
    await expect(button(page, "全部关闭")).toBeFocused();
    await expect(last(page)).toHaveText(key === "Enter" ? "已撤销" : "");
  });
}

test("the keyboard goes back after a question that a notice has asked", async ({ page }) => {
  await button(page, "操作需要确认").press("Enter");
  await button(page, "全部关闭").focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await expect(dialog(page, "永久删除“印刷预算.xlsx”？")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page, "永久删除“印刷预算.xlsx”？")).toHaveCount(0);
  await expect(button(page, "全部关闭")).toBeFocused();
});

test("the action of a notice runs once, and says when it fails", async ({ page }) => {
  await button(page, "操作需要确认").click();
  await notices(page)
    .getByRole("button", { name: "永久删除" })
    .evaluate((element: HTMLElement) => {
      element.click();
      element.click();
    });
  const question = dialog(page, "永久删除“印刷预算.xlsx”？");
  await question.getByRole("button", { name: "取消" }).click();
  await faded(page);
  await expect(question).toHaveCount(0);
  await button(page, "操作失败").click();
  await notices(page).getByRole("button", { name: "重试" }).click();
  await expect(page.getByRole("alert")).toHaveText(["该位置处于离线状态。请重新连接后重试。"]);
});

test("a notice can be answered, and an error stays until it is closed", async ({ page }) => {
  await page.clock.install();
  await button(page, "成功").click();
  await notices(page).getByRole("button", { name: "撤销" }).click();
  await expect(last(page)).toHaveText("已撤销");
  await expect(notice(page, "封面.psd")).toHaveCount(0);
  await button(page, "错误").click();
  const alert = page.getByRole("alert");
  await expect(alert).toContainText("无法移动");
  await page.clock.runFor(60_000);
  await expect(alert).toBeVisible();
  await alert.getByRole("button", { name: "关闭通知" }).focus();
  await page.keyboard.press("Escape");
  await expect(alert).toHaveCount(0);
});

test("the same action again changes the notice, and there are at most three", async ({ page }) => {
  await button(page, "成功").click();
  await button(page, "成功").click();
  await expect(notice(page, "已将多个项目移到")).toHaveCount(1);
  await button(page, "一般").click();
  await button(page, "错误").click();
  await expect(notices(page).locator("> div")).toHaveCount(3);
  await button(page, "进度").click();
  await expect(notices(page).locator("> div")).toHaveCount(3);
  await expect(page.getByRole("alert")).toBeVisible();
});

test("three errors do not hide that something was done, nor how to undo it", async ({ page }) => {
  await button(page, "操作失败").click();
  await page.getByRole("alert").getByRole("button", { name: "重试" }).click();
  await button(page, "错误与原因").click();
  await button(page, "错误").click();
  await expect(page.getByRole("alert")).toHaveCount(3);
  await button(page, "成功").click();
  await expect(notices(page).locator("> div:not([data-leaving])")).toHaveCount(3);
  await notice(page, "封面.psd").getByRole("button", { name: "撤销" }).click();
  await expect(last(page)).toHaveText("已撤销");
  await expect(page.getByRole("alert")).toHaveCount(3);
});

test("the keyboard stays when the text of a notice is pressed", async ({ page }) => {
  await button(page, "新建标签").click();
  const form = dialog(page, "新建标签");
  await form.getByRole("button", { name: "错误" }).click();
  await form.getByRole("textbox").focus();
  await page.getByRole("alert").getByText("无法移动").click();
  await expect(form.getByRole("textbox")).toBeFocused();
});

test("the keyboard goes back when a notice has to wait", async ({ page }) => {
  await button(page, "错误").click();
  await button(page, "进度").click();
  await button(page, "错误与原因").focus();
  await page.getByRole("alert").getByRole("button", { name: "重试" }).focus();
  // Closed by its key, so that the keyboard stays where it is until the work gives way.
  await notice(page, "正在复制").getByRole("button").focus();
  await page.evaluate(() => {
    for (const name of ["错误与原因", "一般"]) {
      const found = [...document.querySelectorAll("button")].find(
        (each) => each.textContent === name,
      );
      found?.click();
    }
  });
  await expect(notice(page, "正在复制")).toHaveCount(0);
  await expect(button(page, "错误与原因")).toBeFocused();
});

test("a text that is too long can be read in a tooltip", async ({ page }) => {
  await button(page, "错误与原因").click();
  const text = page.getByRole("alert").getByText("年度画册最终确认版本");
  await text.hover();
  const tooltip = page.locator("[popover][aria-hidden='true']");
  await expect(tooltip).toBeVisible();
  await expect(tooltip).toContainText("才能移动到其他文件夹");
  await page.mouse.move(5, 5);
  await expect(tooltip).toBeHidden();
  await page.getByRole("alert").getByText("发生内部错误").hover();
  await expect(tooltip).toContainText("GoodFiles");
  await page.mouse.move(5, 5);
  await expect(tooltip).toBeHidden();
  await button(page, "一般").click();
  await notice(page, "路径已复制").getByText("路径已复制").hover();
  await page.waitForTimeout(700);
  await expect(tooltip).toBeHidden();
});

test("work shows how far it is, and one notice tells its end", async ({ page }) => {
  await button(page, "进度").click();
  const bar = page.getByRole("progressbar", { name: "正在复制 1,204 个文件" });
  await expect(bar).toHaveAttribute("aria-valuenow", "0");
  await button(page, "继续").click();
  // It is not 30 % before it is.
  await expect(notice(page, "正在复制")).toContainText("29%");
  await notices(page).getByRole("button", { name: "正在复制 1,204 个文件" }).click();
  await expect(last(page)).toHaveText("已打开传输页");
  await button(page, "完成").click();
  await expect(bar).toHaveCount(0);
  await expect(notices(page).locator("> div")).toHaveText(["已复制 1,204 个文件"]);
});

test("a notice can be used while a dialog is open, and stays when it closes", async ({ page }) => {
  await button(page, "新建标签").click();
  const form = dialog(page, "新建标签");
  await form.getByRole("button", { name: "错误" }).click();
  const alert = page.getByRole("alert");
  await alert.getByRole("button", { name: "关闭通知" }).click();
  await expect(alert).toHaveCount(0);
  await expect(form).toBeVisible();
  await form.getByRole("button", { name: "错误" }).click();
  await expect(alert).toBeVisible();
  // Round and round through both.
  await form.getByRole("button", { name: "新建" }).focus();
  for (const name of ["重试", "关闭通知"]) {
    await page.keyboard.press("Tab");
    await expect(alert.getByRole("button", { name })).toBeFocused();
  }
  await page.keyboard.press("Tab");
  await expect(form.getByRole("textbox")).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(alert.getByRole("button", { name: "关闭通知" })).toBeFocused();
  await form.getByRole("textbox").focus();
  await page.keyboard.press("Escape");
  await expect(form).toHaveCount(0);
  await expect(alert).toBeVisible();
  await alert.getByRole("button", { name: "关闭通知" }).click();
  await expect(alert).toHaveCount(0);
});

test("a double click answers one question, and the next one starts at its safe button", async ({
  page,
}) => {
  await button(page, "连续询问").click();
  const question = dialog(page, "永久删除“印刷预算.xlsx”？");
  await question.getByRole("button", { name: "永久删除" }).dblclick();
  await faded(page);
  await expect(question).toHaveCount(1);
  await expect(question.getByRole("button", { name: "取消" })).toBeFocused();
  await question.getByRole("button", { name: "取消" }).click();
  await dialog(page, "取消传输？").getByRole("button", { name: "取消传输" }).click();
  await expect(last(page)).toHaveText("✓ ✗ ✓");
  await expect(button(page, "连续询问")).toBeFocused();
});

test("the next question starts at its safe button also with the keyboard", async ({ page }) => {
  await button(page, "连续询问").press("Enter");
  const question = dialog(page, "永久删除“印刷预算.xlsx”？");
  await expect(question.getByRole("button", { name: "取消" })).toBeFocused();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await faded(page);
  await expect(question.getByRole("button", { name: "取消" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog(page, "取消传输？")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(last(page)).toHaveText("✓ ✗ ✗");
});

test("the arrow keys go from one button of a question to the other", async ({ page }) => {
  await button(page, "永久删除").first().click();
  const question = dialog(page, "永久删除“印刷预算.xlsx”？");
  await page.keyboard.press("ArrowRight");
  await expect(question.getByRole("button", { name: "永久删除" })).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(question.getByRole("button", { name: "取消" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(last(page)).toHaveText("取消");
});

test("a question has the icon and the words that belong to it", async ({ page }) => {
  await button(page, "永久删除").first().click();
  const remove = dialog(page, "永久删除“印刷预算.xlsx”？").getByRole("button", {
    name: "永久删除",
  });
  await expect(remove.locator("svg")).toBeVisible();
  await expect.poll(async () => Math.round((await remove.boundingBox())?.width ?? 0)).toBe(111);
  await page.keyboard.press("Escape");
  await button(page, "取消传输").click();
  await dialog(page, "取消传输？").getByRole("button", { name: "继续传输" }).click();
  await expect(last(page)).toHaveText("继续传输");
});

test("a password can be typed at once", async ({ page }) => {
  await button(page, "输入密码").click();
  await expect(dialog(page, "输入密码").getByLabel("密码")).toBeFocused();
});

test("the title of a long dialog stays, and a faded end says that there is more", async ({
  page,
}) => {
  await page.goto(sheet({ state: "long" }));
  const long = dialog(page, "长内容");
  const area = long.locator("[data-scroll-area]");
  const end = () =>
    area.evaluate((each) => {
      const { opacity, backgroundImage } = getComputedStyle(each, "::after");
      return backgroundImage.includes("gradient") ? opacity : "none";
    });
  const start = () => area.evaluate((each) => getComputedStyle(each, "::before").opacity);
  await expect.poll(end).toBe("1");
  expect(await start()).toBe("0");
  await area.evaluate((each) => each.scrollTo(0, 400));
  await expect.poll(start).toBe("1");
  await expect(long.getByRole("heading", { name: "长内容" })).toBeInViewport({ ratio: 1 });
  await expect(long.getByText("不会删除文件")).toBeInViewport({ ratio: 1 });
  await area.evaluate((each) => each.scrollTo(0, each.scrollHeight));
  await expect.poll(end).toBe("0");
});

test("without motion the scrim is there at once", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(page.locator("html")).toHaveAttribute("data-motion", "reduced");
  await button(page, "说明").click();
  const times = await dialog(page, "说明").evaluate(
    (element) => getComputedStyle(element, "::backdrop").transitionDuration,
  );
  expect(new Set(times.split(", "))).toEqual(new Set(["0s"]));
});

test("Esc never closes a dialog that wants to stay", async ({ page }) => {
  await button(page, "必须回答").click();
  const must = dialog(page, "必须回答");
  await must.getByRole("heading").click();
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  for (let i = 0; i < 4; i += 1) {
    await page.keyboard.press("Escape");
    await page.waitForTimeout(50);
  }
  await expect(must).toBeVisible();
  await expect(must).toHaveJSProperty("open", true);
});

test("a notice can still be used after the browser has closed a dialog by force", async ({
  page,
}) => {
  await button(page, "错误").click();
  await button(page, "必须回答").click();
  const must = dialog(page, "必须回答");
  await must.evaluate((each) => (each as HTMLDialogElement).close());
  await expect(must).toBeVisible();
  await page.getByRole("alert").getByRole("button", { name: "关闭通知" }).click({ timeout: 2000 });
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("the keyboard gets back also from two dialogs that go at once", async ({ page }) => {
  await button(page, "必须回答").click();
  await button(page, "再打开一个").click();
  await button(page, "同时关闭").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(button(page, "必须回答")).toBeFocused();
});

test("Esc that is held or belongs to an input method closes nothing", async ({ page }) => {
  await button(page, "新建标签").click();
  const form = dialog(page, "新建标签");
  await form.getByRole("textbox").dispatchEvent("keydown", { key: "Escape", isComposing: true });
  await faded(page);
  await expect(form).toBeVisible();
  await form.getByRole("button", { name: "删除此标签…" }).click();
  await page.keyboard.down("Escape");
  await expect(dialog(page, "永久删除“印刷预算.xlsx”？")).toHaveCount(0);
  await page.keyboard.down("Escape");
  await page.keyboard.up("Escape");
  await faded(page);
  await expect(form).toBeVisible();
});

test("a notice has two lines at most", async ({ page }) => {
  await button(page, "错误与原因").click();
  await expect.poll(async () => (await page.getByRole("alert").boundingBox())?.height).toBe(60);
});

test("notices leave the buttons of a dialog free in a small window", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 480 });
  await button(page, "删除标签").click();
  const form = dialog(page, "删除标签");
  await expect(form).toBeVisible();
  for (const name of ["错误", "错误与原因", "进度"]) {
    await button(page, name).evaluate((element: HTMLElement) => element.click());
  }
  await expect(notices(page).locator("> div")).toHaveCount(3);
  await faded(page);
  for (const item of await notices(page).locator("> div").all()) {
    await expect(item).toBeInViewport({ ratio: 1 });
  }
  const [box, ...others] = await Promise.all(
    [
      notices(page),
      form.getByRole("button", { name: "取消" }),
      button(page, "永久删除").last(),
    ].map((each) => each.boundingBox()),
  );
  for (const other of others) {
    if (!box || !other) throw new Error("Not on screen");
    expect(box.y >= other.y + other.height || box.y + box.height <= other.y).toBe(true);
  }
  await form.getByRole("button", { name: "取消" }).click();
  await expect(form).toHaveCount(0);
});

test("a notice that is still moving goes on from where it is", async ({ page }) => {
  await button(page, "错误").click();
  await button(page, "进度").click();
  const jump = await page.getByRole("alert").evaluate(async (item) => {
    for (const animation of item.getAnimations()) {
      animation.pause();
      animation.currentTime = 40;
    }
    const before = item.getBoundingClientRect().top;
    const info = [...document.querySelectorAll("button")].find(
      (each) => each.textContent === "一般",
    );
    info?.click();
    // It is drawn right after the press, and no time goes by for the eye.
    for (let i = 0; i < 20; i += 1) await null;
    return Math.abs(item.getBoundingClientRect().top - before);
  });
  expect(jump).toBeLessThan(1);
});

test("high contrast tells a dangerous button and the keys apart", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await button(page, "成功").click();
  const key = notices(page).locator("kbd kbd, kbd span").first();
  await expect(key).toHaveCSS("border-top-style", "solid");
  await button(page, "永久删除").first().click();
  const question = dialog(page, "永久删除“印刷预算.xlsx”？");
  const color = (name: string) =>
    question
      .getByRole("button", { name })
      .evaluate((element) => getComputedStyle(element).backgroundColor);
  expect(await color("永久删除")).not.toBe(await color("取消"));
});

test("a dialog that does not fit is as wide as the window lets it", async ({ page }) => {
  await page.setViewportSize({ width: 480, height: 480 });
  await button(page, "同步差异").click();
  const question = dialog(page, "同步 3 个项目？");
  await expect(question).toHaveCSS("scale", "1");
  const box = await question.boundingBox();
  expect([box?.x, box?.width]).toEqual([16, 448]);
});

test("the place of the notices is there before the first one", async ({ page }) => {
  await page.goto(`/?${new URLSearchParams({ page: "folder", path: "D:\\工作", lang: "zh-CN" })}`);
  await expect(page.getByRole("log", { name: "通知" })).toBeAttached();
});
