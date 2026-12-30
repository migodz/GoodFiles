import type { JournalEntry, OperationSummary } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { sampleStatus } from "./sample";
import { entryOf } from "./undo";

const about: OperationSummary = {
  ...sampleStatus().operation,
  kind: "recycle",
  source: "D:\\工作",
  sample: "a.txt",
  chosenItems: 1,
};
const entry = (id: string, change: Partial<JournalEntry> = {}): JournalEntry => ({
  id,
  atMs: 10_000,
  operation: about,
  state: "done",
  verified: false,
  items: 1,
  bytes: 0,
  undone: false,
  canUndo: true,
  ...change,
});
const outcome = {
  status: sampleStatus({ operation: about, state: "done", canUndo: true }),
  startedMs: 9_500,
  endedMs: 10_100,
};

test("only the record of the same operation is undone", () => {
  const other = entry("other", { operation: { ...about, source: "E:\\备份" }, atMs: 10_050 });
  const older = entry("older", { atMs: 1_000 });
  expect(entryOf([other, entry("own"), older], outcome)).toMatchObject({ id: "own" });
  // Undone in another way already: not the older one instead.
  expect(entryOf([entry("own", { undone: true, canUndo: false }), older], outcome)).toBeNull();
  expect(entryOf([other, older], outcome)).toBeNull();
});

test("nothing is undone when two records could be meant", () => {
  expect(entryOf([entry("one"), entry("two", { atMs: 9_900 })], outcome)).toBe("several");
});
