import { expect, test } from "vitest";
import { passageParts } from "./passage";

const parts = (text: string, ...highlights: [start: number, end: number][]) =>
  passageParts({
    text,
    page: null,
    highlights: highlights.map(([start, end]) => ({ start, end })),
  }).map((part) => (part.matched ? `[${part.text}]` : part.text));

test("the matches are marked in one line", () => {
  expect(parts("纸张\n与印刷纸张", [0, 2], [6, 8])).toEqual(["[纸张]", " 与印刷", "[纸张]"]);
});

test("a match far into the passage is in sight", () => {
  const before = "一二三四五六七八九十".repeat(3);
  expect(parts(`${before}纸张`, [30, 32])).toEqual(["…", "九十一二三四五六七八九十", "[纸张]"]);
});

test("nothing is cut for a single character", () => {
  expect(parts("一二三四五六七八九十一二三纸张", [13, 15])[0]).toBe("一二三四五六七八九十一二三");
});

test("a character is never cut in half", () => {
  // The ninth place is the second half of the first picture.
  expect(parts(`1234567🍂${"a".repeat(11)}纸张`, [20, 22]).join("")).toContain("…🍂");
});
