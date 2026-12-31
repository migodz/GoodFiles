import { expect, test } from "vitest";
import { remaining } from "./remaining";

const SECOND = 1000;
const MINUTE = 60 * SECOND;

test("minutes are counted up, and the last one in steps of ten seconds", () => {
  const says = (ms: number) => {
    const { text, count } = remaining(ms);
    return [text.split(".").at(-1), count];
  };
  expect(says(15 * MINUTE)).toEqual(["expiresMinutes", 15]);
  expect(says(3 * MINUTE + 1)).toEqual(["expiresMinutes", 4]);
  expect(says(MINUTE)).toEqual(["expiresMinutes", 1]);
  expect(says(MINUTE - 1)).toEqual(["expiresSeconds", 60]);
  expect(says(50 * SECOND)).toEqual(["expiresSeconds", 50]);
  expect(says(41 * SECOND)).toEqual(["expiresSeconds", 50]);
  expect(says(1)).toEqual(["expiresSeconds", 10]);
  // The host ends it a moment later.
  expect(says(-300)).toEqual(["expiresSeconds", 10]);
});

test("it is looked at again when the text has changed, and not before", () => {
  let ms = 2 * MINUTE + 30 * SECOND;
  const seen: number[] = [];
  for (;;) {
    const { count, again } = remaining(ms);
    seen.push(count);
    if (again === null) break;
    expect(remaining(ms - again + 50).count).toBe(count);
    ms -= again;
  }
  expect(seen).toEqual([3, 2, 60, 50, 40, 30, 20, 10]);
});
