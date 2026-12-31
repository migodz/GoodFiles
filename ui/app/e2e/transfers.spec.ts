import type { OperationStatus } from "@goodfiles/contracts";
import { expect, type Page, test } from "@playwright/test";
import { sampleStatus } from "../src/features/operations/sample";
import { allRead, hostSays, sentTo } from "./host";

const open = async (page: Page, state = "") => {
  const query = new URLSearchParams({ page: "transfers", state, lang: "zh-CN", theme: "light" });
  await page.goto(`/?${query}`);
  await allRead(page);
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
};
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const records = (page: Page) => page.getByRole("list").last().getByRole("listitem");

test("pausing all tasks turns into going on with all of them", async ({ page }) => {
  await open(page);
  await button(page, "全部暂停").click();
  await expect(button(page, "全部继续")).toBeVisible();
  await expect(page.getByText("已暂停")).toHaveCount(2);
  await button(page, "全部继续").click();
  await expect(button(page, "全部暂停")).toBeVisible();
});

test("the arrow keys go from pause to cancel, as one stop of the Tab key", async ({ page }) => {
  await open(page);
  const task = page.getByRole("region", { name: "复制“花絮原片”" });
  const [pause, cancel] = [
    task.getByRole("button", { name: "暂停" }),
    task.getByRole("button", { name: "取消" }),
  ];
  await pause.focus();
  await page.keyboard.press("ArrowRight");
  await expect(cancel).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(
    page.getByRole("region", { name: "解压“活动照片.zip”" }).getByRole("button", { name: "暂停" }),
  ).toBeFocused();
});

test("a speed of one's own is chosen with the keyboard, and only a whole number", async ({
  page,
}) => {
  await open(page);
  await button(page, "不限速").focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  const input = page.getByLabel("最高速度（MB/s）");
  await expect(input).toBeFocused();
  await input.fill("0");
  await page.keyboard.press("Enter");
  await expect(page.getByText("请输入不小于 1 的整数。")).toBeVisible();
  await input.fill("25");
  await page.keyboard.press("Enter");
  await expect(button(page, "不超过 25 MB/s")).toBeVisible();
  await expect(input).toHaveCount(0);
});

test("failed items are tried again or left out one by one", async ({ page }) => {
  await open(page, "failed");
  await button(page, "以管理员身份重试").click();
  await expect(page.getByText("1 个项目需要管理员权限")).toHaveCount(0);
  await button(page, "查看详细信息").click();
  await expect(button(page, "隐藏详细信息")).toHaveAttribute("aria-expanded", "true");
  await button(page, "跳过“报价单.xlsx”").click();
  await expect(page.getByText("报价单.xlsx")).toHaveCount(0);
  await expect(page.getByText("1 个项目未能复制")).toBeVisible();
  await button(page, "重试“补充协议与往来确认函.docx”").click();
  await expect(page.getByText("个项目未能复制")).toHaveCount(0);
  await button(page, "重新复制").click();
  await expect(page.getByText("校验未通过")).toHaveCount(0);
});

test("what failed can still be tried again after the records were cleared", async ({ page }) => {
  await open(page, "failed");
  await expect(button(page, "以管理员身份重试")).toBeVisible();
  await records(page).last().click({ button: "right" });
  await page.getByRole("menuitem", { name: "清除已完成的记录" }).click();
  await expect.poll(() => sentTo(page, "ops.clearTransfers")).toHaveLength(1);
  await page.waitForTimeout(200);
  await expect(button(page, "以管理员身份重试")).toBeVisible();
});

test("records are reached with the arrow keys, and cleared from their menu", async ({ page }) => {
  await open(page, "ended");
  await records(page).first().focus();
  await page.keyboard.press("ArrowDown");
  await expect(records(page).nth(1)).toBeFocused();
  await page.keyboard.press("End");
  await expect(records(page).last()).toBeFocused();
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "清除已完成的记录" }).click();
  await expect(page.getByText("没有传输任务")).toBeVisible();
});

test("a record opens the place of its items", async ({ page }) => {
  await open(page, "ended");
  await records(page).first().focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "归档", exact: true })).toBeVisible();
});

test("a transfer that stopped says why, and goes on", async ({ page }) => {
  await open(page, "interrupted");
  await expect(page.getByText("的连接已断开")).toBeVisible();
  await button(page, "立即重试").click();
  await expect(page.getByText("的连接已断开")).toHaveCount(0);
  await button(page, "继续传输").click();
  await expect(page.getByText("空间不足")).toHaveCount(0);
});

/** The host tells the state of one of the sample tasks, or of a new one. */
const status = (page: Page, change: Partial<OperationStatus>) =>
  hostSays(page, "ops.statusChanged", sampleStatus(change));

test("a menu ends with its task, and does not go over to the next one", async ({ page }) => {
  await open(page);
  const [first] = (await sentTo(page, "ops.speedHistory")) as { task: number }[];
  await page.getByRole("region", { name: "复制“花絮原片”" }).click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "暂停" })).toBeVisible();
  await status(page, { task: first?.task ?? 0, state: "done" });
  await expect(page.getByRole("menu")).toHaveCount(0);
  expect(await sentTo(page, "ops.pause")).toEqual([]);
});

test("the question names the transfer that it is about", async ({ page }) => {
  await open(page);
  await page
    .getByRole("region", { name: "复制“花絮原片”" })
    .getByRole("button", { name: "取消" })
    .click();
  await expect(page.getByRole("dialog")).toContainText("复制“花絮原片”。");
});

test("an archive keeps its name in another place", async ({ page }) => {
  await open(page);
  const summary = { ...sampleStatus().operation, kind: "compress" as const, sample: "印刷素材" };
  await status(page, {
    task: 50,
    state: "paused",
    hasChanges: false,
    operation: { ...summary, target: "E:\\备份\\印刷素材.zip" },
    paused: { kind: "diskFull", path: "E:\\", missingBytes: 1024 ** 3 },
  });
  await button(page, "更改目标位置").click();
  await expect
    .poll(() => sentTo(page, "ops.changeTarget"))
    .toEqual([{ task: 50, target: "D:\\工作\\归档\\印刷素材.zip" }]);
});

test("the keyboard stays on the page when a question was answered and its button is gone", async ({
  page,
}) => {
  await open(page);
  await button(page, "处理").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("ArrowDown");
  for (let i = 0; i < 6 && (await page.locator("dialog[open]").count()) > 0; i++) {
    await page.keyboard.press("Control+Enter");
    await page.keyboard.press("Enter");
  }
  await expect(page.locator("dialog[open]")).toHaveCount(0);
  await expect(page.locator("body")).not.toBeFocused();
});

test("records are read again when the last failure was left out", async ({ page }) => {
  await open(page, "none");
  const failure = { id: 1, error: { code: "inUse" as const, path: "D:\\a.txt" } };
  const failed = { task: 50, failures: [failure], failedItems: 1 };
  await status(page, { ...failed, state: "partial" });
  await expect(button(page, "查看详细信息").first()).toBeVisible();
  const before = (await sentTo(page, "ops.journal")).length;
  await status(page, { task: 50, state: "done" });
  await expect.poll(async () => (await sentTo(page, "ops.journal")).length).toBe(before + 1);
});

test("the details list what the banner counts, and all of it is tried again", async ({ page }) => {
  await open(page, "failed");
  await expect(page.getByText("2 个项目未能复制")).toBeVisible();
  await button(page, "查看详细信息").click();
  await expect(page.getByRole("button", { name: /^重试“/ })).toHaveCount(2);
  await button(page, "全部重试").click();
  const [asked] = (await sentTo(page, "ops.retryFailed")) as { failures: number[] }[];
  expect(asked?.failures).toHaveLength(2);
});
