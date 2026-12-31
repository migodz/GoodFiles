import type { FileKind, RecentItem } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { arrange, countTypes, groupOf } from "./groups";
import { startOf } from "./periods";
import { noFilter } from "./state";

/** A Wednesday. */
const TODAY = new Date(2026, 11, 30, 11);
const day = (month: number, date: number, year = 2026) => new Date(year, month - 1, date, 18, 30);

test.each([
  [day(12, 31), "future"],
  [new Date(2026, 11, 30, 23, 59), "today"],
  [new Date(2026, 11, 30, 0, 0), "today"],
  [day(12, 29), "yesterday"],
  [day(12, 28), "earlierThisWeek"],
  [day(12, 27), "lastWeek"],
  [day(12, 21), "lastWeek"],
  [day(12, 20), "earlierThisMonth"],
  [day(11, 30), "lastMonth"],
  [day(10, 31), "earlierThisYear"],
  [day(12, 31, 2025), "earlier"],
])("%s belongs to %s", (date, group) => {
  expect(groupOf(date, TODAY)).toBe(group);
});

test("on a Monday nothing is earlier this week, and in January last month is last year", () => {
  expect(groupOf(day(12, 26), new Date(2026, 11, 28, 9))).toBe("lastWeek");
  expect(groupOf(day(12, 2, 2025), new Date(2026, 0, 20))).toBe("lastMonth");
});

const item = (path: string, date: Date, kind: FileKind = "document"): RecentItem => ({
  path,
  kind,
  folder: kind === "folder",
  openedMs: date.getTime(),
});
const files = [
  item("D:\\a.docx", TODAY),
  item("D:\\b.jpg", day(12, 29), "image"),
  item("D:\\c.pdf", day(12, 29), "pdf"),
  item("D:\\d.psd", day(12, 2), "design"),
];
const folders = [item("D:\\Work", TODAY, "folder")];
const keys = (...args: Parameters<typeof arrange>) => arrange(...args).lines.map(({ key }) => key);

test("folders come first, then the groups with their files", () => {
  expect(keys({ files, folders }, noFilter, new Set(["yesterday"]), TODAY)).toEqual([
    "item:d:\\work",
    "group:today",
    "item:d:\\a.docx",
    "group:yesterday",
    "group:earlierThisMonth",
    "item:d:\\d.psd",
  ]);
});

test("the filter keeps any of the types within the period", () => {
  const filter = { types: new Set(["documents", "images"] as const), period: "last7Days" } as const;
  expect(keys({ files, folders }, filter, new Set(), TODAY)).toEqual([
    "group:today",
    "item:d:\\a.docx",
    "group:yesterday",
    "item:d:\\b.jpg",
    "item:d:\\c.pdf",
  ]);
  expect([...countTypes([...folders, ...files], "last7Days", TODAY)]).toEqual([
    ["folders", 1],
    ["documents", 2],
    ["images", 1],
  ]);
});

test("the filter begins where clearing the same period does", () => {
  const begin = startOf("last7Days", TODAY);
  const both = [item("D:\\in.txt", new Date(begin)), item("D:\\out.txt", new Date(begin - 1))];
  const filter = { types: new Set<never>(), period: "last7Days" } as const;
  expect(keys({ files: both, folders: [] }, filter, new Set(), TODAY)).toEqual([
    "group:lastWeek",
    "item:d:\\in.txt",
  ]);
});
