import { expect, test } from "vitest";
import { extensionStart, LONGEST_NAME, nameProblem } from "./names";

test("names that Windows refuses are told apart by their reason", () => {
  const reasons = {
    "": "empty",
    "   ": "empty",
    "a:b.txt": "characters",
    "a\tb": "characters",
    NUL: "reserved",
    "com1.txt": "reserved",
    "con .tar.gz": "reserved",
    "COM¹": "reserved",
    "a.": "trailing",
    "a ": "trailing",
    ["a".repeat(LONGEST_NAME + 1)]: "tooLong",
  };
  for (const [name, reason] of Object.entries(reasons)) {
    expect(nameProblem(name), JSON.stringify(name)).toBe(reason);
  }
});

test("names that only look like those are allowed", () => {
  for (const name of [
    " a",
    "console.txt",
    "com10",
    "com0",
    ".gitignore",
    "a..b",
    "样片（1）.jpg",
  ]) {
    expect(nameProblem(name), name).toBeNull();
  }
  expect(nameProblem("a".repeat(LONGEST_NAME))).toBeNull();
});

test("the extension begins with the last dot, for files only", () => {
  expect(extensionStart("a.tar.gz", false)).toBe(5);
  expect(extensionStart(".gitignore", false)).toBe(10);
  expect(extensionStart("README", false)).toBe(6);
  expect(extensionStart("V1.2", true)).toBe(4);
});
