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

test("a word or a number stays whole where the start is cut off", () => {
  const before = "一二三四五六七八九十";
  expect(parts(`${before}300 克特种纸与十二个字的说明纸张`, [26, 28]).join("")).toBe(
    "…300 克特种纸与十二个字的说明[纸张]",
  );
});

test("a long passage is cut to what can be seen", () => {
  const all = passageParts({
    text: "纸张和".repeat(700),
    page: null,
    highlights: Array.from({ length: 700 }, (_, i) => ({ start: i * 3, end: i * 3 + 2 })),
  });
  expect(all.map(({ text }) => text).join("")).toHaveLength(161);
  expect(all.length).toBeLessThanOrEqual(110);
});

test("a character is not cut in half at the end either", () => {
  const all = parts(`纸张${"a".repeat(157)}🍂🍂`, [0, 2]);
  expect(all.at(-2)).toBe("a".repeat(157));
  expect(all.at(-1)).toBe("…");
});

test("matches that are empty, repeated or beyond the end neither repeat nor lose text", () => {
  expect(parts("abcdefghij", [0, 6], [2, 4], [6, 6])).toEqual(["[abcdef]", "ghij"]);
  expect(parts("abcdefghij", [4, 6], [0, 2])).toEqual(["abcd", "[ef]", "ghij"]);
  expect(parts("abc", [1, 9])).toEqual(["a", "[bc]"]);
  expect(parts("abc", [20, 22])).toEqual(["abc"]);
});
