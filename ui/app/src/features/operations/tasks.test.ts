import type { OperationState, OperationStatus } from "@goodfiles/contracts";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { connect } from "../../core/bridge";
import { followTasks, receiveStatus, startOperation, useTasks, whenEnded } from "./tasks";

const status = (task: number, state: OperationState, doneBytes = 0): OperationStatus => ({
  task,
  operation: { kind: "copy", origin: { kind: "user" }, source: null, target: null, sample: null },
  step: "do",
  state,
  doneItems: 0,
  totalItems: 1,
  doneBytes,
  totalBytes: 100,
  bytesPerSecond: 10,
  remainingMs: 1000,
  current: null,
  conflicts: [],
  failedItems: 0,
  failures: [],
  canUndo: false,
});

const shown = (task: number) => useTasks.getState().tasks.get(task);

beforeEach(() => {
  vi.useFakeTimers();
  useTasks.setState({ tasks: new Map(), loaded: false });
});
afterEach(() => {
  vi.runAllTimers();
  vi.useRealTimers();
});

test("numbers are drawn at most four times a second, a new state at once", () => {
  const changed = vi.fn();
  const stop = useTasks.subscribe(changed);
  receiveStatus(status(1, "running", 1));
  expect(changed).toHaveBeenCalledTimes(1);
  for (let done = 2; done < 12; done++) receiveStatus(status(1, "running", done));
  expect(shown(1)?.status.doneBytes).toBe(1);
  vi.advanceTimersByTime(250);
  expect(changed).toHaveBeenCalledTimes(2);
  expect(shown(1)?.status.doneBytes).toBe(11);
  receiveStatus(status(1, "running", 50));
  receiveStatus(status(1, "done", 100));
  expect(shown(1)?.status.state).toBe("done");
  // The older numbers that were still waiting do not come back.
  vi.advanceTimersByTime(1000);
  expect(shown(1)?.status.state).toBe("done");
  stop();
});

test("the curve keeps speeds that were never drawn", () => {
  receiveStatus(status(1, "running", 0));
  for (let done = 10; done <= 50; done += 10) receiveStatus(status(1, "running", done));
  vi.advanceTimersByTime(250);
  const seen = shown(1)?.progress.curve.filter((speed) => speed !== undefined);
  expect(seen).toHaveLength(6);
});

test("trying again starts the progress from the beginning", () => {
  receiveStatus(status(1, "running", 80));
  receiveStatus(status(1, "partial", 80));
  expect(shown(1)?.endedMs).not.toBeNull();
  receiveStatus(status(1, "running", 10));
  expect(shown(1)?.progress.fraction).toBe(0.1);
  expect(shown(1)?.endedMs).toBeNull();
});

test("the end of an operation is found also when it came before the answer", async () => {
  receiveStatus(status(1, "done"));
  await expect(whenEnded(1)).resolves.toMatchObject({ state: "done" });
  const later = whenEnded(2);
  receiveStatus(status(2, "running"));
  receiveStatus(status(2, "cancelled"));
  await expect(later).resolves.toMatchObject({ state: "cancelled" });
});

test("the list does not replace what has arrived since", async () => {
  let receive: (data: unknown) => void = () => undefined;
  connect({
    start: ({ message }) => {
      receive = message;
    },
    send: ({ id, method }) => {
      if (method === "ops.start") return receive({ id, result: { task: 7 } });
      receive({ event: "ops.statusChanged", data: status(1, "done", 100) });
      receive({ id, result: { items: [status(1, "running", 5), status(2, "queued")] } });
    },
  });
  await followTasks();
  expect(shown(1)?.status.state).toBe("done");
  expect(shown(2)?.status.state).toBe("queued");
  expect(await startOperation({ kind: "recycle", items: [] })).toBe(7);
});
