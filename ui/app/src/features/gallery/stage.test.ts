import { expect, test, vi } from "vitest";
import { addressOf } from "./picture";
import { assign } from "./stage";
import { fit } from "./tile";

vi.stubGlobal("devicePixelRatio", 1);

const picture = (width: number, height: number) => ({
  url: "u",
  width,
  height,
  durationMs: null,
  approximate: false,
});

test("a row keeps its element, and those of rows that left are used again", () => {
  expect(assign([], [4, 5, 6])).toEqual([4, 5, 6]);
  expect(assign([4, 5, 6], [6, 7, 8])).toEqual([7, 8, 6]);
  expect(assign([4, 5, 6], [5])).toEqual([-1, 5, -1]);
  expect(assign([-1, 5, -1], [5, 6, 7, 8])).toEqual([6, 5, 7, 8]);
});

test("a picture is asked for in the width that is needed, in steps", () => {
  expect(addressOf(picture(1500, 1000), 200, 133)).toBe("u?w=256");
  // Cropped to a square: the sides that are cut off count as well.
  expect(addressOf(picture(3000, 1000), 200, 200)).toBe("u?w=640");
  expect(addressOf({ ...picture(1, 1), url: null }, 200, 200)).toBeNull();
});

test("a picture on a plate is complete and not enlarged", () => {
  expect(fit(picture(1500, 1000), 168, 114)).toEqual({ width: 168, height: 112 });
  expect(fit(picture(700, 1400), 168, 114)).toEqual({ width: 57, height: 114 });
  expect(fit(picture(32, 32), 168, 114)).toEqual({ width: 32, height: 32 });
  expect(fit({ ...picture(32, 32), approximate: true }, 168, 114).height).toBe(114);
});
