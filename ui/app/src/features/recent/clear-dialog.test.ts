import { expect, test } from "vitest";
import { startOf } from "./clear-dialog";

test("a range goes back from now, and today begins at midnight", () => {
  const time = new Date(2026, 11, 30, 11, 20);
  expect(startOf("all", time)).toBe(null);
  expect(startOf("lastHour", time)).toBe(new Date(2026, 11, 30, 10, 20).getTime());
  expect(startOf("today", time)).toBe(new Date(2026, 11, 30).getTime());
  expect(startOf("last7Days", time)).toBe(new Date(2026, 11, 23, 11, 20).getTime());
});
