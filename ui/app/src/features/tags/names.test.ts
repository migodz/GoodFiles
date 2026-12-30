import type { Tag, TagColor } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { moved, neighbour, rarestColor, tagProblem } from "./names";

const tag = (id: string, color: TagColor = "amber"): Tag => ({
  id,
  name: id,
  color,
  sidebar: true,
});
const tags = [tag("A"), tag("B", "green"), tag("C", "rose")];
const ids = (list: readonly Tag[]) => list.map(({ id }) => id).join("");

test("names are compared without letter case and spaces, except with the own one", () => {
  expect(tagProblem(" a ", tags)).toBe("exists");
  expect(tagProblem("a", tags, "A")).toBeNull();
  expect(tagProblem("  ", tags)).toBe("empty");
  expect(tagProblem("D", tags)).toBeNull();
});

test("a new tag gets the first of the colors that are used least", () => {
  expect(rarestColor([])).toBe("amber");
  expect(rarestColor(tags)).toBe("blue");
});

test("a tag moves within the list and not beyond its ends", () => {
  expect(ids(moved(tags, "A", 2))).toBe("BCA");
  expect(ids(moved(tags, "C", -1))).toBe("CAB");
  expect(ids(moved(tags, "B", 9))).toBe("ACB");
  expect(moved(tags, "B", 1)).toBe(tags);
  expect(moved(tags, "?", 1)).toBe(tags);
});

test("the next tag is selected when one is deleted", () => {
  expect(neighbour(tags, "A")).toBe("B");
  expect(neighbour(tags, "C")).toBe("B");
  expect(neighbour(tags.slice(0, 1), "A")).toBeNull();
});
