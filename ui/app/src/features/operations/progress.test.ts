import type { OperationStatus } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { advance, CURVE_STEPS, type Progress, percentOf, timeLeft, withHistory } from "./progress";
import { sampleStatus } from "./sample";

const status = (change: Partial<OperationStatus>) =>
  sampleStatus({
    totalItems: 10,
    totalBytes: 1000,
    bytesPerSecond: 100,
    remainingMs: 10_000,
    ...change,
  });

test("the percentage never goes back", () => {
  const first = advance(undefined, status({ doneBytes: 500 }), 0);
  const second = advance(first, status({ doneBytes: 480 }), 250);
  expect(second.fraction).toBe(0.5);
  // More was found to copy.
  expect(advance(second, status({ doneBytes: 600, totalBytes: 2000 }), 500).fraction).toBe(0.5);
});

test("the percentage is unknown until the size is, and full only at the end", () => {
  expect(advance(undefined, status({ state: "preparing", doneBytes: 1 }), 0).fraction).toBeNull();
  expect(percentOf(advance(undefined, status({ doneBytes: 999 }), 0).fraction ?? 0)).toBe(99);
  const done = status({ state: "done", totalBytes: 0, totalItems: 0 });
  expect(advance(undefined, done, 0).fraction).toBe(1);
});

test("items count when there are no bytes, for example when deleting", () => {
  const progress = advance(undefined, status({ totalBytes: 0, doneItems: 4 }), 0);
  expect(progress.fraction).toBe(0.4);
});

/** The seconds shown after each estimate, one estimate per second. */
function shownFor(estimates: readonly number[]): number[] {
  let progress: Progress | undefined;
  return estimates.map((seconds, i) => {
    progress = advance(progress, status({ remainingMs: seconds * 1000 }), i * 1000);
    return (progress.remaining?.ms ?? Number.NaN) / 1000;
  });
}

test("the remaining time counts down while the estimate wavers", () => {
  const shown = shownFor([100, 112, 84, 110, 85, 108, 83, 104]);
  for (const [i, seconds] of shown.entries()) {
    if (i > 0) expect(seconds).toBeLessThan((shown[i - 1] ?? 0) + 3);
  }
  expect(shown.at(-1)).toBeGreaterThan(85);
  expect(shown.at(-1)).toBeLessThan(100);
});

test("the remaining time follows a lasting change within a few seconds", () => {
  const shown = shownFor([100, 400, 399, 398, 397, 396]);
  expect(shown.at(-1)).toBeGreaterThan(396 * 0.9);
});

test("what is written does not go back and forth while the speed wavers", () => {
  const TOTAL = 600;
  for (const [part, most] of [
    [0.05, 0],
    [0.1, 0],
    [0.2, 2],
  ] as const) {
    let progress: Progress | undefined;
    const written: number[] = [];
    let done = 0;
    for (let second = 0; done < TOTAL - 1; second++) {
      const speed = 1 + part * Math.sin((second / 10) * 2 * Math.PI);
      done += speed;
      const remainingMs = ((TOTAL - done) / speed) * 1000;
      progress = advance(progress, status({ remainingMs }), second * 1000);
      const { unit, count } = progress.remaining?.shown ?? { unit: "hours", count: 0 };
      written.push(count * { seconds: 1, minutes: 60, hours: 3600 }[unit]);
    }
    const back = written.filter((time, i) => time > (written[i - 1] ?? Number.POSITIVE_INFINITY));
    expect(back.length).toBeLessThanOrEqual(most);
  }
});

test("a long time does not go up and down while the speed is noisy", () => {
  // The same numbers every time, spread around 0 like a bell with a width of 1.
  let seed = 7;
  const random = () => {
    seed = (seed * 16_807) % 2_147_483_647;
    return seed / 2_147_483_647;
  };
  const noise = () => Math.sqrt(-2 * Math.log(random())) * Math.cos(2 * Math.PI * random());
  let progress: Progress | undefined;
  let last = Number.POSITIVE_INFINITY;
  let rises = 0;
  for (let second = 0; second < 4200; second++) {
    const remainingMs = ((4200 - second) * 1000) / (1 + 0.1 * noise());
    progress = advance(progress, status({ remainingMs }), second * 1000);
    const { unit, count } = progress.remaining?.shown ?? { unit: "hours", count: 0 };
    const written = count * { seconds: 1, minutes: 60, hours: 3600 }[unit];
    if (written > last) rises++;
    last = written;
  }
  expect(rises).toBeLessThanOrEqual(1);
});

test("the remaining time changes at most once a second", () => {
  const first = advance(undefined, status({ remainingMs: 60_000 }), 0);
  const soon = advance(first, status({ remainingMs: 90_000 }), 750);
  expect(soon.remaining).toBe(first.remaining);
});

test("there is no remaining time while paused", () => {
  const first = advance(undefined, status({}), 0);
  expect(advance(first, status({ state: "paused" }), 2000).remaining).toBeNull();
});

test("times are rounded up, and more coarsely when they are not reliable", () => {
  const at = (ms: number, coarse = false) => timeLeft(ms, coarse);
  expect(at(8_200)).toEqual({ unit: "seconds", count: 9 });
  expect(at(0)).toEqual({ unit: "seconds", count: 1 });
  expect(at(41_000)).toEqual({ unit: "seconds", count: 45 });
  expect(at(55_500)).toEqual({ unit: "minutes", count: 1 });
  expect(at(10.2 * 60_000)).toEqual({ unit: "minutes", count: 11 });
  expect(at(11 * 60_000, true)).toEqual({ unit: "minutes", count: 15 });
  expect(at(62 * 60_000)).toEqual({ unit: "hours", count: 2 });
});

test("the curve keeps the speed of every part and leaves gaps where nothing was seen", () => {
  let progress = advance(undefined, status({ doneBytes: 100, bytesPerSecond: 40 }), 0);
  progress = advance(progress, status({ doneBytes: 101, bytesPerSecond: 60 }), 250);
  const step = Math.floor(0.1 * CURVE_STEPS);
  expect(progress.curve).toHaveLength(step + 1);
  expect(progress.curve[step]).toBe(50);
  expect(progress.curve[0]).toBeUndefined();
  const paused = advance(progress, status({ state: "paused", bytesPerSecond: 0 }), 500);
  expect(paused.curve).toBe(progress.curve);
});

test("what happened before this window fills the gaps of the curve, and nothing else", () => {
  const seen = advance(undefined, status({ doneBytes: 500, bytesPerSecond: 90 }), 0);
  const points = [
    { doneBytes: 0, bytesPerSecond: 10 },
    { doneBytes: 250, bytesPerSecond: 20 },
    { doneBytes: 500, bytesPerSecond: 30 },
  ];
  const { curve } = withHistory(seen, points, 1000);
  expect(curve[0]).toBe(10);
  expect(curve[CURVE_STEPS / 4]).toBe(20);
  expect(curve[CURVE_STEPS / 2]).toBe(90);
  expect(withHistory(seen, points, 0)).toBe(seen);
});
