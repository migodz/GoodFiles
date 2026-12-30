// Every operation of the host as it stands now. Pages, dialogs and notices read it from here,
// and start their own operations through `startOperation`.
import type { ErrorInfo, Operation, OperationStatus, TaskId } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError, on } from "../../core/bridge";
import { showError } from "../../core/notice";
import { now } from "../../core/params";
import { type Moment, moment } from "./attention";
import { advance, isEnded, type Progress, withHistory } from "./progress";

export interface Task {
  status: OperationStatus;
  progress: Progress;
  /** When this window saw it end. */
  endedMs: number | null;
}

interface Tasks {
  /** In the order in which they were started. */
  tasks: ReadonlyMap<TaskId, Task>;
  /** False until the host has told what was there before this window. */
  loaded: boolean;
  /** Why it could not. */
  error: ErrorInfo | null;
  /** Started from this window, and when. It may ask about them right away. */
  own: ReadonlyMap<TaskId, Moment>;
}

export const useTasks = create<Tasks>(() => ({
  tasks: new Map(),
  loaded: false,
  error: null,
  own: new Map(),
}));

/** Numbers that only move on are drawn at most four times a second. */
const DRAW_MS = 250;

/** Received, and not drawn yet. */
const waiting = new Map<TaskId, Task>();
let scheduled = false;

const latest = (task: TaskId) => waiting.get(task) ?? useTasks.getState().tasks.get(task);

function next(before: Task | undefined, status: OperationStatus): Task {
  const ended = isEnded(status.state);
  // Trying again starts from the beginning.
  const again = before !== undefined && isEnded(before.status.state) && !ended;
  return {
    status,
    // Not `now`, which stands still in screenshots.
    progress: advance(again ? undefined : before?.progress, status, performance.now()),
    endedMs: ended ? (before?.endedMs ?? now().getTime()) : null,
  };
}

function draw(): void {
  if (waiting.size === 0) return;
  useTasks.setState(({ tasks }) => ({ tasks: new Map([...tasks, ...waiting]) }));
  waiting.clear();
}

/** Only numbers differ, so that it can wait a moment. */
const movesOn = (a: OperationStatus, b: OperationStatus) =>
  a.state === b.state &&
  a.step === b.step &&
  a.failedItems === b.failedItems &&
  a.canUndo === b.canUndo &&
  a.entry === b.entry &&
  a.conflicts.length === b.conflicts.length &&
  a.conflicts.every(({ id }, i) => id === b.conflicts[i]?.id);

export function receiveStatus(status: OperationStatus): void {
  const before = latest(status.task);
  waiting.set(status.task, next(before, status));
  if (!before || !movesOn(before.status, status)) {
    draw();
    return;
  }
  if (scheduled) return;
  scheduled = true;
  setTimeout(() => {
    scheduled = false;
    draw();
  }, DRAW_MS);
}

async function readHistory(task: TaskId): Promise<void> {
  // It may have ended meanwhile, and the curve is no more than an addition.
  const { points } = await call("ops.speedHistory", { task }).catch(() => ({ points: [] }));
  const known = latest(task);
  if (!known || points.length === 0) return;
  const progress = withHistory(known.progress, points, known.status.totalBytes);
  waiting.set(task, { ...known, progress });
  draw();
}

export async function followTasks(): Promise<void> {
  on("ops.statusChanged", receiveStatus);
  await loadTasks();
}

/** Again when it has failed. */
export async function loadTasks(): Promise<void> {
  let items: readonly OperationStatus[];
  try {
    ({ items } = await call("ops.list"));
  } catch (error) {
    useTasks.setState({ error: error instanceof HostError ? error.info : { code: "internal" } });
    throw error;
  }
  // What has arrived in the meantime is newer.
  for (const status of items) {
    if (!latest(status.task)) waiting.set(status.task, next(undefined, status));
  }
  draw();
  useTasks.setState({ loaded: true, error: null });
  const running = items.filter(({ state }) => !isEnded(state) && state !== "queued");
  await Promise.all(running.map(({ task }) => readHistory(task)));
}

/** After the host has forgotten the operations that ended, except those with failures. */
export const forgetEnded = (): void =>
  useTasks.setState(({ tasks }) => ({
    tasks: new Map(
      [...tasks].filter(([, { status }]) => !isEnded(status.state) || status.failedItems > 0),
    ),
  }));

export async function startOperation(operation: Operation, since = moment()): Promise<TaskId> {
  const { task } = await call("ops.start", { operation, origin: { kind: "user" } });
  return adopt(task, since);
}

export function adopt(task: TaskId, since: Moment): TaskId {
  useTasks.setState(({ own }) => ({ own: new Map(own).set(task, since) }));
  return task;
}

/** The last status of an operation, once it has ended; again after `before` when it is given. */
export function whenEnded(task: TaskId, before?: OperationStatus): Promise<OperationStatus> {
  return new Promise((resolve) => {
    const look = ({ tasks }: Tasks): boolean => {
      const status = tasks.get(task)?.status;
      if (!status || status === before || !isEnded(status.state)) return false;
      resolve(status);
      return true;
    };
    if (look(useTasks.getState())) return;
    const stop = useTasks.subscribe((state) => {
      if (look(state)) stop();
    });
  });
}

/** An operation can end while its button is pressed; that is no failure. */
export const unlessEnded = (task: TaskId) => (error: unknown) => {
  const status = latest(task)?.status;
  if (status && !isEnded(status.state)) showError(error);
};

export const cancelTask = (task: TaskId) => call("ops.cancel", { task }).catch(unlessEnded(task));
