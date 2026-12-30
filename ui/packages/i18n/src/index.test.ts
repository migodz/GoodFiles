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
