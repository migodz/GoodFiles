import type { ItemRef, Operation, OperationStatus, OperationSummary } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { doneText, failedText, reversedText } from "./results";
import { sampleFailures, sampleStatus } from "./sample";

const item = (path: string): ItemRef => ({ kind: "path", path });
const items = [item("D:\\工作\\a.txt"), item("D:\\工作\\b.txt")];
const options = { verify: false, onConflict: null };
const ended = (
  operation: Partial<OperationSummary>,
  change: Partial<OperationStatus> = {},
): OperationStatus =>
  sampleStatus({
    state: "done",
    ...change,
    operation: { ...sampleStatus().operation, ...operation },
  });
const done = (
  operation: Operation,
  about: Partial<OperationSummary>,
  created: string[] = [],
  change: Partial<OperationStatus> = {},
) => doneText(operation, { status: ended(about, change), created });

/** Another move there is told together with it. */
const adds = { to: "done.moved d:\\归档", many: "operations.done.moved" };

test("a single item is named, several are counted", () => {
  const move: Operation = { kind: "move", items, target: "D:\\归档", options };
  expect(done(move, { sample: "a.txt", chosenItems: 1, target: "D:\\归档" })).toEqual({
    text: "operations.done.movedOne",
    values: { name: "a.txt", folder: "归档" },
    adds,
  });
  // Not the files inside the folders that were chosen.
  const many = done(move, { sample: "a", chosenItems: 2, target: "D:\\归档" }, [], {
    doneItems: 40,
  });
  expect(many).toEqual({
    text: "operations.done.moved",
    values: { count: 2, folder: "归档" },
    adds,
  });
});

test("what was skipped is not said to have arrived", () => {
  const copy: Operation = { kind: "copy", items, target: "D:\\归档", options };
  const about = { sample: "a.txt", chosenItems: 1, target: "D:\\归档" };
  expect(done(copy, about, [], { skippedItems: 1, hasChanges: false })).toEqual({
    text: "operations.done.allSkipped",
    values: { count: 1 },
  });
  expect(done(copy, about, [], { skippedItems: 2 })).toEqual({
    text: "operations.done.copiedPartly",
    values: { count: 2, folder: "归档" },
  });
});

test("a new item goes by the name that it got", () => {
  const archive: Operation = {
    kind: "compress",
    items,
    archive: "D:\\a.zip",
    options: { format: "zip", level: "normal", password: null, splitBytes: null },
  } as unknown as Operation;
  expect(done(archive, { sample: "a.txt" }, ["D:\\a (2).zip"])?.values).toEqual({
    name: "a (2).zip",
  });
  const rename: Operation = {
    kind: "rename",
    changes: [{ item: item("D:\\a.txt"), newName: "c.txt" }],
  };
  expect(done(rename, { sample: "a.txt" })).toEqual({
    text: "operations.done.renamedOne",
    values: { name: "c.txt" },
  });
});

test("undoing says what is there again, and redoing what was done again", () => {
  const recycled = { kind: "recycle", chosenItems: 3 } as const;
  expect(reversedText(ended(recycled, { step: "undo" }))).toEqual({
    text: "operations.undone.recycle",
    values: { count: 3 },
  });
  expect(reversedText(ended(recycled, { step: "redo" })).text).toBe("operations.redone.recycle");
  // Taking back what was restored puts it into the recycle bin again.
  const restored = { kind: "restore", chosenItems: 2 } as const;
  expect(reversedText(ended(restored, { step: "undo" })).text).toBe("operations.redone.recycle");
  expect(reversedText(ended({ kind: "setAttributes" }, { step: "undo" })).text).toBe(
    "operations.undone.properties",
  );
  const version = { kind: "restore", sample: "表.xlsx", target: "D:\\表.xlsx" } as const;
  expect(reversedText(ended(version, { step: "undo" }))).toEqual({
    text: "operations.undone.version",
    values: { name: "表.xlsx" },
  });
  // An earlier version, or into a folder that has the same name.
  const folder = { ...version, sample: "图片", sampleKind: "folder", target: "D:\\图片" } as const;
  expect(reversedText(ended(folder, { step: "undo" })).text).toBe("operations.undone.other");
  // Stopped after three names.
  const some = { kind: "rename", chosenItems: 10 } as const;
  expect(reversedText(ended(some, { step: "undo", doneItems: 3 })).values).toEqual({ count: 3 });
  const folders = { kind: "copy", chosenItems: 2 } as const;
  expect(reversedText(ended(folders, { step: "undo", doneItems: 90 })).values).toEqual({
    count: 2,
  });
});

test("a file in use is named, with what could not be done", () => {
  const inUse = sampleFailures(["inUse", "D:\\工作\\表.xlsx"]);
  expect(failedText(ended({ kind: "recycle" }, inUse))).toEqual({
    text: "operations.inUse.delete",
    values: { name: "表.xlsx" },
  });
  expect(failedText(ended({ kind: "copy" }, inUse)).text).toBe("operations.inUse.other");
  const denied = ended({ kind: "copy" }, sampleFailures(["accessDenied", "D:\\工作"]));
  expect(failedText(denied).text).toBe("error.accessDenied");
  expect(failedText(denied, false).text).toBe("operations.notAllowed");
});
