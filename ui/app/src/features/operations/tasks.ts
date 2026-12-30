// Every operation of the host as it stands now. Pages, dialogs and notices read it from here,
// and start their own operations through `startOperation`.
import type { Operation, OperationStatus, TaskId } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { now } from "../../core/params";
import { advance, isEnded, type Progress } from "./progress";

export interface Task {
  status: OperationStatus;
  progress: Progress;
  /** When this window saw it end. */
  endedMs: number | null;
}

interface Tasks {
  /** In the order in which they were started. */
  tasks: ReadonlyMap<TaskId, Task>;
}

export const useTasks = create<Tasks>(() => ({ tasks: new Map() }));

/** Numbers that only move on are drawn at most four times a second. */
const DRAW_MS = 250;

const waiting = new Map<TaskId, OperationStatus>();
let scheduled = false;

function put(statuses: Iterable<OperationStatus>): void {
  const time = now().getTime();
  // The clock of the page stands still in screenshots.
  const clock = performance.now();
  useTasks.setState(({ tasks }) => {
    const next = new Map(tasks);
    for (const status of statuses) {
      const before = tasks.get(status.task);
      const ended = isEnded(status.state);
      // Trying again starts from the beginning.
      const again = before !== undefined && isEnded(before.status.state) && !ended;
      next.set(status.task, {
        status,
        progress: advance(again ? undefined : before?.progress, status, clock),
        endedMs: ended ? (before?.endedMs ?? time) : null,
      });
    }
    return { tasks: next };
  });
}

function drawWaiting(): void {
  scheduled = false;
  if (waiting.size === 0) return;
  const statuses = [...waiting.values()];
  waiting.clear();
  put(statuses);
}

/** Only numbers differ, so that it can wait a moment. */
const movesOn = (a: OperationStatus, b: OperationStatus) =>
  a.state === b.state &&
  a.step === b.step &&
  a.failedItems === b.failedItems &&
  a.canUndo === b.canUndo &&
  a.conflicts.length === b.conflicts.length &&
  a.conflicts.every(({ id }, i) => id === b.conflicts[i]?.id);

export function receiveStatus(status: OperationStatus): void {
  const before = waiting.get(status.task) ?? useTasks.getState().tasks.get(status.task)?.status;
  if (before && movesOn(before, status)) {
    waiting.set(status.task, status);
    if (!scheduled) setTimeout(drawWaiting, DRAW_MS);
    scheduled = true;
    return;
  }
  waiting.delete(status.task);
  put([status]);
}

export async function followTasks(): Promise<void> {
  on("ops.statusChanged", receiveStatus);
  const { items } = await call("ops.list");
  // What has arrived in the meantime is newer.
  const { tasks } = useTasks.getState();
  const missing = items.filter(({ task }) => !tasks.has(task));
  if (missing.length > 0) put(missing);
}

export async function startOperation(operation: Operation): Promise<TaskId> {
  const { task } = await call("ops.start", { operation, origin: { kind: "user" } });
  return task;
}

/** The last status of an operation, once it has ended. */
export function whenEnded(task: TaskId): Promise<OperationStatus> {
  return new Promise((resolve) => {
    const look = ({ tasks }: Tasks): boolean => {
      const status = tasks.get(task)?.status;
      if (!status || !isEnded(status.state)) return false;
      resolve(status);
      return true;
    };
    if (look(useTasks.getState())) return;
    const stop = useTasks.subscribe((state) => {
      if (look(state)) stop();
    });
  });
}
