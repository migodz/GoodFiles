import { mkdirSync } from "node:fs";
import type { AskParams } from "@goodfiles/contracts";
import { expect, type Page, test } from "@playwright/test";

/** What features/ai/mock-ask.ts offers as long as no page sends requests. */
declare const sampleAi: {
  ask: (name: string, change?: { automatic?: boolean }) => Promise<{ kind: string }>;
  close: () => void;
  received: AskParams[];
  fail: (code: "modelChanged" | "consentRequired") => void;
};

const NOW = "2026-12-30T11:00";
const FOLDER = { page: "folder", path: "D:\\工作", now: NOW };

/** `state` is one of those in features/ai/mock.ts, or of `openFirst` after `_`. */
async function start(page: Page, state: string, query: Record<string, string> = {}) {
  await page.goto(`/?${new URLSearchParams({ ...FOLDER, state: `ai-${state}`, ...query })}`);
  await expect(page.getByRole("tab").first()).toBeVisible();
}
/** Starts a request, and keeps its answer for `answers`. */
const ask = (page: Page, name: string, change = {}) =>
  page.evaluate(
    ([name, change]) => {
      const all = globalThis as unknown as { answers: string[] };
      all.answers ??= [];
      void sampleAi.ask(name, change).then(({ kind }) => all.answers.push(kind));
    },
    [name, change] as const,
  );
const answers = (page: Page) =>
  page.evaluate(() => (globalThis as unknown as { answers: string[] }).answers);
const received = (page: Page) =>
  page.evaluate(() => sampleAi.received.map(({ allowed, service }) => ({ allowed, service })));
const stored = (page: Page) =>
  page.evaluate(() => JSON.parse(sessionStorage.getItem("settings") ?? "{}"));

const consent = (page: Page) => page.getByRole("dialog", { name: /^允许 AI/ });
const button = (page: Page, name: string) => consent(page).getByRole("button", { name });
const setup = (page: Page) => page.getByRole("dialog", { name: "云端模型", exact: true });
const field = (page: Page, label: string) =>
  setup(page)
    .locator("input")
    .and(page.getByLabel(label, { exact: true }));
const press = (page: Page, name: string) =>
  setup(page).getByRole("button", { name, exact: true }).click();
const outcome = (page: Page) => setup(page).getByRole("status");
const settings = (page: Page) => page.getByRole("dialog", { name: "设置" });
const model = (page: Page, name: string) =>
  settings(page).getByRole("radiogroup", { name: "模型" }).getByRole("radio", { name });
const CLOUD = "https://api.anthropic.com";
const KEY = "sample-key-4711";

test.use({ locale: "zh-CN", colorScheme: "light" });

test("Enter allows it once, for as long as the page is open", async ({ page }) => {
  await start(page, "cloud");
  await ask(page, "images");
  await expect(consent(page)).toHaveAccessibleName("允许 AI 读取 10 张图片的画面？");
  await expect(consent(page)).toHaveAccessibleDescription("读取的信息将发送至 Anthropic。");
  await expect(button(page, "仅本次允许")).toBeFocused();
  expect(await received(page)).toEqual([]);
  await page.keyboard.press("Enter");
  await expect(consent(page)).toBeHidden();
  await expect.poll(() => answers(page)).toEqual(["started"]);
  await ask(page, "images");
  await expect.poll(() => answers(page)).toEqual(["started", "started"]);
  const sent = { allowed: ["images"], service: CLOUD };
  expect(await received(page)).toEqual([sent, sent]);
  expect(await stored(page)).toEqual({});
  await page.evaluate(() => sampleAi.close());
  await ask(page, "images");
  await expect(consent(page)).toBeVisible();
});

test("nothing is read without an answer", async ({ page }) => {
  await start(page, "ready");
  await ask(page, "contents");
  await expect(consent(page)).toBeVisible();
  // Beside the dialog.
  await page.mouse.click(5, 400);
  await expect(consent(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(consent(page)).toBeHidden();
  await ask(page, "contents");
  await button(page, "不允许").click();
  await expect.poll(() => answers(page)).toEqual(["refused", "refused"]);
  expect(await received(page)).toEqual([]);
  expect(await stored(page)).toEqual({});
});

test("always is stored for what was listed, and then nothing is asked", async ({ page }) => {
  await start(page, "ready");
  await ask(page, "mixed");
  await expect(consent(page)).toContainText("读取范围：文件内容、图片画面。");
  await expect(consent(page)).toContainText("读取的信息仅在本机处理。");
  await button(page, "始终允许").click();
  await expect.poll(() => answers(page)).toEqual(["started"]);
  await expect
    .poll(() => stored(page))
    .toEqual({ "ai.readContents": "allow", "ai.readImages": "allow" });
  await ask(page, "contents");
  await expect.poll(() => answers(page)).toEqual(["started", "started"]);
});

test("another model is asked for again with everything it would read", async ({ page }) => {
  await start(page, "cloud-allowed");
  await page.evaluate(() => sampleAi.fail("modelChanged"));
  await ask(page, "images");
  await expect(consent(page)).toContainText("读取范围：文件名和属性、图片画面。");
  // Meant for what was there before.
  await button(page, "仅本次允许").click();
  await expect(consent(page)).toBeVisible();
  expect(await received(page)).toHaveLength(1);
  await expect(async () => {
    await button(page, "仅本次允许").click({ timeout: 200 });
    await expect(consent(page)).toBeHidden({ timeout: 200 });
  }).toPass();
  await expect.poll(() => answers(page)).toEqual(["started"]);
  expect((await received(page)).at(-1)).toEqual({ allowed: ["names", "images"], service: CLOUD });
});

test("what nobody has started asks no question", async ({ page }) => {
  await start(page, "ready");
  await ask(page, "similar", { automatic: true });
  await expect.poll(() => answers(page)).toEqual(["needsConsent"]);
  await expect(consent(page)).toBeHidden();
});

test("a model that is not there comes before the question", async ({ page }) => {
  await start(page, "missing");
  await ask(page, "images");
  await expect.poll(() => answers(page)).toEqual(["problem"]);
  await expect(consent(page)).toBeHidden();
});

test("choosing the cloud model sets it up first", async ({ page }) => {
  await start(page, "ready", { settings: "settings.ai" });
  await model(page, "云端模型").click();
  await expect(setup(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(setup(page)).toBeHidden();
  await expect(model(page, "本地模型")).toBeChecked();
  await model(page, "云端模型").click();
  await expect(setup(page).getByRole("button", { name: "移除" })).toHaveCount(0);
  await expect(field(page, "模型")).toHaveValue("claude-sonnet-5-6");
  await expect(setup(page).getByRole("button", { name: "保存" })).toBeDisabled();
  await expect(setup(page).getByRole("button", { name: "测试连接" })).toBeDisabled();
  await field(page, "API 密钥").fill(KEY);
  await page.keyboard.press("Enter");
  await expect(setup(page)).toBeHidden();
  await expect(model(page, "云端模型")).toBeChecked();
  await expect(settings(page)).toContainText("已配置，Anthropic");
  expect(await stored(page)).toEqual({ "ai.model": "cloud" });
});

test("the test says how it went, until something changes", async ({ page }) => {
  await start(page, "cloud_setup");
  await expect(outcome(page)).toHaveText("测试连接时不发送任何文件内容。");
  await press(page, "测试连接");
  await expect(outcome(page)).toHaveText("连接正常");
  for (const [address, key, text] of [
    ["https://slow.example.net", KEY, "正在测试连接"],
    [CLOUD, "wrong", "API 密钥无效或已过期。"],
    [
      "https://network.example.net",
      KEY,
      "无法连接到 network.example.net。请检查网络连接，或改用本地模型。",
    ],
    [
      "https://rateLimited.example.net",
      KEY,
      "ratelimited.example.net 暂时限制了请求。请稍后重试。",
    ],
    [
      "https://quotaExceeded.example.net",
      KEY,
      "quotaexceeded.example.net 账户的用量已达上限。请稍后重试，或改用本地模型。",
    ],
    ["https://internal.example.net", KEY, "连接失败。请检查接口地址。"],
  ] as const) {
    await field(page, "接口地址").fill(address);
    await field(page, "API 密钥").fill(key);
    await expect(outcome(page)).toHaveText("测试连接时不发送任何文件内容。");
    await press(page, "测试连接");
    await expect(outcome(page)).toHaveText(text);
  }
  expect(await stored(page)).toEqual({});
});

test("a key is hidden, belongs to its service and is gone afterwards", async ({ page }) => {
  const logged: string[] = [];
  page.on("console", (message) => logged.push(message.text()));
  await start(page, "cloud", { settings: "settings.ai" });
  await settings(page).getByRole("button", { name: "配置…" }).click();
  const key = field(page, "API 密钥");
  await expect(key).toHaveAttribute("placeholder", "已保存，留空则不更改");
  await expect(key).toHaveValue("");
  await expect(setup(page).getByRole("button", { name: "显示密钥" })).toHaveCount(0);
  await key.fill(KEY);
  await expect(key).toHaveAttribute("type", "password");
  await press(page, "显示密钥");
  await expect(key).toHaveAttribute("type", "text");
  await press(page, "隐藏密钥");
  await expect(key).toHaveAttribute("type", "password");
  await field(page, "接口地址").fill("https://relay.example.net");
  await expect(key).not.toHaveAttribute("placeholder");
  await expect(key).toHaveAccessibleDescription("更改服务商或接口地址后，需要重新输入密钥。");
  await key.fill("");
  await expect(setup(page).getByRole("button", { name: "保存" })).toBeDisabled();
  await key.fill(KEY);
  // It fades out without the key.
  await press(page, "取消");
  const kept = () =>
    page.evaluate(() => ({
      page: [...document.querySelectorAll("input")].map(({ value }) => value).join(),
      stores: JSON.stringify({ ...sessionStorage, ...localStorage }),
      address: location.href,
    }));
  expect(JSON.stringify(await kept())).not.toContain(KEY);
  expect(logged.join()).not.toContain(KEY);
  await settings(page).getByRole("button", { name: "配置…" }).click();
  await expect(field(page, "API 密钥")).toHaveValue("");
  await field(page, "API 密钥").fill(KEY);
  await press(page, "保存");
  await expect(setup(page)).toBeHidden();
  expect(JSON.stringify(await kept())).not.toContain(KEY);
  expect(logged.join()).not.toContain(KEY);
});

test("another service has to be allowed anew", async ({ page }) => {
  await start(page, "cloud-allowed", { settings: "settings.ai" });
  await settings(page).getByRole("button", { name: "配置…" }).click();
  await setup(page).getByRole("combobox", { name: "服务商" }).click();
  await page.getByRole("option", { name: "Sample Cloud" }).click();
  await expect(field(page, "接口地址")).toHaveValue("https://api.example.com/v1");
  await expect(field(page, "模型")).toHaveValue("sample-large");
  await field(page, "API 密钥").fill("wrong");
  await press(page, "保存");
  await expect(outcome(page)).toHaveText("配置未能保存。请重试。");
  // Before anything else, so that they are never too wide.
  const asked = { "ai.readContents": "ask", "ai.readImages": "ask" };
  expect(await stored(page)).toEqual(asked);
  await field(page, "API 密钥").fill(KEY);
  await press(page, "保存");
  await expect(settings(page)).toContainText("已配置，Sample Cloud");
  await expect(settings(page).getByRole("log")).toContainText("部分 AI 读取权限已恢复");
  expect(await stored(page)).toEqual(asked);
});

test("the setup is only removed after a question", async ({ page }) => {
  await start(page, "cloud-allowed", { settings: "settings.ai" });
  await settings(page).getByRole("button", { name: "配置…" }).click();
  await press(page, "移除");
  const asking = page.getByRole("dialog", { name: "移除云端模型的配置？" });
  await expect(asking.getByRole("button", { name: "取消" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(asking).toBeHidden();
  await expect(setup(page)).toBeVisible();
  await press(page, "移除");
  await asking.getByRole("button", { name: "移除配置" }).click();
  await expect(setup(page)).toBeHidden();
  await expect(settings(page)).toContainText("尚未配置");
  await expect(model(page, "云端模型")).toBeChecked();
  expect(await stored(page)).toEqual({ "ai.readContents": "ask", "ai.readImages": "ask" });
});

test("a model is written or chosen from the list", async ({ page }) => {
  await start(page, "cloud_setup");
  const input = field(page, "模型");
  const list = page.getByRole("listbox", { name: "模型" });
  const options = list.getByRole("option");
  await input.focus();
  await page.keyboard.press("Alt+ArrowDown");
  await expect(options).toHaveText(["claude-sonnet-5-6", "claude-opus-5-6", "claude-haiku-5-5"]);
  await expect(input).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(input).toHaveValue("claude-opus-5-6");
  await expect(list).toBeHidden();
  await expect(setup(page)).toBeVisible();
  await input.fill("hai");
  await expect(options).toHaveText(["claude-haiku-5-5"]);
  // Only the list closes.
  await page.keyboard.press("Escape");
  await expect(list).toBeHidden();
  await expect(setup(page)).toBeVisible();
  await expect(input).toHaveValue("hai");
  await input.fill("my-own-model");
  await expect(list).toBeHidden();
  const toggle = setup(page).getByRole("button", { name: "显示选项" });
  await toggle.click();
  await expect(options).toHaveCount(3);
  await toggle.click();
  await expect(list).toBeHidden();
  // What the service has named itself takes the place of what was suggested.
  await press(page, "测试连接");
  await expect(outcome(page)).toHaveText("连接正常");
  await expect(input).toHaveValue("my-own-model");
  await toggle.click();
  await options.filter({ hasText: "anthropic-next" }).click();
  await expect(input).toHaveValue("anthropic-next");
  await expect(input).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(setup(page).getByRole("button", { name: "测试连接" })).toBeFocused();
});

mkdirSync("test-results/screenshots", { recursive: true });
const english: Record<string, string> = {
  模型: "Model",
  接口地址: "Endpoint",
  "API 密钥": "API key",
  测试连接: "Test connection",
  移除: "Remove",
  显示密钥: "Show key",
  显示选项: "Show options",
};
const outcomes = {
  passed: [CLOUD, ""],
  testing: ["https://slow.example.net", KEY],
  "key-invalid": [CLOUD, "wrong"],
  unreachable: ["https://network.example.net", KEY],
  "rate-limited": ["https://rateLimited.example.net", KEY],
  quota: ["https://quotaExceeded.example.net", KEY],
  failed: ["https://internal.example.net", KEY],
} as const;

for (const [theme, lang] of [
  ["light", "zh-CN"],
  ["dark", "zh-CN"],
  ["light", "en"],
  ["dark", "en"],
] as const) {
  test(`every state of the setup is photographed: ${theme} ${lang}`, async ({ page }) => {
    const say = (text: string) => (lang === "en" ? (english[text] ?? text) : text);
    const photograph = (name: string) =>
      page.screenshot({
        animations: "disabled",
        path: `test-results/screenshots/ai-setup-${name}-${theme}-${lang}.png`,
      });
    await start(page, "cloud_setup", { theme, lang });
    const dialog = page.getByRole("dialog").first();
    const click = (name: string) =>
      dialog.getByRole("button", { name: say(name), exact: true }).click();
    for (const [name, [address, key]] of Object.entries(outcomes)) {
      await dialog.getByLabel(say("接口地址")).fill(address);
      await dialog.getByLabel(say("API 密钥"), { exact: true }).fill(key);
      const before = await dialog.getByRole("status").textContent();
      await click("测试连接");
      await expect(dialog.getByRole("status")).not.toHaveText(before ?? "");
      await photograph(name);
    }
    await click("显示密钥");
    await photograph("key-shown");
    await dialog.getByLabel(say("接口地址")).fill(CLOUD);
    await click("显示选项");
    await expect(page.getByRole("option").first()).toBeVisible();
    await photograph("models");
    await page.keyboard.press("Escape");
    await click("移除");
    await expect(page.getByRole("dialog")).toHaveCount(2);
    await photograph("remove");
  });
}
