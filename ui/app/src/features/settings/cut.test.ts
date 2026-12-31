import { expect, test } from "vitest";
import { cutFor, type Parts } from "./cut";

/** Every letter is one wide. */
const shown = (parts: Parts, room: number) => {
  const { page, from } = cutFor(parts, room, (text) => text.length);
  const name = page < parts.page.length ? `${parts.page.slice(0, page).trimEnd()}…` : parts.page;
  const line = `${name}${parts.between}${from > 0 ? "…" : ""}${parts.text.slice(from)}`;
  return line.length > room ? `${line.slice(0, room - 1)}…` : line;
};
const parts = (page: string, before: string, match: string, after: string): Parts => ({
  page,
  between: " · ",
  text: before + match + after,
  matches: [{ start: before.length, end: before.length + match.length }],
});

test("what fits stays as it is", () => {
  expect(shown(parts("General", "At ", "start", "up"), 20)).toBe("General · At startup");
});

test("what stands around the match is cut on both sides", () => {
  const long = parts("General", "0123456789", "MATCH", "0123456789");
  expect(shown(long, 23)).toBe("General · …789MATCH012…");
});

test("a side that is short leaves its room to the other one", () => {
  expect(shown(parts("General", "0123456789", "MATCH", "."), 23)).toBe("General · …456789MATCH.");
  expect(shown(parts("General", "a ", "MATCH", "0123456789"), 23)).toBe("General · a MATCH01234…");
});

test("the name of the page goes last, and the match stays", () => {
  const long = parts("Files and views", "0123456789", "MATCHING", "0123456789");
  expect(shown(long, 20)).toBe("Files… · …MATCHING0…");
});

test("matches that stand far apart are not all kept, but the first one is whole", () => {
  const text = "0123ONE456789 TWO 0123456789 THREE";
  const matches = ["ONE", "TWO", "THREE"].map((each) => {
    const start = text.indexOf(each);
    return { start, end: start + each.length };
  });
  const far = { page: "General", between: " · ", text, matches };
  expect(shown(far, 27)).toBe("General · …3ONE456789 TWO …");
  expect(shown(far, 19)).toBe("General · …23ONE45…");
});
