// Which operation is asked about, and what was answered.
import type { Conflict, OperationStatus, Resolution, TaskId } from "@goodfiles/contracts";
import { create } from "zustand";
import { call } from "../../../core/bridge";
import { showError } from "../../../core/notice";
import { useAsked } from "../ask";
import { cancelTask, useTasks } from "../tasks";
import { hasQuestions } from "./model";

interface Conflicts {
  open: boolean;
  task: TaskId | null;
  /** Nothing has been written yet: closing gives up the whole operation. */
  before: boolean;
  /** `Conflict::id` of this operation. */
  answered: ReadonlySet<number>;
}

export const useConflicts = create<Conflicts>(() => ({
  open: false,
  task: null,
  before: false,
  answered: new Set(),
}));

const { getState, setState } = useConflicts;

/** Answered as a whole or given up. Not asked about again until the host says what is left. */
const quiet = new Map<TaskId, OperationStatus | undefined>();
const statusOf = (task: TaskId) => useTasks.getState().tasks.get(task)?.status;

function show(task: TaskId, before: boolean): void {
  const again = getState().task === task;
  setState({ open: true, task, before, ...(!again && { answered: new Set() }) });
}

/** For what waits in the list of transfers. */
export const reviewConflicts = (task: TaskId): void => show(task, false);

/** Opens for operations of this window that have not begun to write. */
export function watchConflicts(): void {
  const look = () => {
    const { open, task: shown, answered } = getState();
    const { tasks, own } = useTasks.getState();
    if (open) {
      const status = shown === null ? undefined : statusOf(shown);
      if (!status || !hasQuestions(status, answered)) setState({ open: false });
      return;
    }
    if (useAsked.getState().asking.open) return;
    for (const task of own) {
      const status = tasks.get(task)?.status;
      if (status?.state !== "needsDecision" || status.hasChanges) continue;
      if (quiet.get(task) === status) continue;
      if (!hasQuestions(status, task === shown ? answered : new Set())) continue;
      show(task, true);
      return;
    }
  };
  useTasks.subscribe(look);
  useAsked.subscribe(look);
  useConflicts.subscribe(({ open }, before) => {
    if (before.open && !open) look();
  });
}

/** With `rest`, all others get the same answer. */
export async function decide(
  { id }: Conflict,
  resolution: Resolution,
  rest: boolean,
): Promise<void> {
  const { task, answered } = getState();
  if (task === null) return;
  const status = statusOf(task);
  if (rest) quiet.set(task, status);
  const now = new Set(answered).add(id);
  const goesOn = !rest && status !== undefined && hasQuestions(status, now);
  setState({ answered: now, open: goesOn });
  try {
    await call("ops.resolve", {
      task,
      decisions: [{ conflict: id, resolution }],
      rest: rest ? resolution : null,
    });
  } catch (error) {
    quiet.delete(task);
    setState((state) => ({
      answered:
        state.task === task ? new Set([...state.answered].filter((x) => x !== id)) : state.answered,
    }));
    showError(error);
  }
}

export function leaveConflicts(): void {
  const { task, before } = getState();
  if (task !== null && before) {
    quiet.set(task, statusOf(task));
    void cancelTask(task);
  }
  setState({ open: false });
}
