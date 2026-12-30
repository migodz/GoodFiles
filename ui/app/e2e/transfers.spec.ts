import { expect, type Page, test } from "@playwright/test";

const open = async (page: Page, state = "") => {
  const query = new URLSearchParams({ page: "transfers", state, lang: "zh-CN", theme: "light" });
  await page.goto(`/?${query}`);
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
