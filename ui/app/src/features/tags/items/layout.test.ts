import { expect, test } from "vitest";
import { below, groupsOf, heightOf, itemOf, lineAt, linesOf, tilesFor, viewOf } from "./layout";
import { DEFAULT_VIEW } from "./state";

const item = (path: string, modifiedMs: number) =>
  itemOf({ path, state: "present", kind: "image", size: 1, modifiedMs });
const items = (counts: Record<string, number>) =>
  Object.entries(counts).flatMap(([folder, count], i) =>
    Array.from({ length: count }, (_, j) => item(`D:\\${folder}\\${j}.jpg`, 1000 - 10 * i - j)),
  );
const metrics = { columns: 5, item: 100, head: 36, gap: 20, groupGap: 26 };
const shape = (counts: Record<string, number>) =>
  linesOf(groupsOf(items(counts), DEFAULT_VIEW), metrics).map(
    ({ heads, items: own }) =>
      `${heads.map(({ group, column }) => `${group.folder.slice(3)}@${column}`).join(" ")}: ${own.length}`,
  );

test("small groups share a line, and one that does not fit begins the next", () => {
  expect(shape({ a: 2, b: 3, c: 1, d: 2, e: 2, f: 3, g: 2 })).toEqual([
    "a@0 b@2: 5",
    "c@0 d@1 e@3: 5",
    "f@0 g@3: 5",
  ]);
  expect(shape({ a: 3, b: 3 })).toEqual(["a@0: 3", "b@0: 3"]);
});

test("a group with more than a line has lines of its own", () => {
  expect(shape({ a: 1, b: 7, c: 1 })).toEqual(["a@0: 1", "b@0: 5", ": 2", "c@0: 1"]);
});

test("lines know their place, and the ones on screen are found by it", () => {
  const lines = linesOf(groupsOf(items({ a: 7, b: 1 }), DEFAULT_VIEW), metrics);
  expect(lines.map(({ top, height }) => [top, height])).toEqual([
    [0, 136],
    [156, 100],
    [282, 136],
  ]);
  expect(heightOf(lines)).toBe(418);
  expect([0, 135, 136, 256, 500].map((y) => lineAt(lines, y))).toEqual([0, 0, 1, 2, 3]);
  expect(heightOf([])).toBe(0);
});

test("the arrow keys go to the nearest item of the next line", () => {
  const lines = linesOf(groupsOf(items({ a: 7, b: 1 }), DEFAULT_VIEW), metrics);
  expect(below(lines, 1, 1)).toBe(6);
  expect(below(lines, 4, 1)).toBe(6);
  expect(below(lines, 6, 1)).toBe(7);
  expect(below(lines, 7, 1)).toBe(7);
  expect(below(lines, 6, -1)).toBe(1);
});

test("groups follow their latest item, and folders ignore the letter case", () => {
  const all = [item("D:\\B\\1", 1), item("D:\\a\\1", 2), item("D:\\b\\2", 3)];
  expect(groupsOf(all, DEFAULT_VIEW).map(({ items: own }) => own.length)).toEqual([2, 1]);
  const flat = groupsOf(all, { ...DEFAULT_VIEW, byFolder: false, sort: "name", descending: false });
  expect(flat).toHaveLength(1);
  expect(flat[0]?.items.map(({ name }) => name)).toEqual(["1", "1", "2"]);
});

test("items have the width and the number that the design shows", () => {
  expect(tilesFor(1100, 2, false)).toMatchObject({ columns: 5, width: 205.6, ground: 138 });
  expect(tilesFor(996, 2, true)).toMatchObject({ columns: 5, width: 184.8, ground: 112 });
  expect(tilesFor(100, 4, false).columns).toBe(1);
});

test("a view that cannot be read becomes the usual one", () => {
  expect(viewOf(null)).toEqual(DEFAULT_VIEW);
  expect(viewOf({ mode: "columns", size: 9, byFolder: false })).toEqual({
    ...DEFAULT_VIEW,
    byFolder: false,
  });
});
