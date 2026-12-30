import { expect, test } from "vitest";
import { columnsIn, neighbour, type Row, rowsOf, successor } from "./rows";

const rows: Row[] = [
  { part: "all", cells: [{ key: "all", at: 1 }] },
  ...rowsOf("files", ["f1", "f2", "f3", "f4"], 4),
  ...rowsOf("folders", ["d1", "d2", "d3", "d4", "d5", "d6"], 6),
  ...rowsOf("places", ["p1", "p2", "p3", "p4"], 3),
];
const go = (from: string, ...keys: string[]) =>
  keys.reduce((at, key) => neighbour(rows, at, `Arrow${key}`) ?? at, from);

test("left and right stay in the row", () => {
  expect(go("f1", "Right", "Right")).toBe("f3");
  expect(go("f1", "Left")).toBe("f1");
  expect(go("f4", "Right")).toBe("f4");
});

test("up and down go to what is nearest above or below", () => {
  expect(go("f2", "Down")).toBe("d3");
  expect(go("f3", "Down")).toBe("d4");
  expect(go("f1", "Up")).toBe("all");
  expect(go("all", "Down")).toBe("f4");
  expect(go("d6", "Down")).toBe("p3");
  expect(go("p3", "Down")).toBe("p4");
  expect(go("p4", "Down")).toBe("p4");
  expect(go("all", "Up")).toBe("all");
});

test("Home and End lead to the ends of the page", () => {
  expect(neighbour(rows, "d3", "Home")).toBe("all");
  expect(neighbour(rows, "d3", "End")).toBe("p4");
});

test("as many columns as the width has room for", () => {
  expect(columnsIn(1100, 200, 20, 4)).toBe(4);
  expect(columnsIn(860, 200, 20, 4)).toBe(4);
  expect(columnsIn(859, 200, 20, 4)).toBe(3);
  expect(columnsIn(1100, 140, 18, 6)).toBe(6);
  expect(columnsIn(100, 280, 18, 3)).toBe(1);
});

test("the next one takes the place of an item that is gone", () => {
  const without = (...gone: string[]) =>
    rowsOf(
      "files",
      ["f1", "f2", "f3", "f4"].filter((key) => !gone.includes(key)),
      4,
    );
  expect(successor(rows, without("f2"), "f2")).toBe("f3");
  expect(successor(rows, without("f4"), "f4")).toBe("f3");
  expect(successor(rows, without("f1", "f2", "f3", "f4"), "f2")).toBe(null);
});
