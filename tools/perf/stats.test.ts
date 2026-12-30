import { expect, test } from "vitest";
import { type Change, compare, judge, partsFor, percentile, type Samples } from "./stats";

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

/** `length` values, of which `share` are `slow` and spread evenly. */
const mixed = (length: number, usual: number, slow: number, share: number) =>
  Array.from({ length }, (_, i) =>
    Math.floor((i + 1) * share) > Math.floor(i * share) ? slow : usual,
  );

test.each([0.05, 0.25, 0.49, 0.51, 1])("%d of the frames coming late is worse", (share) => {
  const name = "scroll: frame interval";
  const [change] = compare(
    { [name]: mixed(600, 15.6, 15.6, 0) },
    { [name]: mixed(600, 15.6, 31.2, share) },
  );
  expect(change?.worse).toBe(true);
  expect(change?.slowAfter).toBeCloseTo(share * 100, 0);
});

test("late frames that the other build has too, and a few more, are not worse", () => {
  const name = "scroll: frame interval";
  const worse = (before: number, after: number) =>
    compare(
      { [name]: mixed(600, 15.6, 31.2, before) },
      { [name]: mixed(600, 15.6, 31.2, after) },
    )[0]?.worse;
  expect(worse(0, 0.01)).toBe(false);
  expect(worse(0.1, 0.14)).toBe(false);
  expect(worse(0.1, 0.2)).toBe(true);
  expect(worse(0.2, 0)).toBe(false);
});

test("a key press that is slow every now and then is worse, one slow press is not", () => {
  const worse = (after: number[]) =>
    compare({ "key to picture": mixed(200, 4.4, 4.4, 0) }, { "key to picture": after })[0]?.worse;
  expect(worse(mixed(200, 4.4, 60, 1 / 4))).toBe(true);
  expect(worse(mixed(200, 4.4, 60, 1 / 100))).toBe(false);
  expect(worse([4.4, 4.4, 4.4, 4.4, 60])).toBe(false);
});

test("key presses that wait for the next frame are worse only when there are more of them", () => {
  const worse = (before: number, after: number) =>
    compare(
      { "key to picture": mixed(400, 3.4, 14, before) },
      { "key to picture": mixed(400, 3.4, 14, after) },
    )[0]?.worse;
  // The 95th percentile is 3.4 for the first build and 14 for the second.
  expect(worse(0.04, 0.06)).toBe(false);
  expect(worse(0.06, 0.04)).toBe(false);
  expect(worse(0.05, 0.1)).toBe(true);
  expect(worse(0, 0.05)).toBe(true);
  // More than chance, but fewer than 4 percentage points.
  expect(worse(0.01, 0.04)).toBe(false);
});

test("the same share of slow key presses is worse when they become slower", () => {
  const worse = (slow: number) =>
    compare(
      { "key to picture": mixed(400, 3.4, 14, 0.05) },
      { "key to picture": mixed(400, 3.4, slow, 0.05) },
    )[0]?.worse;
  expect(worse(15)).toBe(false);
  expect(worse(30)).toBe(true);
});

test("a few more slow samples among few are chance, many more are not", () => {
  const name = "scroll bar at rest: work";
  const worse = (before: number, after: number) =>
    compare(
      { [name]: mixed(60, 20, 38, before / 60) },
      { [name]: mixed(60, 20, 38, after / 60) },
    )[0]?.worse;
  expect(worse(2, 6)).toBe(false);
  expect(worse(6, 10)).toBe(false);
  expect(worse(2, 14)).toBe(true);
});

test("one stop of the computer changes nothing, whichever build it happens in", () => {
  const worse = (before: number[], after: number[]) =>
    compare({ "key to picture": before }, { "key to picture": after })[0]?.worse;
  const usual = mixed(399, 3.4, 14, 0.05);
  const slower = mixed(399, 3.4, 30, 0.05);
  expect(worse([...usual, 3.4], [...usual, 500])).toBe(false);
  expect(worse([...usual, 500], [...slower, 3.4])).toBe(true);
});

test("a measurement that is new has nothing to compare with", () => {
  expect(compare({}, { start: [1] })).toEqual([]);
});

test("a measurement that is gone counts as worse", () => {
  expect(compare({ start: [1] }, {})[0]?.worse).toBe(true);
  expect(compare({ start: [1] }, { start: [] })[0]?.worse).toBe(true);
});

test("half a millisecond more work in every frame is worse, although no frame is late yet", () => {
  const name = "scroll: work per frame";
  const worse = (before: number[], after: number[]) =>
    compare({ [name]: before }, { [name]: after })[0]?.worse;
  expect(worse([2.9, 3, 3, 3.1, 3.2], [3.7, 3.8, 3.8, 3.9, 4])).toBe(true);
  expect(worse([2.9, 3, 3, 3.1, 3.2], [3, 3.2, 3.3, 3.3, 3.4])).toBe(false);
});

test("a few samples with missing rows are worse than none", () => {
  const name = "scroll bar: missing rows";
  const worse = (before: number, after: number) =>
    compare({ [name]: mixed(1500, 0, 40, before) }, { [name]: mixed(1500, 0, 40, after) })[0]
      ?.worse;
  expect(worse(0, 0.1)).toBe(true);
  expect(worse(0, 4 / 1500)).toBe(true);
  // One stop of the computer.
  expect(worse(0, 3 / 1500)).toBe(false);
  expect(worse(0, 0)).toBe(false);
  expect(worse(0.01, 0.015)).toBe(false);
  expect(worse(0.01, 0.03)).toBe(true);
});

/** Key presses, of which `share` wait for the next frame. */
const keys = (share: number) => mixed(400, 3.3, 15, share);

const twice = async (before: number[], after: number[], again: [number[], number[]]) => {
  const samples: [Samples, Samples] = [
    { key: [...before], sort: [30, 30, 30] },
    { key: [...after], sort: [30, 30, 30] },
  ];
  const asked: string[][] = [];
  let first: Change[] = [];
  const verdict = await judge(...samples, async (names, changes) => {
    asked.push(names);
    first = changes;
    samples[0].key?.push(...again[0]);
    samples[1].key?.push(...again[1]);
  });
  return { ...verdict, asked, first };
};

test("a build that is not worse is measured once", async () => {
  const { asked, suspects, changes, worse } = await twice(keys(0.06), keys(0.07), [[], []]);
  expect(asked).toEqual([]);
  expect(suspects).toEqual([]);
  expect(changes.filter((change) => change.worse)).toEqual([]);
  expect(worse).toEqual([]);
});

test("a chance difference is gone with twice the samples", async () => {
  // The shares of two measurements of the same build.
  const { asked, first, worse } = await twice(keys(0.035), keys(0.085), [keys(0.07), keys(0.06)]);
  expect(asked).toEqual([["key"]]);
  expect(first.find(({ name }) => name === "key")?.worse).toBe(true);
  expect(worse).toEqual([]);
});

test("a build that stays worse is worse", async () => {
  const slower = mixed(400, 3.3, 30, 0.1);
  const { suspects, worse } = await twice(keys(0.06), slower, [keys(0.06), slower]);
  expect(suspects).toEqual(["key"]);
  expect(worse).toEqual(["key"]);
});

test("a measure that is missing stays missing", async () => {
  const { worse } = await judge({ start: [1, 1, 1] }, {}, async () => undefined);
  expect(worse).toEqual(["start"]);
});

test("a measure that only the second measurement finds worse does not count", async () => {
  const before: Samples = { a: [10, 10, 10], b: [10, 10, 10] };
  const after: Samples = { a: [30, 30, 30], b: [10, 10, 10] };
  const { changes, worse } = await judge(before, after, async () => {
    after.b = [30, 30, 30];
  });
  expect(changes.filter((change) => change.worse)).toHaveLength(2);
  expect(worse).toEqual(["a"]);
});

test("a measure that only the second measurement can compare counts", async () => {
  // Every start of the other build was covered the first time.
  const before: Samples = { a: [10, 10, 10], start: [] };
  const after: Samples = { a: [30, 30, 30], start: [900, 900, 900] };
  const { suspects, worse } = await judge(before, after, async () => {
    before.start = [500, 500, 500];
  });
  expect(suspects).toEqual(["a"]);
  expect(worse).toEqual(["a", "start"]);
});

test("only the starts that measure something suspicious are repeated", () => {
  expect(partsFor(["key to picture", "memory"])).toEqual({ round: true, rows: false });
  expect(partsFor(["scroll bar at rest: work"])).toEqual({ round: false, rows: true });
  expect(partsFor(["scroll: missing rows"])).toEqual({ round: false, rows: true });
  expect(partsFor(["sort", "scroll bar: missing rows"])).toEqual({ round: true, rows: true });
});
