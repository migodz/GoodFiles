import type { ErrorCode, OperationKind, OperationStatus, TaskId } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { sampleFailures, sampleStatus } from "../operations/sample";
import type { Task } from "../operations/tasks";
import { problemsOf, transfersOf, verbOf } from "./model";

const failures = (...codes: ErrorCode[]) =>
  sampleStatus(sampleFailures(...codes.map((code, i) => [code, `D:\\Work\\${i}.pdf`] as const)));

const tasksOf = (...items: Partial<OperationStatus>[]) =>
  new Map<TaskId, Task>(
    items.map((change, task) => {
      const progress = { fraction: null, curve: [], remaining: null };
      return [task, { status: sampleStatus({ task, ...change }), endedMs: null, progress }];
    }),
  );
const numbers = (tasks: readonly Task[]) => tasks.map(({ status }) => status.task);

test("tasks stay in the order of their start, apart from those that wait for a decision", () => {
  const { active, open } = transfersOf(
    tasksOf(
      { state: "paused" },
      { state: "done" },
      { state: "needsDecision", openConflicts: 2 },
      { state: "queued" },
      { ...failures("inUse"), task: 4 },
    ),
  );
  expect(numbers(active)).toEqual([0, 3]);
  expect(numbers(open)).toEqual([2, 4]);
});

test("quick changes are not listed", () => {
  const quick: OperationKind[] = ["rename", "create", "setAttributes", "checksum", "compare"];
  expect(quick.map((kind) => verbOf(kind))).toEqual(quick.map(() => null));
  expect(verbOf("copy", "undo")).toBeNull();
  expect(verbOf("move", "undo")).toBe("move");
});

test("each kind of problem is told apart, in a fixed order", () => {
  const mixed = failures("verificationFailed", "inUse", "accessDenied", "inUse");
  expect(problemsOf(mixed)).toEqual([
    { kind: "elevation", count: 1, failures: [mixed.failures[2]] },
    { kind: "failures", count: 2, others: new Set([mixed.failures[2]?.id, mixed.failures[0]?.id]) },
    { kind: "verification", failure: mixed.failures[0] },
  ]);
});

test("without administrator rights a denied item is a failure like any other", () => {
  const mixed = failures("inUse", "accessDenied");
  expect(problemsOf(mixed, false)).toEqual([{ kind: "failures", count: 2, others: new Set() }]);
});

test("several copies that differ are shown like other failures", () => {
  const several = failures("verificationFailed", "verificationFailed");
  expect(problemsOf(several)).toEqual([{ kind: "failures", count: 2, others: new Set() }]);
});

test("more failures than the status contains are counted as well", () => {
  const many = { ...failures("inUse"), failedItems: 250 };
  expect(problemsOf(many)).toEqual([{ kind: "failures", count: 250, others: new Set() }]);
  // Those that are not known are taken to be like the ones that are.
  const denied = { ...failures("accessDenied"), failedItems: 250 };
  expect(problemsOf(denied)).toMatchObject([{ kind: "elevation", count: 250 }]);
});

test("all open conflicts count, not only those in the status", () => {
  const waiting = sampleStatus({ state: "needsDecision", openConflicts: 340 });
  expect(problemsOf(waiting)).toEqual([{ kind: "conflicts", count: 340 }]);
  expect(problemsOf(sampleStatus({ openConflicts: 3 }))).toEqual([]);
});

test("a cancelled operation has no problems", () => {
  expect(problemsOf({ ...failures("inUse"), state: "cancelled" })).toEqual([]);
});
