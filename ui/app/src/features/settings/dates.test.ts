import { Translator } from "@goodfiles/i18n";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { agoText, momentInline, momentText } from "./dates";
import en from "./messages/en.json";
import zh from "./messages/zh-CN.json";

const chinese = new Translator("zh-CN", zh);
const english = new Translator("en", en);
const at = (...parts: [number, number, number, number, number]) => new Date(...parts);

beforeEach(() => {
  vi.useFakeTimers({ now: at(2026, 0, 2, 11, 0) });
});
afterEach(() => {
  vi.useRealTimers();
});

test("how long ago is told in the unit that fits", () => {
  const ago = (date: Date) => agoText(date, chinese);
  expect(ago(at(2026, 0, 2, 11, 0))).toBe("刚刚");
  // The clock of a server is a little ahead.
  expect(ago(at(2026, 0, 2, 11, 3))).toBe("刚刚");
  expect(ago(at(2026, 0, 2, 10, 59))).toBe("1 分钟前");
  expect(ago(at(2026, 0, 2, 10, 1))).toBe("59 分钟前");
  expect(ago(at(2026, 0, 2, 10, 0))).toBe("1 小时前");
  expect(ago(at(2026, 0, 2, 0, 5))).toBe("10 小时前");
  expect(ago(at(2026, 0, 1, 23, 50))).toBe("昨天 23:50");
  expect(ago(at(2025, 11, 31, 10, 0))).toBe("2025 年 12 月 31 日");
  expect(agoText(at(2026, 0, 2, 10, 58), english)).toBe("2 minutes ago");
});

test("shortly after midnight, yesterday can be minutes ago", () => {
  vi.setSystemTime(at(2026, 0, 2, 0, 10));
  expect(agoText(at(2026, 0, 1, 23, 50), chinese)).toBe("20 分钟前");
  expect(momentText(at(2026, 0, 1, 23, 50), chinese)).toBe("昨天 23:50");
});

test("a moment has its day and its time", () => {
  expect(momentText(at(2026, 0, 2, 10, 42), chinese)).toBe("今天 10:42");
  expect(momentText(at(2025, 11, 22, 13, 45), chinese)).toBe("2025 年 12 月 22 日 13:45");
  vi.setSystemTime(at(2026, 11, 30, 11, 0));
  expect(momentText(at(2026, 11, 22, 13, 45), chinese)).toBe("12 月 22 日 13:45");
  expect(momentText(at(2026, 11, 22, 13, 45), english)).toBe("Dec 22, 1:45 PM");
});

test("within a sentence, the day has no capital letter", () => {
  expect(momentInline(at(2026, 0, 2, 10, 42), english)).toBe("today at 10:42 AM");
  expect(momentInline(at(2026, 0, 1, 23, 50), english)).toBe("yesterday at 11:50 PM");
  expect(momentInline(at(2026, 0, 2, 10, 42), chinese)).toBe("今天 10:42");
  vi.setSystemTime(at(2026, 11, 30, 11, 0));
  expect(momentInline(at(2026, 11, 22, 13, 45), english)).toBe(
    momentText(at(2026, 11, 22, 13, 45), english),
  );
});
