import { expect, test } from "vitest";
import { type NewName, problemOf, type RuleSpec, renamed } from "./rules";

const OCTOBER = new Date(2026, 9, 18, 23, 59).getTime();
const file = (name: string) => ({ name, isFolder: false, dateMs: OCTOBER });
const apply = (name: string, specs: RuleSpec[], index = 0) =>
  renamed(
    file(name),
    specs.map((spec, id) => ({ ...spec, id })),
    index,
  );
/** New parts in brackets, each with those of its rule. */
const marked = ({ pieces }: NewName) =>
  pieces.map(({ text, rule }) => (rule === null ? text : `[${rule}:${text}]`)).join("");

const replace = (find: string, replacement: string): RuleSpec => ({
  kind: "replace",
  find,
  replacement,
});

test("the rules of the design give the names of the design", () => {
  const rules: RuleSpec[] = [
    replace("IMG_", "样片_"),
    { kind: "date", format: "20261018", at: "start" },
    { kind: "case", part: "extension", to: "lower" },
  ];
  expect(marked(apply("IMG_4021.jpg", rules))).toBe("[1:20261018_][0:样片_]4021.jpg");
  expect(marked(apply("DSC00318.JPG", rules))).toBe("[1:20261018_]DSC00318[2:.jpg]");
});

test("text is replaced everywhere, in any case, and taken literally", () => {
  expect(apply("img a IMG b.img", [replace("Img", "x")]).text).toBe("x a x b.img");
  expect(apply("a.b(1).txt", [replace(".b(1)", "$&")]).text).toBe("a$&.txt");
  expect(apply("a.b.txt", [replace("", "x")]).text).toBe("a.b.txt");
  expect(apply("aaa.txt", [replace("a", "aa")]).text).toBe("aaaaaa.txt");
});

test("each rule works with the result of the one before", () => {
  const first = replace("a", "b");
  expect(apply("a.txt", [first, replace("b", "c")]).text).toBe("c.txt");
  expect(apply("a.txt", [replace("b", "c"), first]).text).toBe("b.txt");
  expect(marked(apply("xay.txt", [first, replace("xb", "z")]))).toBe("[1:z]y.txt");
});

test("a rule that changes a part of another leaves the rest of it marked", () => {
  const text: RuleSpec = { kind: "text", text: "abc", at: "start" };
  expect(marked(apply("x.txt", [text, { kind: "remove", at: "start", count: 1 }]))).toBe(
    "[0:bc]x.txt",
  );
  expect(marked(apply("x.txt", [text, replace("cx", "")]))).toBe("[0:ab].txt");
});

test("dates come in three forms", () => {
  const date = (format: "20261018" | "2026-10-18" | "261018", at: "start" | "end") =>
    apply("a.txt", [{ kind: "date", format, at }]).text;
  expect(date("20261018", "start")).toBe("20261018_a.txt");
  expect(date("2026-10-18", "end")).toBe("a_2026-10-18.txt");
  expect(date("261018", "start")).toBe("261018_a.txt");
});

test("numbers count up and get more digits when they need them", () => {
  const number: RuleSpec = { kind: "number", start: 9, digits: 2, at: "end" };
  expect([0, 1, 91].map((index) => apply("a.txt", [number], index).text)).toEqual([
    "a_09.txt",
    "a_10.txt",
    "a_100.txt",
  ]);
});

test("without a name there is nothing to join", () => {
  const all: RuleSpec = { kind: "remove", at: "start", count: 99 };
  const number: RuleSpec = { kind: "number", start: 1, digits: 2, at: "start" };
  expect(apply("holiday.jpg", [all, number]).text).toBe("01.jpg");
});

test("upper and lower case change words, and only marks those that differ", () => {
  const to = (name: string, change: "lower" | "upper" | "capitalize") =>
    marked(apply(name, [{ kind: "case", part: "name", to: change }]));
  expect(to("Brand GUIDE v2.PDF", "lower")).toBe("[0:brand] [0:guide] v2.PDF");
  expect(to("straße.txt", "upper")).toBe("[0:STRASSE].txt");
  expect(to("my OLD photo.jpg", "capitalize")).toBe("[0:My] [0:Old] [0:Photo].jpg");
  expect(to("样片 a.jpg", "upper")).toBe("样片 [0:A].jpg");
});

test("characters are removed as people count them", () => {
  const remove = (name: string, at: "start" | "end", count: number) =>
    apply(name, [{ kind: "remove", at, count }]).text;
  expect(remove("abcdef.txt", "start", 2)).toBe("cdef.txt");
  expect(remove("abcdef.txt", "end", 2)).toBe("abcd.txt");
  expect(remove("👨‍👩‍👧合影.jpg", "start", 1)).toBe("合影.jpg");
  expect(remove("cafe\u0301.txt", "end", 1)).toBe("caf.txt");
  expect(remove("abc.txt", "end", 0)).toBe("abc.txt");
  expect(remove("👍.txt", "end", 0)).toBe("👍.txt");
});

test("a folder has no extension", () => {
  const rule = { id: 1, kind: "case", part: "extension", to: "upper" } as const;
  const folder = { name: "V1.beta", isFolder: true, dateMs: 0 };
  expect(renamed(folder, [rule], 0).text).toBe("V1.beta");
  expect(renamed(folder, [{ ...replace("beta", "2"), id: 2 }], 0).text).toBe("V1.2");
});

test("a name that is lost or not allowed is a problem", () => {
  const all: RuleSpec = { kind: "remove", at: "end", count: 99 };
  expect(problemOf(file("a.jpg"), apply("a.jpg", [all]))).toBe("empty");
  expect(problemOf(file(".env"), apply(".env", []))).toBeNull();
  expect(problemOf(file("a.jpg"), apply("a.jpg", [replace("a", "b:c")]))).toBe("characters");
  expect(problemOf(file("a"), apply("a", [replace("a", "NUL")]))).toBe("reserved");
});

test("a word keeps its apostrophe, and only its first letter becomes a capital", () => {
  const capitals: RuleSpec = { kind: "case", part: "name", to: "capitalize" };
  expect(apply("don't STOP it’s 'quoted'.txt", [capitals]).text).toBe(
    "Don't Stop It’s 'Quoted'.txt",
  );
});
