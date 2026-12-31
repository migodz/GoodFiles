import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { dayNumber, watchDay } from "./dates";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

test("every midnight is noticed, also after the clock was put back", () => {
  vi.setSystemTime(new Date(2026, 11, 30, 23, 50));
  const days: number[] = [];
  const stop = watchDay((day) => days.push(day));
  vi.setSystemTime(new Date(2026, 11, 30, 23, 49));
  vi.advanceTimersByTime(20 * 60_000);
  expect(days.at(-1)).toBe(dayNumber(new Date(2026, 11, 31)));
  vi.advanceTimersByTime(24 * 3_600_000);
  expect(days.at(-1)).toBe(dayNumber(new Date(2027, 0, 1)));
  stop();
  const { length } = days;
  vi.advanceTimersByTime(48 * 3_600_000);
  expect(days).toHaveLength(length);
});
