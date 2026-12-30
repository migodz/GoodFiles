import { expect, test } from "vitest";
import { positionOf } from "./floating";

const room = { width: 1000, height: 800 };
const size = { width: 200, height: 300 };
const at = (left: number, top: number, width = 0, height = 0) => ({
  left,
  top,
  right: left + width,
  bottom: top + height,
});
const below = { side: "below", align: "start", gap: 4 } as const;

test("it opens below, and above where only that has room", () => {
  expect(positionOf(at(100, 100, 30, 30), size, room, below)).toEqual({
    x: 100,
    y: 134,
    turned: false,
  });
  expect(positionOf(at(100, 700, 30, 30), size, room, below)).toEqual({
    x: 100,
    y: 396,
    turned: true,
  });
});

test("it stays inside the window", () => {
  expect(positionOf(at(950, 100, 30, 30), size, room, below).x).toBe(792);
  expect(positionOf(at(100, 200, 30, 400), size, room, below).y).toBe(492);
  expect(positionOf(at(0, 0), { width: 1200, height: 900 }, room, below)).toMatchObject({
    x: 8,
    y: 8,
  });
});

test("a menu at the pointer opens away from the edges, not under the pointer", () => {
  const point = { side: "point", align: "start", gap: 0 } as const;
  expect(positionOf(at(990, 790), size, room, point)).toMatchObject({ x: 790, y: 490 });
});

test("a second menu overlaps the first by 4 px, on either side", () => {
  const right = { side: "right", align: "start", gap: -4 } as const;
  expect(positionOf(at(100, 100, 200, 32), size, room, right).x).toBe(296);
  expect(positionOf(at(700, 100, 200, 32), size, room, right)).toMatchObject({
    x: 504,
    turned: true,
  });
});
