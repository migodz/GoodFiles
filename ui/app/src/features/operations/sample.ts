// For sample data and tests.
import type { ErrorCode, OperationStatus } from "@goodfiles/contracts";

/** A copy that has just begun, with what differs from that. */
export const sampleStatus = (change: Partial<OperationStatus> = {}): OperationStatus => ({
  task: 1,
  operation: {
    kind: "copy",
    origin: { kind: "user" },
    source: null,
    target: null,
    sample: null,
    chosenItems: 0,
    sampleKind: null,
  },
  step: "do",
  state: "running",
  paused: null,
  hasChanges: true,
  doneItems: 0,
  totalItems: 1,
  doneBytes: 0,
  totalBytes: 0,
  bytesPerSecond: 0,
  remainingMs: null,
  current: null,
  conflicts: [],
  openConflicts: 0,
  skippedItems: 0,
  failedItems: 0,
  failures: [],
  canUndo: false,
  entry: null,
  ...change,
});

/** The end of an operation in which these items failed. */
export const sampleFailures = (
  ...items: readonly (readonly [code: ErrorCode, path: string])[]
): Partial<OperationStatus> => ({
  state: "partial",
  failedItems: items.length,
  failures: items.map(([code, path], id) => ({ id, error: { code, path } })),
});
