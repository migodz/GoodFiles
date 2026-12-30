import type { Conflict, FileKind } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { sampleStatus } from "../sample";
import { clockTime } from "./clock-time";
import { choicesOf, firstChoice, hasQuestions, questionOf } from "./model";

const conflict = (id: number, incoming: FileKind = "image", existing = incoming): Conflict => {
  const facts = { path: `D:\\a\\${id}`, size: 1, modifiedMs: 0 };
  return {
    id,
    incoming: { ...facts, kind: incoming },
    existing: { ...facts, kind: existing },
    identical: null,
    replacedIsKept: true,
    keepBothName: `${id} (2)`,
  };
};

test("nothing is lost by the choice that is made at first", () => {
  expect(firstChoice(conflict(1))).toBe("keepBoth");
  expect(firstChoice(conflict(1, "folder"))).toBe("merge");
  expect(firstChoice(conflict(1, "folder", "text"))).toBe("keepBoth");
});

test("two folders cannot replace each other, and a file cannot be united with a folder", () => {
  expect(choicesOf(conflict(1, "folder"))).toEqual(["merge", "keepBoth", "skip"]);
  // A whole folder would be lost with one key.
  expect(choicesOf(conflict(1, "folder", "text"))).toEqual(["keepBoth", "skip"]);
});

test("the count goes on while the host still reports what was answered", () => {
  const status = sampleStatus({ conflicts: [1, 2, 3].map((id) => conflict(id)), openConflicts: 3 });
  expect(questionOf(status, new Set())).toMatchObject({ index: 1, total: 3 });
  expect(questionOf(status, new Set([1]))).toMatchObject({ index: 2, total: 3 });
  const later = { ...status, conflicts: status.conflicts.slice(1), openConflicts: 2 };
  expect(questionOf(later, new Set([1]))).toMatchObject({
    conflict: { id: 2 },
    index: 2,
    total: 3,
  });
});

test("the host has more questions than it tells at once", () => {
  const status = sampleStatus({ conflicts: [conflict(1)], openConflicts: 5 });
  expect(questionOf(status, new Set([1]))).toBeNull();
  expect(hasQuestions(status, new Set([1]))).toBe(true);
  expect(hasQuestions({ ...status, openConflicts: 1 }, new Set([1]))).toBe(false);
});

test("the length of a recording has hours only when it needs them", () => {
  expect([999, 245_000, 3_729_000].map(clockTime)).toEqual(["0:01", "4:05", "1:02:09"]);
});
