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

test("a percentage is the one that was reached, and never one more", () => {
  const { percent } = new Translator("en", {});
  for (let i = 0; i <= 100; i += 1) expect(percent(i / 100)).toBe(`${i}%`);
  expect(percent(0.299)).toBe("29%");
  expect(percent(0.99999)).toBe("99%");
});
