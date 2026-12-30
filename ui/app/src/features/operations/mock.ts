import type {
  ErrorInfo,
  ItemsChanged,
  Operation,
  OperationKind,
  OperationStatus,
  TaskId,
} from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { startParams } from "../../core/params";
import { sampleTransfers, speedsBefore } from "./mock-transfers";

/** Sample data of other features changes with an operation. Returns what it changed. */
export type Effect = (operation: Operation) => Partial<Omit<ItemsChanged, "task">> | undefined;
export const effects: Effect[] = [];

const tasks = new Map<TaskId, OperationStatus>();
if (startParams.place?.kind === "transfers") {
  for (const status of sampleTransfers(startParams.state)) tasks.set(status.task, status);
}
let lastTask = 100;
let limit: number | null = null;

const KINDS: Partial<Record<Operation["kind"], OperationKind>> = {
  createFolder: "create",
  createFile: "create",
  createFromClipboard: "create",
  createShortcut: "create",
  emptyRecycleBin: "purge",
};

const countOf = (operation: Operation): number =>
  "items" in operation ? Math.max(operation.items.length, 1) : 1;

function find(task: TaskId): OperationStatus {
  const status = tasks.get(task);
  if (!status) throw new HostError({ code: "notFound" });
  return status;
}

function update(host: MockHost, task: TaskId, change: Partial<OperationStatus>): void {
  const status = { ...find(task), ...change };
  tasks.set(task, status);
  host.emit("ops.statusChanged", status);
}

const ended = { bytesPerSecond: 0, remainingMs: null, current: null };

function begin(
  host: MockHost,
  kind: OperationKind,
  totalItems: number,
  end: (task: TaskId) => ErrorInfo | undefined,
) {
  const task = ++lastTask;
  tasks.set(task, {
    task,
    operation: { kind, origin: { kind: "user" }, source: null, target: null, sample: null },
    step: "do",
    state: "running",
    doneItems: 0,
    totalItems,
    doneBytes: 0,
    totalBytes: 0,
    conflicts: [],
    failedItems: 0,
    failures: [],
    canUndo: false,
    ...ended,
  });
  update(host, task, {});
  setTimeout(() => {
    const failure = end(task);
    if (failure) update(host, task, { state: "failed", failedItems: 1, failures: [failure] });
    else update(host, task, { state: "done", doneItems: totalItems, canUndo: true });
  }, 60);
  return { task };
}

/** Fails to undo in the state `undo-fails`; there is nothing to undo at first. */
export default {
  "ops.list": (_, host) => {
    for (const status of tasks.values()) {
      for (const earlier of speedsBefore(status)) host.emit("ops.statusChanged", earlier);
    }
    return { items: [...tasks.values()] };
  },
  "ops.start": ({ operation }, host) =>
    begin(
      host,
      KINDS[operation.kind] ?? (operation.kind as OperationKind),
      countOf(operation),
      (task) => {
        const changed = effects.map((effect) => effect(operation)).find(Boolean);
        if (changed) {
          host.emit("ops.itemsChanged", { task, created: [], moved: [], removed: [], ...changed });
        }
        return undefined;
      },
    ),
  "ops.undo": (_, host) => {
    if (startParams.state === "undo-fails")
      return begin(host, "move", 1, () => ({ code: "changed" }));
    throw new HostError({ code: "notFound" });
  },
  "ops.redo": () => {
    throw new HostError({ code: "notFound" });
  },
  "ops.pause": ({ task }, host) => {
    update(host, task, { state: "paused", bytesPerSecond: 0, remainingMs: null });
    return {};
  },
  "ops.resume": ({ task }, host) => {
    update(host, task, { state: "running" });
    return {};
  },
  "ops.cancel": ({ task }, host) => {
    update(host, task, { state: "cancelled", ...ended });
    return {};
  },
  "ops.retryFailed": ({ task }, host) => {
    update(host, task, { state: "done", failedItems: 0, failures: [], ...ended });
    return {};
  },
  "ops.retryElevated": ({ task }, host) => {
    update(host, task, { state: "done", failedItems: 0, failures: [], ...ended });
    return {};
  },
  "ops.failures": ({ task, offset, limit: most }) => ({
    items: find(task).failures.slice(offset, offset + most),
  }),
  "ops.blockers": () => ({ apps: [{ name: "Microsoft Excel", processId: 4120 }] }),
  "ops.speedLimit": () => ({ bytesPerSecond: limit }),
  "ops.setSpeedLimit": ({ bytesPerSecond }) => {
    limit = bytesPerSecond;
    return {};
  },
} satisfies MockHandlers;
