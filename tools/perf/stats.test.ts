import { expect, test } from "vitest";
import { compare, percentile } from "./stats";

test("percentiles take a measured value", () => {
  const values = [5, 1, 4, 2, 3];
  expect(percentile(values, 0.5)).toBe(3);
  expect(percentile(values, 0.95)).toBe(5);
  expect(percentile([7], 0.99)).toBe(7);
});

test("a slower build is found, noise and small differences are not", () => {
  const worse = (before: number[], after: number[]) =>
    compare({ start: before }, { start: after })[0]?.worse;
  expect(worse([100, 102, 98], [130, 128, 135])).toBe(true);
  expect(worse([100, 102, 98], [100, 99, 400])).toBe(false);
  expect(worse([5, 5, 5], [6, 6, 6])).toBe(false);
  expect(worse([100, 102, 98], [80, 82, 81])).toBe(false);
});

test("a measurement that is new has nothing to compare with", () => {
  expect(compare({}, { start: [1] })).toEqual([]);
});

test("a measurement that is gone counts as worse", () => {
  expect(compare({ start: [1] }, {})[0]?.worse).toBe(true);
  expect(compare({ start: [1] }, { start: [] })[0]?.worse).toBe(true);
});
