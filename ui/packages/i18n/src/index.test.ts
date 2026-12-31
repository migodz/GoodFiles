import { expect, test } from "vitest";
import { resolveLocale, Translator } from "./index";

test("the first supported language wins, English is the fallback", () => {
  expect(resolveLocale(["zh-Hans-CN", "en-US"])).toBe("zh-CN");
  expect(resolveLocale(["ja-JP", "en-GB"])).toBe("en");
  expect(resolveLocale(["fr-FR"])).toBe("en");
});

test("plurals follow the language", () => {
  const items = "{count, plural, one {# item} other {# items}}";
  const en = new Translator("en", { items });
  expect(en.t("items", { count: 1 })).toBe("1 item");
  expect(en.t("items", { count: 1200 })).toBe("1,200 items");
  expect(en.t("missing.key")).toBe("missing.key");
});

test("sizes match the design", () => {
  const zh = new Translator("zh-CN", {});
  expect(zh.bytes(0)).toBe("0 B");
  expect(zh.bytes(25_794_970)).toBe("24.6 MB");
  expect(zh.bytes(327_155_712)).toBe("312 MB");
  expect(zh.bytes(1_181_116_006)).toBe("1.1 GB");
});

test("dates follow the typography of each language", () => {
  const date = new Date(2026, 11, 28, 9, 5);
  const zh = new Translator("zh-CN", {});
  expect(zh.day(date)).toBe("12 月 28 日");
  expect(zh.day(date, true)).toBe("2026 年 12 月 28 日");
  expect(zh.time(date)).toBe("09:05");
  const en = new Translator("en", {});
  expect(en.day(date, true)).toBe("Dec 28, 2026");
  expect(en.time(date)).toBe("9:05 AM");
  expect(en.time(new Date(2026, 11, 28, 18, 30))).toBe("6:30 PM");
  expect(en.time(new Date(2026, 11, 28))).toBe("12:00 AM");
});

test("Chinese text keeps a space to Latin letters and digits in values, and adds no other", () => {
  const used = "{time}使用，可访问 {path}，由“{app}”添加";
  const values = { path: "D:\\工作", app: "Code" };
  const zh = new Translator("zh-CN", { used });
  expect(zh.t("used", { ...values, time: "昨天 16:20" })).toBe(
    "昨天 16:20 使用，可访问 D:\\工作，由“Code”添加",
  );
  expect(zh.t("used", { ...values, time: "5 分钟前" })).toBe(
    "5 分钟前使用，可访问 D:\\工作，由“Code”添加",
  );
  const before = new Translator("zh-CN", { named: "移到{name}中" });
  expect(before.t("named", { name: "Work" })).toBe("移到 Work 中");
  expect(before.t("named", { name: "工作 2" })).toBe("移到工作 2 中");
});
