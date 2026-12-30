import type { ErrorCode, OperationStatus, TaskId } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import type { Task } from "../operations/tasks";
import { problemsOf, transfersOf, verbOf } from "./model";

let last = 0;
const status = (change: Partial<OperationStatus>): OperationStatus => ({
  task: ++last,
  operation: { kind: "copy", origin: { kind: "user" }, source: null, target: null, sample: null },
  step: "do",
  state: "running",
  doneItems: 0,
  totalItems: 1,
  doneBytes: 0,
  totalBytes: 1,
  bytesPerSecond: 0,
  remainingMs: null,
  current: null,
  conflicts: [],
  failedItems: 0,
  failures: [],
  canUndo: false,
  ...change,
});

const failures = (...codes: ErrorCode[]) => ({
  state: "partial" as const,
  failedItems: codes.length,
  failures: codes.map((code, i) => ({ code, path: `D:\\Work\\${i}.pdf` })),
});

const tasksOf = (...items: [OperationStatus, endedMs: number | null][]) =>
  new Map<TaskId, Task>(
    items.map(([item, endedMs]) => [
      item.task,
      { status: item, endedMs, progress: { fraction: null, curve: [], remaining: null } },
    ]),
  );

test("the latest record comes first, and tasks stay in the order of their start", () => {
  const [a, b, c, d, e] = [
    status({ state: "done" }),
    status({}),
    status({ state: "cancelled" }),
    status({ state: "queued" }),
    status({ state: "needsDecision" }),
  ];
  const found = transfersOf(tasksOf([a, 5], [b, null], [c, 9], [d, null], [e, null]));
  expect(found.active.map((task) => task.status)).toEqual([b, d]);
  expect(found.open.map((task) => task.status)).toEqual([e]);
  expect(found.records.map((task) => task.status)).toEqual([c, a]);
});

test("of two records with the same time, the one that started later comes first", () => {
  const [a, b] = [status({ state: "done" }), status({ state: "done" })];
  expect(transfersOf(tasksOf([a, 5], [b, 5])).records.map((task) => task.status)).toEqual([b, a]);
});

test("quick changes are not listed", () => {
  const rename = status({});
  rename.operation = { ...rename.operation, kind: "rename" };
  expect(verbOf(rename)).toBeNull();
  expect(verbOf(status({ step: "undo" }))).toBeNull();
  const back = status({ step: "undo" });
  back.operation = { ...back.operation, kind: "move" };
  expect(verbOf(back)).toBe("move");
});

test("each kind of problem is told apart, in a fixed order", () => {
  const mixed = status(failures("verificationFailed", "inUse", "accessDenied", "inUse"));
  expect(problemsOf(mixed)).toEqual([
    { kind: "elevation", count: 1 },
    { kind: "failures", count: 2 },
    { kind: "verification", name: "0.pdf" },
  ]);
});

test("several copies that differ are shown like other failures", () => {
  const several = status(failures("verificationFailed", "verificationFailed"));
  expect(problemsOf(several)).toEqual([{ kind: "failures", count: 2 }]);
});

test("more failures than the status contains are counted as well", () => {
  const many = status({ ...failures("inUse"), failedItems: 250 });
  expect(problemsOf(many)).toEqual([{ kind: "failures", count: 250 }]);
});

test("a cancelled operation has no problems", () => {
  expect(problemsOf(status({ ...failures("inUse"), state: "cancelled" }))).toEqual([]);
});
