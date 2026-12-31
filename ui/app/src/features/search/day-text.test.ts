import { expect, test, vi } from "vitest";

vi.mock("../../core/params", () => ({ now: () => new Date(2026, 7, 15, 11) }));

import { dayFrom, dayText } from "./day-text";

test("a day can be typed in each usual way", () => {
  const ways = ["2026/8/1", "2026-08-01", "2026.8.1", "20260801", "2026年8月1日", "2026 8 1"];
  for (const text of [...ways, "8/1/2026", " ２０２６／８／１ "]) {
    expect(dayFrom(text, false)).toBe("2026-08-01");
  }
});

test("without a year it is the last one that has been, once typing is done", () => {
  expect(dayFrom("8/1", false)).toBeNull();
  expect(dayFrom("8/1", true)).toBe("2026-08-01");
  expect(dayFrom("8月15日", true)).toBe("2026-08-15");
  expect(dayFrom("12-20", true)).toBe("2025-12-20");
});

test("what is no day is not taken for one", () => {
  for (const text of ["2026", "2026/8", "2026/2/30", "2026/13/1", "8/1/20", "0202/1/1", "昨天"]) {
    expect(dayFrom(text, true)).toBeNull();
  }
  expect(dayFrom("  ", true)).toBe("");
  expect(dayFrom("2028/2/29", false)).toBe("2028-02-29");
});

test("a day is shown as its language writes it, and can be typed like that", () => {
  expect(dayText("2026-08-01", "zh-CN")).toBe("2026/8/1");
  expect(dayText("2026-08-01", "en")).toBe("8/1/2026");
  expect(dayText("", "en")).toBe("");
});
