import { expect, test } from "vitest";
import { CURVE_STEPS } from "../operations/progress";
import { curvePoints } from "./curve";

test("nothing is drawn before a speed is known", () => {
  expect(curvePoints([], 0)).toEqual([]);
  expect(curvePoints([undefined, undefined], 0.02)).toEqual([]);
});

test("the line spans what is done, and never passes it", () => {
  const points = curvePoints(
    Array.from({ length: 36 }, (_, i) => 50 + i),
    0.49,
  );
  expect(points[0]?.[0]).toBe(0);
  expect(points.at(-1)?.[0]).toBe(0.49);
  for (const [i, [x, y]] of points.entries()) {
    expect(x).toBeGreaterThanOrEqual(points[i - 1]?.[0] ?? 0);
    expect(x).toBeLessThanOrEqual(0.49);
    expect(y).toBeGreaterThan(0);
    expect(y).toBeLessThanOrEqual(1);
  }
});

test("a part that was not seen takes the speed that follows", () => {
  const points = curvePoints([undefined, 100, undefined, 50], 4 / CURVE_STEPS);
  const heights = points.slice(0, -1).map(([, y]) => y);
  expect(heights[0]).toBe(heights[1]);
  expect(heights[2]).toBe(heights[3]);
  expect(heights[1]).toBeLessThan(heights[2] ?? 0);
});
