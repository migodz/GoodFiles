import { afterEach, beforeEach, expect, test, vi } from "vitest";

const today = vi.hoisted(() => ({ now: new Date(2026, 11, 30, 11) }));
vi.mock("../../core/params", () => ({ now: () => today.now }));

import { filtersOf, isReversed, isSet, noConditions, onlyFiles, TYPES } from "./conditions";
import { noFilters } from "./session";

const at = (year: number, month: number, day: number) => new Date(year, month - 1, day).getTime();

beforeEach(() => vi.stubEnv("TZ", "Asia/Shanghai"));
afterEach(() => vi.unstubAllEnvs());

test("without conditions everything is searched, commands too", () => {
  expect(filtersOf(noConditions)).toEqual(noFilters);
  expect(onlyFiles(noConditions)).toBe(false);
  expect(onlyFiles({ ...noConditions, within: "D:\\" })).toBe(false);
});

test("every kind of file belongs to one type", () => {
  const { kinds } = filtersOf({ ...noConditions, types: TYPES });
  expect(kinds).toHaveLength(16);
  expect(new Set(kinds).size).toBe(16);
});

test("each type finds what its name says", () => {
  const kindsOf = (type: (typeof TYPES)[number]) =>
    filtersOf({ ...noConditions, types: [type] }).kinds;
  expect(kindsOf("folders")).toEqual(["folder"]);
  expect(kindsOf("documents")).toEqual(["document", "spreadsheet", "presentation", "pdf", "text"]);
  expect(kindsOf("images")).toEqual(["image"]);
  expect(kindsOf("media")).toEqual(["audio", "video"]);
  expect(kindsOf("archives")).toEqual(["archive"]);
  expect(kindsOf("code")).toEqual(["code"]);
});

test("periods end today and begin with a whole day", () => {
  const since = (modified: "today" | "last7Days" | "last30Days") =>
    filtersOf({ ...noConditions, modified }).modifiedAfterMs;
  expect(since("today")).toBe(at(2026, 12, 30));
  expect(since("last7Days")).toBe(at(2026, 12, 24));
  expect(since("last30Days")).toBe(at(2026, 12, 1));
});

test("both days that were chosen are included", () => {
  const modified = { from: "2026-12-01", to: "2026-12-31" };
  const filters = filtersOf({ ...noConditions, modified });
  expect(filters.modifiedAfterMs).toBe(at(2026, 12, 1));
  expect(filters.modifiedBeforeMs).toBe(at(2027, 1, 1) - 1);
  const open = filtersOf({ ...noConditions, modified: { from: "", to: "2026-12-31" } });
  expect(open.modifiedAfterMs).toBeNull();
  expect(open.modifiedBeforeMs).toBe(at(2027, 1, 1) - 1);
});

test("an end before the start, and a year that is being typed, change nothing", () => {
  const reversed = { from: "2026-12-02", to: "2026-12-01" };
  expect(isReversed(reversed)).toBe(true);
  expect(filtersOf({ ...noConditions, modified: reversed })).toEqual(noFilters);
  expect(onlyFiles({ ...noConditions, modified: reversed })).toBe(false);
  const typing = { from: "2026-12-02", to: "0020-12-01" };
  expect(isReversed(typing)).toBe(false);
  expect(filtersOf({ ...noConditions, modified: typing }).modifiedBeforeMs).toBeNull();
  // Too few digits, or too many.
  for (const from of ["0202-01-01", "202608-01-01"]) {
    const conditions = { ...noConditions, modified: { from, to: "" } };
    expect(isSet(conditions, "modified")).toBe(false);
    expect(filtersOf(conditions)).toEqual(noFilters);
  }
});

test("a day is a day, also when the clocks change", () => {
  vi.stubEnv("TZ", "America/New_York");
  today.now = new Date(2026, 10, 3, 11);
  const filters = filtersOf({ ...noConditions, modified: "last7Days" });
  expect(filters.modifiedAfterMs).toBe(at(2026, 10, 28));
  const sunday = { from: "2026-11-01", to: "2026-11-01" };
  const { modifiedAfterMs, modifiedBeforeMs } = filtersOf({ ...noConditions, modified: sunday });
  expect((modifiedBeforeMs ?? 0) - (modifiedAfterMs ?? 0)).toBe(25 * 3_600_000 - 1);
});
