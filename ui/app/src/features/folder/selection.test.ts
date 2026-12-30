import { describe, expect, test } from "vitest";
import { Selection } from "./selection";

describe("Selection", () => {
  test("adds, toggles and counts entries", () => {
    const some = Selection.of([2, 5, 2]);
    expect(some.size).toBe(2);
    expect(some.toggled(5).has(5)).toBe(false);
    expect(some.toggled(9).in(Uint32Array.of(9, 5, 4, 2))).toEqual(Uint32Array.of(9, 5, 2));
    expect(some.size).toBe(2);
  });

  test("forgets entries that are gone", () => {
    const left = Selection.of([1, 2, 3]).within(Uint32Array.of(3, 1, 7));
    expect(left.size).toBe(2);
    expect(left.has(2)).toBe(false);
  });
});
